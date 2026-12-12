#![cfg(unix)]

//! Rust activation and backup restore qualification on disposable worlds.

use server::contracts::DiskBackend;
use server::store::disk::{DiskOptions, DiskStore};
use server::store::io::IoCancellation;
use server::store::lease::WorldLease;
use server::store::recovery::BACKUP_IDENTITY as BACKUP_IDENTITY_BASENAME;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[path = "activation_restore_lease.rs"]
mod activation_restore_lease;

const LOCK_BASENAME: &str = "world.lock";

/// Name of the manifest record inside an activation run directory.
const MANIFEST_BASENAME: &str = "activation-manifest.json";

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fails the case with the exact missing-fixture identity instead of
/// skipping when the harness names no binary.
fn rust_bin() -> PathBuf {
    if let Some(built) = option_env!("CARGO_BIN_EXE_mornlea-server") {
        return PathBuf::from(built);
    }
    std::env::var("MORNLEA_RUST_SERVER_BIN")
        .map(PathBuf::from)
        .expect("explicit MORNLEA_RUST_SERVER_BIN fixture names the rebuilt Rust binary")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
}

fn optin_script() -> PathBuf {
    repo_root().join("scripts").join("rust-server-opt-in.sh")
}

/// Disposable root for one case.
struct Scope {
    root: PathBuf,
}

impl Scope {
    fn fresh(case: &str) -> Self {
        let id = SCRATCH_COUNTER.fetch_add(1, Ordering::SeqCst);
        // Short names keep the local control socket under the OS path
        // ceiling on every supported Unix.
        let root = std::env::temp_dir().join(format!("ma-{}-{}-{}", std::process::id(), id, case));
        if root.exists() {
            fs::remove_dir_all(&root).expect("clear stale scratch root");
        }
        fs::create_dir_all(&root).expect("create scratch root");
        Self {
            root: root.canonicalize().expect("canonical test root"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Content hash over one world tree with the exact construction the opt-in
/// script implements: regular files sorted by `/`-joined relative path,
/// each contributing its relative path, one zero byte, its little-endian
/// length, then its bytes. Callers name basenames that describe ownership
/// rather than durable world content.
fn tree_hash(root: &Path, skip_basenames: &[&str]) -> String {
    let mut entries: BTreeMap<String, PathBuf> = BTreeMap::new();
    collect_files(root, root, &mut entries);
    let mut digest = Sha256::new();
    for (relative, path) in &entries {
        if skip_basenames.contains(&relative.as_str()) {
            continue;
        }
        let bytes = fs::read(path).unwrap_or_else(|_| panic!("read {}", path.display()));
        digest.update(relative.as_bytes());
        digest.update([0u8]);
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(&bytes);
    }
    format!("{:x}", digest.finalize())
}

fn collect_files(base: &Path, dir: &Path, entries: &mut BTreeMap<String, PathBuf>) {
    let mut children: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|_| panic!("list {}", dir.display()))
        .map(|entry| entry.expect("read dir entry").path())
        .collect();
    children.sort();
    for child in children {
        let file_type = fs::symlink_metadata(&child)
            .expect("stat entry")
            .file_type();
        if file_type.is_symlink() {
            panic!("symlink alias inside hashed tree: {}", child.display());
        }
        if file_type.is_dir() {
            collect_files(base, &child, entries);
        } else if file_type.is_file() {
            let relative = child
                .strip_prefix(base)
                .expect("entry under tree root")
                .to_str()
                .expect("utf8 relative path")
                .replace('\\', "/");
            entries.insert(relative, child);
        }
    }
}

fn wait_until(timeout: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if ready() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    ready()
}

fn kill_pid(pid: u32) {
    let _ = Command::new("kill")
        .args(["-9", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn wait_pid_gone(pid: u32, timeout: Duration) -> bool {
    wait_until(timeout, || process_terminated(pid))
}

/// Extracts the actual private shell predicate without executing the CLI.
fn process_termination_shell() -> String {
    let source = fs::read_to_string(optin_script()).expect("read production process predicate");
    let (_, function) = source
        .split_once("\nprocess_terminated() {\n")
        .expect("production process predicate exists");
    let (body, _) = function
        .split_once("\n}\n")
        .expect("production process predicate closes");
    format!("process_terminated() {{\n{body}\n}}\n")
}

fn process_terminated(pid: u32) -> bool {
    let program = format!(
        "py() {{ python3 - \"$@\"; }}\n{}process_terminated \"$1\"\n",
        process_termination_shell()
    );
    Command::new("bash")
        .args(["-c", &program, "termination-probe", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The guard collects its own child even when a termination assertion fails.
struct TerminationChild(Child);

impl Drop for TerminationChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn process_termination_unreaped_child_is_not_a_live_writer() {
    let mut child = TerminationChild(
        Command::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("spawn owned exiting child"),
    );
    let pid = child.0.id();
    assert!(wait_until(Duration::from_secs(2), || {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(')')
                    .map(|(_, suffix)| suffix.split_whitespace().next() == Some("Z"))
            })
            .unwrap_or(false)
    }));
    assert!(
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .expect("probe owned zombie")
            .success()
    );
    assert!(wait_pid_gone(pid, Duration::from_millis(200)));
    assert!(child.0.wait().expect("reap owned zombie").success());
}

#[test]
fn process_termination_live_child_stays_unproven_until_collected() {
    let mut child = TerminationChild(
        Command::new("sleep")
            .arg("10")
            .spawn()
            .expect("spawn owned live child"),
    );
    let pid = child.0.id();
    assert!(!wait_pid_gone(pid, Duration::from_millis(100)));
    assert!(!process_terminated(0), "process-group probes are forbidden");
    child.0.kill().expect("stop owned live child");
    child.0.wait().expect("collect stopped child");
    assert!(process_terminated(pid));
}

/// Faults are injected into the extracted Python only; the deployed shell
/// predicate accepts neither substitute process evidence nor a test switch.
fn process_termination_with_evidence(evidence: serde_json::Value) -> bool {
    let function = process_termination_shell();
    let (_, source) = function
        .split_once("<<'EOF'\n")
        .expect("production predicate uses the Python helper");
    let (source, _) = source
        .split_once("\nEOF\n")
        .expect("production predicate Python closes");
    let faults = r#"
import builtins, io, json, os, sys
evidence = json.loads(sys.argv[1])
sys.argv = ["process-predicate", evidence["pid"]]
sys.platform = evidence.get("platform", "linux")
calls = 0
def probe(pid, signal):
    global calls
    calls += 1
    result = evidence["kill"]
    if result == "absent" or (result == "exit-race" and calls > 1):
        raise ProcessLookupError()
    if result == "denied":
        raise PermissionError()
    if result == "error":
        raise OSError("unavailable")
def read_stat(*args, **kwargs):
    result = evidence["read"]
    if result == "missing":
        raise FileNotFoundError()
    if result == "denied":
        raise PermissionError()
    if result == "error":
        raise OSError("unavailable")
    return io.StringIO(evidence["stat"])
os.kill = probe
builtins.open = read_stat
"#;
    Command::new("python3")
        .args(["-c", &format!("{faults}\n{source}"), &evidence.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn process_termination_stat_identity_and_read_errors_fail_closed() {
    let zombie = "42 (name with ) embedded ( parentheses)) Z 1 2 3";
    for (stat, terminated) in [
        (zombie, true),
        ("42 (simple) S 1 2 3", false),
        ("43 (foreign) Z 1 2 3", false),
        ("42 no-opening) Z 1 2 3", false),
        ("42 (unterminated Z 1 2 3", false),
        ("42 (empty-state)", false),
        ("42 (unknown-state) Q 1 2 3", false),
        ("42 (long-state) ZZ 1 2 3", false),
        ("not-a-pid (name) Z 1 2 3", false),
    ] {
        assert_eq!(
            process_termination_with_evidence(serde_json::json!({
                "pid": "42", "kill": "live", "read": "ok", "stat": stat,
            })),
            terminated,
            "stat evidence: {stat:?}"
        );
    }
    for (kill, read, terminated) in [
        ("live", "missing", false),
        ("denied", "missing", false),
        ("denied", "denied", false),
        ("live", "denied", false),
        ("live", "error", false),
        ("error", "error", false),
        ("exit-race", "missing", true),
        ("absent", "denied", true),
    ] {
        assert_eq!(
            process_termination_with_evidence(serde_json::json!({
                "pid": "42", "kill": kill, "read": read, "stat": zombie,
            })),
            terminated,
            "kill={kill}, read={read}"
        );
    }
}

#[test]
fn process_termination_positive_pid_and_non_linux_absence_required() {
    for pid in ["0", "-1", "", "word", "+42", " 42", "４２"] {
        assert!(!process_termination_with_evidence(serde_json::json!({
            "pid": pid, "kill": "absent", "read": "ok", "stat": "42 (name) Z 1",
        })));
    }
    for (kill, terminated) in [("live", false), ("denied", false), ("absent", true)] {
        assert_eq!(
            process_termination_with_evidence(serde_json::json!({
                "pid": "42", "kill": kill, "read": "ok", "stat": "42 (name) Z 1",
                "platform": "darwin",
            })),
            terminated
        );
    }
}

fn run_script(args: &[&str]) -> (i32, String) {
    let output = Command::new("bash")
        .arg(optin_script())
        .args(args)
        .output()
        .expect("spawn opt-in script");
    let code = output.status.code().unwrap_or(-1);
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (code, text)
}

/// Executes the script's exact definitions before its final CLI dispatch,
/// allowing path checks to run independently of activation.
fn run_script_functions(scope: &Scope, action: &str, args: &[&str]) -> (i32, String) {
    let source = fs::read_to_string(optin_script()).expect("read production restore functions");
    let (definitions, _) = source
        .rsplit_once("\ncase \"${1:-}\" in\n")
        .expect("production script has its final CLI dispatch");
    let script = scope.path("script-functions.sh");
    fs::write(
        &script,
        format!(
            "{definitions}\nRESTORE_HELPER=\"{}\"\n{action}\n",
            repo_root().join("scripts/rust-server-restore.py").display()
        ),
    )
    .expect("write exact script definitions fixture");
    let output = Command::new("bash")
        .arg(script)
        .args(args)
        .output()
        .expect("execute production script functions");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code().unwrap_or(-1), text)
}

fn read_manifest(path: &Path) -> serde_json::Value {
    let text = fs::read_to_string(path).unwrap_or_else(|_| panic!("read {}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("parse {}", path.display()))
}

fn manifest_str(manifest: &serde_json::Value, field: &str) -> String {
    manifest
        .get(field)
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("manifest field {field}"))
        .to_owned()
}

/// Sends one control request over the local socket and parses the one-line
/// JSON reply.
fn control_request(socket: &Path, request: &str) -> serde_json::Value {
    let mut stream = UnixStream::connect(socket).expect("connect control socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("control deadline");
    stream
        .write_all(request.as_bytes())
        .expect("send control request");
    stream.write_all(b"\n").expect("send control line");
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).expect("read control reply");
    serde_json::from_str(line.trim()).expect("parse control reply")
}

fn control_status(socket: &Path) -> serde_json::Value {
    control_request(socket, r#"{"op":"status"}"#)
}

fn set_manifest_field(manifest_path: &Path, field: &str, value: serde_json::Value) {
    let text = fs::read_to_string(manifest_path).expect("read manifest");
    let mut manifest: serde_json::Value = serde_json::from_str(&text).expect("parse manifest");
    manifest[field] = value;
    fs::write(
        manifest_path,
        serde_json::to_string_pretty(&manifest).expect("render manifest"),
    )
    .expect("write manifest");
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create copy dir");
    let mut children: Vec<PathBuf> = fs::read_dir(src)
        .expect("list source")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    children.sort();
    for child in children {
        let target = dst.join(child.file_name().expect("file name"));
        if child.is_dir() {
            copy_dir(&child, &target);
        } else {
            fs::copy(&child, &target).expect("copy file");
        }
    }
}

fn prepare_rust_world(world: &Path) {
    let output = Command::new(rust_bin())
        .args(["--serve", "--world"])
        .arg(world)
        .args(["--listen", "127.0.0.1:0", "--max-ticks", "0"])
        .output()
        .expect("run Rust gameplay host");
    assert!(
        output.status.success(),
        "Rust gameplay host failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn activate(world: &Path, backup: &Path, run: &Path, extra: &[&str]) -> (i32, String) {
    let rust = rust_bin();
    let mut args = vec![
        "activate",
        "--world",
        world.to_str().unwrap(),
        "--backup",
        backup.to_str().unwrap(),
        "--run-dir",
        run.to_str().unwrap(),
        "--rust-bin",
        rust.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    run_script(&args)
}

fn script_activate(world: &Path, backup: &Path, run: &Path) -> PathBuf {
    let (code, output) = activate(world, backup, run, &[]);
    assert_eq!(code, 0, "activation failed in {}: {output}", run.display());
    let manifest = run.join(MANIFEST_BASENAME);
    assert!(manifest.is_file(), "activate writes manifest: {output}");
    manifest
}

fn script_restore(manifest: &Path) -> (i32, String) {
    run_script(&["restore", "--manifest", manifest.to_str().unwrap()])
}

fn assert_single_rust_owner(manifest: &serde_json::Value, socket: &Path) {
    let nonce = manifest_str(manifest, "start_nonce");
    let status = control_status(socket);
    assert_eq!(
        status.get("nonce").and_then(|value| value.as_str()),
        Some(nonce.as_str()),
        "control nonce matches the manifest owner"
    );
    assert_eq!(
        status.get("phase").and_then(|value| value.as_str()),
        Some("RustRunning"),
        "control reports the running phase"
    );
}

#[test]
fn activation_rejects_overlapping_world_and_backup() {
    for backup_inside in [true, false] {
        let scope = Scope::fresh("overlap");
        let run = scope.path("run");
        let outer = run.join("outer");
        let inner = outer.join("inner");
        let (world, backup) = if backup_inside {
            (&outer, &inner)
        } else {
            (&inner, &outer)
        };
        prepare_rust_world(world);
        let before = tree_hash(&outer, &[LOCK_BASENAME]);
        let (code, output) = activate(world, backup, &run, &[]);
        assert_ne!(code, 0, "overlapping activation must fail: {output}");
        assert!(output.contains("FAIL invalid_manifest"), "{output}");
        assert_eq!(tree_hash(&outer, &[LOCK_BASENAME]), before);
        assert!(!run.join(MANIFEST_BASENAME).exists());
        assert!(!run.join("control.sock").exists());
        WorldLease::acquire(world).expect("overlap refusal leaves the world unlocked");
    }
}

#[test]
fn activation_checks_current_backup_identity_before_adoption() {
    for case in [
        "missing",
        "malformed",
        "wrong-source",
        "wrong-seed",
        "extra-field",
        "valid",
    ] {
        let scope = Scope::fresh(case);
        let run = scope.path("run");
        let world = run.join("world");
        let backup = run.join("backup");
        prepare_rust_world(&world);
        let before = tree_hash(&world, &[LOCK_BASENAME]);
        let metadata = storage::decode_world_metadata(&fs::read(world.join("world.meta")).unwrap())
            .expect("decode Rust world metadata");
        let mut disk = DiskStore::open(
            &world,
            DiskOptions {
                create: metadata,
                region_handle_cap: 1,
            },
        )
        .unwrap();
        disk.backup(&backup, &IoCancellation::new()).unwrap();
        disk.close().unwrap();
        let identity = backup.join(BACKUP_IDENTITY_BASENAME);
        match case {
            "missing" => fs::remove_file(&identity).unwrap(),
            "malformed" => fs::write(&identity, "{ truncated identity").unwrap(),
            "wrong-source" => {
                set_manifest_field(&identity, "source", serde_json::json!("/tmp/wrong"));
            }
            "extra-field" => set_manifest_field(&identity, "extra", serde_json::json!(true)),
            "wrong-seed" => set_manifest_field(&identity, "seed", serde_json::json!(-3)),
            _ => {}
        }
        let valid = case == "valid";
        let backup_before = tree_hash(&backup, &[]);
        let (dry_code, dry_output) = activate(&world, &backup, &run, &["--dry-run"]);
        assert_eq!(dry_code == 0, valid, "{case}: {dry_output}");
        assert!(!run.join(MANIFEST_BASENAME).exists());
        let (code, output) = activate(&world, &backup, &run, &[]);
        assert_eq!(code == 0, valid, "{case}: {output}");
        if !valid {
            assert!(dry_output.contains("FAIL backup_mismatch"), "{dry_output}");
            assert!(output.contains("FAIL backup_mismatch"), "{output}");
            assert!(!run.join(MANIFEST_BASENAME).exists());
            assert!(!run.join("control.sock").exists());
        } else {
            let record = quiesce_rust(&run.join(MANIFEST_BASENAME));
            assert_eq!(record["backup_tree_sha256"], before);
        }
        assert_eq!(tree_hash(&backup, &[]), backup_before);
        assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), before);
        WorldLease::acquire(&world).expect("world unlocked after check");
    }
}

#[test]
fn actual_activation_and_restore_reopen_the_current_rust_world() {
    let scope = Scope::fresh("restore");
    let run = scope.path("run");
    let world = run.join("world");
    let backup = run.join("backups/first");
    prepare_rust_world(&world);
    let metadata_path = world.join("world.meta");
    let mut metadata = storage::decode_world_metadata(&fs::read(&metadata_path).unwrap()).unwrap();
    metadata.seed = -0x0102_0304_0506_0708;
    fs::write(
        &metadata_path,
        storage::encode_world_metadata(&metadata).unwrap(),
    )
    .unwrap();

    let before = tree_hash(&world, &[LOCK_BASENAME]);
    let (dry_code, dry_output) = activate(&world, &backup, &run, &["--dry-run"]);
    assert_eq!(dry_code, 0, "{dry_output}");
    assert!(!backup.exists());
    assert!(!run.join(MANIFEST_BASENAME).exists());
    let manifest = script_activate(&world, &backup, &run);
    let record = read_manifest(&manifest);
    let socket = PathBuf::from(manifest_str(&record, "control_socket"));
    assert_single_rust_owner(&record, &socket);
    assert!(WorldLease::acquire(&world).is_err());

    let run_guard = File::open(&run).unwrap();
    run_guard.try_lock().unwrap();
    for attempt in [
        activate(&world, &backup, &run, &[]),
        script_restore(&manifest),
    ] {
        assert_ne!(attempt.0, 0, "concurrent command must refuse");
        assert!(attempt.1.contains("FAIL writer_live"), "{}", attempt.1);
    }
    run_guard.unlock().unwrap();
    assert_eq!(read_manifest(&manifest), record);

    let (code, output) = activate(&world, &backup, &run, &[]);
    assert_eq!(code, 0, "{output}");
    assert_eq!(read_manifest(&manifest), record);
    assert_eq!(
        read_manifest(&backup.join(BACKUP_IDENTITY_BASENAME)),
        serde_json::json!({ "source": world, "seed": metadata.seed })
    );
    assert!(!backup.join(LOCK_BASENAME).exists());

    let backup_metadata = backup.join("world.meta");
    let saved = fs::read(&backup_metadata).unwrap();
    let mut corrupted = saved.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    fs::write(&backup_metadata, corrupted).unwrap();
    let (code, output) = script_restore(&manifest);
    assert_ne!(code, 0, "{output}");
    assert!(output.contains("FAIL backup_mismatch"), "{output}");
    assert_single_rust_owner(&record, &socket);
    assert_eq!(read_manifest(&manifest), record);
    fs::write(backup_metadata, saved).unwrap();

    fs::write(world.join("later.dat"), b"current").unwrap();
    let (code, output) = script_restore(&manifest);
    assert_eq!(code, 0, "{output}");
    let restored = read_manifest(&manifest);
    assert_eq!(restored["phase"], "Quiescent");
    assert_eq!(restored["restore_stage"], "backup_installed");
    assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), before);
    let nonce = manifest_str(&restored, "start_nonce");
    let retired = run.join(format!("world.retired.{nonce}"));
    assert_eq!(fs::read(retired.join("later.dat")).unwrap(), b"current");
    assert_eq!(
        storage::decode_world_metadata(&fs::read(&metadata_path).unwrap()).unwrap(),
        metadata
    );

    script_activate(&world, &backup, &run);
    let reactivated = quiesce_rust(&manifest);
    assert_ne!(reactivated["start_nonce"], restored["start_nonce"]);
    assert!(reactivated["restore_stage"].is_null());
    fs::write(world.join("later.dat"), b"next activation").unwrap();
    let (code, output) = script_restore(&manifest);
    assert_eq!(code, 0, "{output}");
    assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), before);
    assert_eq!(fs::read(retired.join("later.dat")).unwrap(), b"current");
}

#[test]
fn restore_after_failed_reactivation_requires_the_original_lease() {
    let scope = Scope::fresh("bad-restart");
    let run = scope.path("run");
    let world = run.join("world");
    let backup = run.join("backup");
    prepare_rust_world(&world);
    let manifest = script_activate(&world, &backup, &run);
    let quiescent = quiesce_rust(&manifest);
    assert_eq!(quiescent["phase"], "Quiescent");

    let backup_before = tree_hash(&backup, &[]);
    let world_before = tree_hash(&world, &[LOCK_BASENAME]);
    let metadata = world.join("world.meta");
    let mut corrupt = fs::read(&metadata).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    fs::write(&metadata, &corrupt).unwrap();
    let corrupt_tree = tree_hash(&world, &[LOCK_BASENAME]);

    let (code, output) = activate(&world, &backup, &run, &[]);
    assert_ne!(code, 0, "{output}");
    assert!(output.contains("FAIL activation_failed"), "{output}");
    let log = fs::read_to_string(run.join("rust-server.log")).unwrap();
    assert!(log.contains("stored metadata does not decode"), "{log}");

    let lock = world.join(LOCK_BASENAME);
    let original_lock = run.join("original.lock");
    fs::rename(&lock, &original_lock).unwrap();
    fs::write(&lock, b"").unwrap();
    let (code, output) = activate(&world, &backup, &run, &[]);
    assert_ne!(code, 0, "{output}");
    let (code, output) = script_restore(&manifest);
    assert_ne!(code, 0, "{output}");
    assert!(output.contains("FAIL identity_mismatch"), "{output}");
    assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), corrupt_tree);

    fs::rename(original_lock, lock).unwrap();
    let (code, output) = script_restore(&manifest);
    assert_eq!(code, 0, "{output}");
    assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), world_before);
    assert_eq!(tree_hash(&backup, &[]), backup_before);
    let nonce = manifest_str(&read_manifest(&manifest), "start_nonce");
    let retired = run.join(format!("world.retired.{nonce}"));
    assert_eq!(tree_hash(&retired, &[LOCK_BASENAME]), corrupt_tree);
}

#[test]
fn confine_paths_rejects_overlapping_managed_trees() {
    let scope = Scope::fresh("confine");
    let run = scope.path("run");
    let world = run.join("world");
    let backup = run.join("backup");
    let world_text = world.to_string_lossy();
    let backup_text = backup.to_string_lossy();
    let run_text = run.to_string_lossy();
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &backup_text, &run_text],
    );
    assert_eq!(code, 0, "sibling world and backup confine: {output}");

    let prefix_sibling = run.join("world-copy");
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &prefix_sibling.to_string_lossy(), &run_text],
    );
    assert_eq!(code, 0, "near-prefix sibling names confine: {output}");

    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &world_text, &run_text],
    );
    assert_ne!(code, 0, "coinciding world and backup refuse: {output}");
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );

    let nested_backup = world.join("backup");
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &nested_backup.to_string_lossy(), &run_text],
    );
    assert_ne!(code, 0, "backup nested inside the world refuses: {output}");
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );

    let nested_world = backup.join("world");
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&nested_world.to_string_lossy(), &backup_text, &run_text],
    );
    assert_ne!(code, 0, "world nested inside the backup refuses: {output}");
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );
}

#[test]
fn confine_paths_rejects_native_directory_alias_overlap() {
    use std::os::unix::fs::MetadataExt;

    let scope = Scope::fresh("case-alias");
    let run = scope.path("run");
    let world = run.join("world");
    let backup = run.join("backup");
    fs::create_dir_all(&world).expect("create world");
    fs::create_dir_all(backup.join("world")).expect("create nested backup world");
    let run_text = run.to_string_lossy();
    let world_text = world.to_string_lossy();
    let backup_text = backup.to_string_lossy();
    let world_meta = fs::metadata(&world).expect("stat world");
    let world_identity = (world_meta.dev(), world_meta.ino());
    let upper_world = run.join("WORLD");
    let upper_world_text = upper_world.to_string_lossy();
    let alias_matches = fs::metadata(&upper_world)
        .map(|meta| (meta.dev(), meta.ino()) == world_identity)
        .unwrap_or(false);
    if !alias_matches {
        // A case-sensitive filesystem keeps each spelling as its own absent
        // path, so the shared-inode refusals cannot be observed here; prove
        // the distinct spellings instead of pretending alias coverage.
        assert!(
            fs::metadata(&upper_world).is_err(),
            "upper-case world stays a distinct path"
        );
        assert!(
            fs::metadata(run.join("BACKUP")).is_err(),
            "upper-case backup stays a distinct path"
        );
        return;
    }
    let upper_backup = upper_world.join("backup");
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &upper_backup.to_string_lossy(), &run_text],
    );
    assert_ne!(code, 0, "case-aliased nested backup refuses: {output}");
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );

    let upper_nested_world = run.join("BACKUP").join("world");
    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[
            &upper_nested_world.to_string_lossy(),
            &backup_text,
            &run_text,
        ],
    );
    assert_ne!(code, 0, "case-aliased nested world refuses: {output}");
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );

    let (code, output) = run_script_functions(
        &scope,
        "confine_paths \"$1\" \"$2\" \"$3\"",
        &[&world_text, &upper_world_text, &run_text],
    );
    assert_ne!(
        code, 0,
        "one directory under two spellings refuses: {output}"
    );
    assert!(
        output.contains("invalid_manifest"),
        "refusal names invalid_manifest: {output}"
    );
}

#[test]
fn manifest_fixture_shape_matches_a_live_activation() {
    let fixture =
        read_manifest(&repo_root().join("testdata/runtime-migration/server/activation.json"));
    let scope = Scope::fresh("fixture");
    let run = scope.path("run");
    let world = run.join("world");
    prepare_rust_world(&world);
    let record = quiesce_rust(&script_activate(&world, &run.join("backup"), &run));
    assert_eq!(
        fixture.as_object().unwrap().keys().collect::<Vec<_>>(),
        record.as_object().unwrap().keys().collect::<Vec<_>>()
    );
    assert_eq!(fixture["phase"], "Prepared");
    assert!(fixture["restore_stage"].is_null());
}

fn quiesce_rust(manifest_path: &Path) -> serde_json::Value {
    let manifest = read_manifest(manifest_path);
    let socket = PathBuf::from(manifest_str(&manifest, "control_socket"));
    let pid = manifest
        .get("pid")
        .and_then(|v| v.as_u64())
        .expect("rust pid") as u32;
    let reply = control_request(&socket, r#"{"op":"shutdown","deadline_ms":5000}"#);
    assert_eq!(
        reply.get("phase").and_then(|v| v.as_str()),
        Some("Quiescent"),
        "orderly shutdown quiesces"
    );
    assert!(
        wait_pid_gone(pid, Duration::from_secs(30)),
        "rust exits after shutdown"
    );
    read_manifest(manifest_path)
}

#[test]
fn control_rejects_world_actions() {
    let scope = Scope::fresh("control");
    let run_dir = scope.path("run");
    let world = run_dir.join("world");
    let backup = run_dir.join("backup");
    prepare_rust_world(&world);
    let manifest_path = script_activate(&world, &backup, &run_dir);
    let manifest = read_manifest(&manifest_path);
    let socket = PathBuf::from(manifest_str(&manifest, "control_socket"));

    for request in [
        r#"{"op":"write_world"}"#,
        r#"{"op":"submit_command"}"#,
        r#"{"op":"shutdown","deadline_ms":31000}"#,
    ] {
        let reply = control_request(&socket, request);
        assert!(
            reply.get("error").is_some(),
            "control exposes no world action: {request} -> {reply}"
        );
    }
    let status = control_status(&socket);
    assert_eq!(
        status.get("phase").and_then(|value| value.as_str()),
        Some("RustRunning"),
        "rejected requests leave the phase untouched"
    );

    let rust_pid = read_manifest(&manifest_path)
        .get("pid")
        .and_then(|v| v.as_u64())
        .expect("rust pid") as u32;
    let shutdown = control_request(&socket, r#"{"op":"shutdown","deadline_ms":5000}"#);
    assert_eq!(
        shutdown.get("phase").and_then(|v| v.as_str()),
        Some("Quiescent")
    );
    assert!(wait_pid_gone(rust_pid, Duration::from_secs(30)));
}

/// Real activated process retained until the control deadline assertions
/// finish; failed assertions must not leave a world owner behind.
struct ControlOwner {
    _scope: Scope,
    socket: PathBuf,
    pid: u32,
}

impl ControlOwner {
    fn start(case: &str) -> Self {
        let scope = Scope::fresh(case);
        let run = scope.path("run");
        let world = run.join("world");
        prepare_rust_world(&world);
        let manifest_path = script_activate(&world, &run.join("backup"), &run);
        let manifest = read_manifest(&manifest_path);
        Self {
            _scope: scope,
            socket: PathBuf::from(manifest_str(&manifest, "control_socket")),
            pid: manifest["pid"].as_u64().expect("activated pid") as u32,
        }
    }

    fn shutdown(&self) {
        let reply =
            bounded_control_request(&self.socket, r#"{"op":"shutdown","deadline_ms":5000}"#);
        assert_eq!(reply["phase"], "Quiescent");
        assert!(wait_pid_gone(self.pid, Duration::from_secs(5)));
    }
}

impl Drop for ControlOwner {
    fn drop(&mut self) {
        kill_pid(self.pid);
        let _ = wait_pid_gone(self.pid, Duration::from_secs(5));
    }
}

fn bounded_control_request(socket: &Path, request: &str) -> serde_json::Value {
    let mut stream = UnixStream::connect(socket).expect("connect bounded control client");
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("bounded reply timeout");
    stream
        .write_all(request.as_bytes())
        .expect("control request");
    stream.write_all(b"\n").expect("control newline");
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .expect("control must progress within 500 ms");
    serde_json::from_str(line.trim()).expect("bounded control response")
}

#[test]
fn control_incomplete_request_cannot_block_shutdown() {
    let owner = ControlOwner::start("control-stall");
    let mut stalled = UnixStream::connect(&owner.socket).expect("connect stalled client");
    stalled.write_all(b"{").expect("partial JSON");
    let start = Instant::now();
    owner.shutdown();
    assert!(start.elapsed() < Duration::from_millis(500));
}

#[test]
fn control_oversized_request_is_retired_before_next_request() {
    let owner = ControlOwner::start("control-size");
    let mut oversized = UnixStream::connect(&owner.socket).expect("connect oversized client");
    oversized
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("oversized reply timeout");
    oversized.write_all(&[b'x'; 4097]).expect("oversized JSON");
    let mut line = String::new();
    BufReader::new(oversized)
        .read_line(&mut line)
        .expect("oversized request must be refused without a newline");
    let reply: serde_json::Value = serde_json::from_str(line.trim()).expect("oversized refusal");
    assert!(matches!(
        reply["error"].as_str(),
        Some("malformed" | "request_too_large")
    ));
    let status = bounded_control_request(&owner.socket, r#"{"op":"status"}"#);
    assert_eq!(status["phase"], "RustRunning");
    owner.shutdown();
}

#[test]
fn control_dribbled_request_obeys_absolute_deadline() {
    let owner = ControlOwner::start("control-drip");
    let mut dribbled = UnixStream::connect(&owner.socket).expect("connect dribbling client");
    dribbled
        .set_read_timeout(Some(Duration::from_millis(350)))
        .expect("retirement scheduling tolerance");
    dribbled.write_all(b"{").expect("first dribbled byte");
    let mut sender = dribbled.try_clone().expect("clone dribbling socket");
    let start = Instant::now();
    let writer = std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(20));
            if sender.write_all(b" ").is_err() {
                break;
            }
        }
    });
    let mut byte = [0];
    let retired = dribbled.read(&mut byte);
    let elapsed = start.elapsed();
    writer.join().expect("dribbling sender finishes");
    assert!(
        control_connection_retired(&retired),
        "connection not retired: {retired:?}"
    );
    assert!(elapsed < Duration::from_millis(350));
    owner.shutdown();
}

// A read timeout or live connection must not qualify as server retirement.
fn control_connection_retired(result: &std::io::Result<usize>) -> bool {
    matches!(result, Ok(0))
        || matches!(result, Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset)
}

#[test]
fn control_retirement_accepts_only_eof_or_reset() {
    use std::io::{Error, ErrorKind};
    assert!(control_connection_retired(&Ok(0)));
    assert!(control_connection_retired(&Err(Error::from(
        ErrorKind::ConnectionReset
    ))));
    assert!(!control_connection_retired(&Ok(1)));
    for kind in [
        ErrorKind::WouldBlock,
        ErrorKind::TimedOut,
        ErrorKind::BrokenPipe,
        ErrorKind::UnexpectedEof,
        ErrorKind::Other,
    ] {
        assert!(!control_connection_retired(&Err(Error::from(kind))));
    }
}
