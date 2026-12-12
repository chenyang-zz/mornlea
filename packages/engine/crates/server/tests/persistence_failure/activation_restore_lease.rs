//! Actual restore ownership and native directory transition consumers.

use super::*;
use server::store::lease::WorldLease;
use std::os::unix::fs::MetadataExt;

fn inode(path: &Path) -> (u64, u64) {
    let info = fs::symlink_metadata(path).expect("stat real inode");
    (info.dev(), info.ino())
}

/// End semantic ownership explicitly so an unrelated fork's inherited file
/// description cannot keep a released test guard locked until its exec.
fn release_guard(mut guard: WorldLease) {
    guard.release().expect("release owned native test lease");
    drop(guard);
}

fn lease_refuses(root: &Path) -> bool {
    match WorldLease::acquire(root) {
        Err(_) => true,
        Ok(guard) => {
            release_guard(guard);
            false
        }
    }
}

fn rust_refuses(scope: &Scope, world: &Path) {
    let log_path = scope.path("refused-rust.log");
    let log = File::create(&log_path).expect("refusal log");
    let mut child = TerminationChild(
        Command::new(rust_bin())
            .args(["--serve", "--world"])
            .arg(world)
            .args(["--listen", "127.0.0.1:0", "--max-ticks", "0"])
            .stdout(log.try_clone().expect("clone log"))
            .stderr(log)
            .spawn()
            .expect("spawn actual Rust writer"),
    );
    assert!(wait_until(Duration::from_secs(15), || {
        child.0.try_wait().expect("poll Rust").is_some()
    }));
    assert!(!child.0.wait().expect("collect refused Rust").success());
    let log = fs::read_to_string(log_path).expect("read refusal");
    assert!(
        log.contains("WouldBlock"),
        "actual native lock refusal: {log}"
    );
}

#[test]
fn held_real_world_lease_refuses_exact_restore_wrapper_without_mutation() {
    let scope = Scope::fresh("held-restore");
    let run = scope.path("run");
    let world = run.join("world");
    let backup = run.join("backup");
    prepare_rust_world(&world);
    let manifest = script_activate(&world, &backup, &run);
    let record = quiesce_rust(&manifest);
    let nonce = manifest_str(&record, "start_nonce");
    let before = fs::read(&manifest).expect("manifest before");
    let current = tree_hash(&world, &[LOCK_BASENAME]);
    let backup_hash = tree_hash(&backup, &[LOCK_BASENAME, BACKUP_IDENTITY_BASENAME]);
    let directory = inode(&world);
    let lock = inode(&world.join(LOCK_BASENAME));
    let owner = WorldLease::acquire(&world).expect("hold actual Rust lease");
    let (code, output) = script_restore(&manifest);
    assert_ne!(
        code, 0,
        "held native lease must refuse restoration: {output}"
    );
    assert!(output.contains("FAIL writer_live"), "{output}");
    assert_eq!(fs::read(&manifest).expect("manifest after"), before);
    assert_eq!(tree_hash(&world, &[LOCK_BASENAME]), current);
    assert_eq!(
        tree_hash(&backup, &[LOCK_BASENAME, BACKUP_IDENTITY_BASENAME]),
        backup_hash
    );
    assert_eq!(inode(&world), directory);
    assert_eq!(inode(&world.join(LOCK_BASENAME)), lock);
    assert!(!PathBuf::from(format!("{}.restore.{nonce}", world.display())).exists());
    assert!(!PathBuf::from(format!("{}.retired.{nonce}", world.display())).exists());
    rust_refuses(&scope, &world);
    release_guard(owner);
    release_guard(WorldLease::acquire(&world).expect("lease releases after checked owner release"));
}

struct RestoreFixture {
    scope: Scope,
    manifest: PathBuf,
    world: PathBuf,
    backup: PathBuf,
    directory: (u64, u64),
    lock: (u64, u64),
}

impl RestoreFixture {
    fn new(name: &str, equal: bool) -> Self {
        let scope = Scope::fresh(name);
        let run = scope.path("run");
        let world = run.join("world");
        let backup = run.join("backup");
        prepare_rust_world(&world);
        let manifest = script_activate(&world, &backup, &run);
        quiesce_rust(&manifest);
        if !equal {
            fs::write(world.join("original-only.dat"), b"retained original bytes")
                .expect("distinguish the original directory role");
        }
        let directory = inode(&world);
        let lock = inode(&world.join(LOCK_BASENAME));
        Self {
            scope,
            manifest,
            world,
            backup,
            directory,
            lock,
        }
    }

    fn sibling(&self, kind: &str) -> PathBuf {
        let nonce = manifest_str(&read_manifest(&self.manifest), "start_nonce");
        PathBuf::from(format!("{}.{kind}.{nonce}", self.world.display()))
    }

    fn assert_installed(&self) {
        let record = read_manifest(&self.manifest);
        assert_eq!(record["restore_stage"], "backup_installed");
        assert_eq!(
            record["restore_directory_identity"],
            format!("{}:{}", self.directory.0, self.directory.1)
        );
        assert_eq!(inode(&self.sibling("retired")), self.directory);
        assert_eq!(inode(&self.world.join(LOCK_BASENAME)), self.lock);
        assert_eq!(
            inode(&self.sibling("retired").join(LOCK_BASENAME)),
            self.lock
        );
        assert_eq!(
            tree_hash(&self.world, &[LOCK_BASENAME]),
            tree_hash(&self.backup, &[LOCK_BASENAME, BACKUP_IDENTITY_BASENAME])
        );
        assert!(!self.sibling("restore").exists());
        let guard = WorldLease::acquire(&self.world).expect("completed helper released its lease");
        assert!(lease_refuses(&self.sibling("retired")));
        release_guard(guard);
    }

    fn actual_restart(&self) {
        let metadata = fs::read(self.backup.join("world.meta")).unwrap();
        prepare_rust_world(&self.world);
        assert_eq!(
            storage::decode_world_metadata(&fs::read(self.world.join("world.meta")).unwrap())
                .unwrap()
                .seed,
            storage::decode_world_metadata(&metadata).unwrap().seed
        );
    }
}

/// Own only this helper process; collection never reaps another case's writer.
struct HelperChild {
    child: Child,
    marker: PathBuf,
    log: PathBuf,
}

impl HelperChild {
    fn paused(fixture: &RestoreFixture, selected: &str) -> Self {
        let marker = fixture.scope.path("restore-boundary");
        if marker.exists() {
            fs::remove_file(&marker).expect("clear prior collected helper boundary");
        }
        let log = fixture.scope.path("restore-helper.log");
        let handle = File::create(&log).expect("helper log");
        let source = r#"
import importlib.util, pathlib, select, sys
spec = importlib.util.spec_from_file_location('restore', sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
def boundary(name):
    if name == sys.argv[6]:
        pathlib.Path(sys.argv[7]).write_text(name)
        if not select.select([sys.stdin], [], [], 15)[0]:
            raise RuntimeError('owned boundary deadline expired')
        if sys.stdin.readline().strip() != 'continue':
            raise RuntimeError('owned boundary refused continuation')
try:
    module._restore(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]),
                    pathlib.Path(sys.argv[4]), sys.argv[5], boundary=boundary)
except module.Refusal as error:
    print('FAIL', error.code, error, file=sys.stderr)
    sys.exit(1)
"#;
        let child = Command::new("python3")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .args(["-c", source])
            .arg(repo_root().join("scripts/rust-server-restore.py"))
            .arg(&fixture.manifest)
            .arg(&fixture.world)
            .arg(&fixture.backup)
            .arg(manifest_str(
                &read_manifest(&fixture.manifest),
                "start_nonce",
            ))
            .arg(selected)
            .arg(&marker)
            .stdin(Stdio::piped())
            .stdout(handle.try_clone().expect("clone helper log"))
            .stderr(handle)
            .spawn()
            .expect("spawn actual restore constructor");
        let mut owned = Self { child, marker, log };
        assert!(
            wait_until(Duration::from_secs(15), || {
                if owned.child.try_wait().expect("poll helper").is_some() {
                    panic!(
                        "helper exited before {selected}: {}",
                        fs::read_to_string(&owned.log).unwrap()
                    );
                }
                owned.marker.exists()
            }),
            "helper never reached {selected}"
        );
        assert_eq!(fs::read_to_string(&owned.marker).unwrap(), selected);
        owned
    }

    fn resume(&mut self) {
        self.child
            .stdin
            .take()
            .expect("owned helper input")
            .write_all(b"continue\n")
            .expect("resume helper");
        assert!(
            wait_until(Duration::from_secs(15), || self
                .child
                .try_wait()
                .unwrap()
                .is_some()),
            "helper never completed"
        );
        assert!(
            self.child.wait().unwrap().success(),
            "actual helper: {}",
            fs::read_to_string(&self.log).unwrap()
        );
    }

    fn kill_collect(&mut self) {
        self.child.kill().expect("kill paused owned helper");
        assert!(wait_until(Duration::from_secs(15), || self
            .child
            .try_wait()
            .unwrap()
            .is_some()));
        self.child.wait().expect("collect owned helper");
    }
}

impl Drop for HelperChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn actual_boundaries_hold_one_inode_against_rust_writers() {
    for boundary in ["staged", "swapped", "installed"] {
        let fixture = RestoreFixture::new(boundary, false);
        let backup_before = tree_hash(&fixture.backup, &[LOCK_BASENAME]);
        let original_hash = tree_hash(&fixture.world, &[LOCK_BASENAME]);
        let mut helper = HelperChild::paused(&fixture, boundary);
        assert!(
            fixture.world.is_dir(),
            "canonical world remains present at {boundary}"
        );
        for root in [
            &fixture.world,
            &fixture.sibling("restore"),
            &fixture.sibling("retired"),
        ] {
            if root.exists() {
                assert_eq!(inode(&root.join(LOCK_BASENAME)), fixture.lock);
                assert!(
                    lease_refuses(root),
                    "Rust refuses {boundary} at {}",
                    root.display()
                );
                rust_refuses(&fixture.scope, root);
            }
        }
        assert_eq!(
            read_manifest(&fixture.manifest)["restore_original_tree_sha256"],
            original_hash
        );
        helper.resume();
        fixture.assert_installed();
        assert_eq!(tree_hash(&fixture.backup, &[LOCK_BASENAME]), backup_before);
    }
}

#[test]
fn kill_after_exact_exchange_or_retirement_resumes_with_directory_roles_even_for_equal_hashes() {
    for boundary in ["swapped", "retired"] {
        for equal in [false, true] {
            let fixture = RestoreFixture::new(boundary, equal);
            let backup_before = tree_hash(&fixture.backup, &[LOCK_BASENAME]);
            let mut helper = HelperChild::paused(&fixture, boundary);
            let record = read_manifest(&fixture.manifest);
            assert_eq!(
                record["restore_stage"],
                if boundary == "swapped" {
                    "staged"
                } else {
                    "swapped"
                }
            );
            assert_eq!(
                inode(&fixture.sibling(if boundary == "swapped" {
                    "restore"
                } else {
                    "retired"
                })),
                fixture.directory
            );
            assert_ne!(inode(&fixture.world), fixture.directory);
            assert_eq!(inode(&fixture.world.join(LOCK_BASENAME)), fixture.lock);
            helper.kill_collect();
            release_guard(
                WorldLease::acquire(&fixture.world).expect("kill releases native helper lock"),
            );
            let (code, output) = script_restore(&fixture.manifest);
            assert_eq!(code, 0, "actual shell crash continuation: {output}");
            fixture.assert_installed();
            assert_eq!(tree_hash(&fixture.backup, &[LOCK_BASENAME]), backup_before);
            fixture.actual_restart();
        }
    }
}

#[test]
fn installed_restore_is_idempotent_and_rejects_a_live_owner_through_each_alias() {
    let fixture = RestoreFixture::new("idempotent", false);
    let (code, output) = script_restore(&fixture.manifest);
    assert_eq!(code, 0, "{output}");
    fixture.assert_installed();
    let before = fs::read(&fixture.manifest).unwrap();
    let current = inode(&fixture.world);
    for _ in 0..2 {
        let (code, output) = script_restore(&fixture.manifest);
        assert_eq!(code, 0, "{output}");
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        assert_eq!(inode(&fixture.world), current);
    }
    for root in [&fixture.world, &fixture.sibling("retired")] {
        let guard = WorldLease::acquire(root).expect("hold an actual installed alias");
        let (code, output) = script_restore(&fixture.manifest);
        assert_ne!(code, 0);
        assert!(output.contains("FAIL writer_live"), "{output}");
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        release_guard(guard);
    }
}

fn constructor(fixture: &RestoreFixture, setup: &str) -> (i32, String) {
    let log = fixture.scope.path("defensive-helper.log");
    let handle = File::create(&log).unwrap();
    let source = format!(
        r#"
import importlib.util, pathlib, sys
spec = importlib.util.spec_from_file_location('restore', sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
{setup}
try:
    module._restore(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]),
                    pathlib.Path(sys.argv[4]), sys.argv[5])
except module.Refusal as error:
    print('FAIL', error.code, error, file=sys.stderr)
    sys.exit(1)
"#
    );
    let child = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .args(["-c", &source])
        .arg(repo_root().join("scripts/rust-server-restore.py"))
        .arg(&fixture.manifest)
        .arg(&fixture.world)
        .arg(&fixture.backup)
        .arg(manifest_str(
            &read_manifest(&fixture.manifest),
            "start_nonce",
        ))
        .stdout(handle.try_clone().unwrap())
        .stderr(handle)
        .spawn()
        .expect("spawn actual defensive constructor");
    let mut owned = HelperChild {
        child,
        log,
        marker: fixture.scope.path("unused"),
    };
    assert!(wait_until(Duration::from_secs(15), || owned
        .child
        .try_wait()
        .unwrap()
        .is_some()));
    let code = owned.child.wait().unwrap().code().unwrap_or(-1);
    (code, fs::read_to_string(&owned.log).unwrap())
}

#[test]
fn native_unavailable_copy_failure_and_barrier_failure_keep_real_artifacts() {
    for (fault, artifacts) in [
        (
            "module.ctypes.CDLL = lambda *args, **kwargs: object()",
            false,
        ),
        (
            "def failed_copy(backup, staged):\n    staged.mkdir()\n    raise OSError('typed injected copy failure')\nmodule._copy = failed_copy",
            true,
        ),
        (
            "real_sync = module._sync\ndef failed_sync(path):\n    if '.restore.' in str(path):\n        raise OSError('typed injected barrier failure')\n    real_sync(path)\nmodule._sync = failed_sync",
            true,
        ),
    ] {
        let fixture = RestoreFixture::new("defensive", false);
        let before = fs::read(&fixture.manifest).unwrap();
        let world = tree_hash(&fixture.world, &[LOCK_BASENAME]);
        let backup = tree_hash(&fixture.backup, &[LOCK_BASENAME]);
        let (code, output) = constructor(&fixture, fault);
        assert_ne!(code, 0);
        assert!(output.contains("FAIL restore_failed"), "{output}");
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        assert_eq!(inode(&fixture.world), fixture.directory);
        assert_eq!(inode(&fixture.world.join(LOCK_BASENAME)), fixture.lock);
        assert_eq!(tree_hash(&fixture.world, &[LOCK_BASENAME]), world);
        assert_eq!(tree_hash(&fixture.backup, &[LOCK_BASENAME]), backup);
        assert_eq!(fixture.sibling("restore").exists(), artifacts);
        assert!(!fixture.sibling("retired").exists());
        release_guard(
            WorldLease::acquire(&fixture.world).expect("typed refusal releases actual lease"),
        );
    }
}

#[test]
fn strict_manifest_backup_and_lock_identity_refuse_before_mutation() {
    for kind in [
        "duplicate",
        "absent-stage",
        "wrong-lease",
        "wrong-directory",
        "backup-duplicate",
        "special-backup",
    ] {
        let fixture = RestoreFixture::new("invalid", false);
        let mut record = read_manifest(&fixture.manifest);
        let expected = match kind {
            "duplicate" => {
                let source = fs::read_to_string(&fixture.manifest).unwrap();
                fs::write(
                    &fixture.manifest,
                    source.replacen('{', "{\"restore_stage\": null,", 1),
                )
                .unwrap();
                "invalid_manifest"
            }
            "absent-stage" => {
                record.as_object_mut().unwrap().remove("restore_stage");
                fs::write(&fixture.manifest, serde_json::to_vec(&record).unwrap()).unwrap();
                "invalid_manifest"
            }
            "wrong-lease" => {
                set_manifest_field(
                    &fixture.manifest,
                    "lease_identity",
                    serde_json::json!("world.lock:0:1"),
                );
                "identity_mismatch"
            }
            "wrong-directory" => {
                copy_dir(&fixture.backup, &fixture.sibling("restore"));
                set_manifest_field(
                    &fixture.manifest,
                    "restore_stage",
                    serde_json::json!("staged"),
                );
                set_manifest_field(
                    &fixture.manifest,
                    "restore_directory_identity",
                    serde_json::json!("0:1"),
                );
                set_manifest_field(
                    &fixture.manifest,
                    "restore_original_tree_sha256",
                    serde_json::json!(tree_hash(&fixture.world, &[LOCK_BASENAME])),
                );
                "restore_failed"
            }
            "backup-duplicate" => {
                let identity = fixture.backup.join(BACKUP_IDENTITY_BASENAME);
                let source = fs::read_to_string(&identity).unwrap();
                fs::write(identity, source.replacen('{', "{\"seed\": 42,", 1)).unwrap();
                "backup_mismatch"
            }
            "special-backup" => {
                std::os::unix::fs::symlink(&fixture.world, fixture.backup.join("unsafe-link"))
                    .unwrap();
                "backup_mismatch"
            }
            _ => unreachable!(),
        };
        let before = fs::read(&fixture.manifest).unwrap();
        let current = tree_hash(&fixture.world, &[LOCK_BASENAME]);
        let (code, output) = script_restore(&fixture.manifest);
        assert_ne!(code, 0);
        assert!(
            output.contains(&format!("FAIL {expected}")),
            "{kind}: {output}"
        );
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        assert_eq!(tree_hash(&fixture.world, &[LOCK_BASENAME]), current);
        assert_eq!(inode(&fixture.world), fixture.directory);
        assert_eq!(inode(&fixture.world.join(LOCK_BASENAME)), fixture.lock);
        assert!(!fixture.sibling("retired").exists());
    }
}

fn prepare_copied_stage(fixture: &RestoreFixture, staged: &Path, checkpointed: bool) {
    if checkpointed {
        let mut helper = HelperChild::paused(fixture, "staged");
        helper.kill_collect();
        fs::remove_file(staged.join(LOCK_BASENAME)).unwrap();
    } else {
        copy_dir(&fixture.backup, staged);
        fs::remove_file(staged.join(BACKUP_IDENTITY_BASENAME)).unwrap();
    }
    File::create(staged.join(LOCK_BASENAME)).unwrap();
}

#[test]
fn copied_stage_locks_are_guarded_before_deletion_or_rebinding() {
    for checkpointed in [false, true] {
        let fixture = RestoreFixture::new("stage-owner", false);
        let staged = fixture.sibling("restore");
        prepare_copied_stage(&fixture, &staged, checkpointed);
        let stage_lock = inode(&staged.join(LOCK_BASENAME));
        assert_ne!(stage_lock, fixture.lock);
        let stage_before = tree_hash(&staged, &[LOCK_BASENAME]);
        let before = fs::read(&fixture.manifest).unwrap();
        let guard =
            WorldLease::acquire(&staged).expect("actual writer owns stale copied stage lock");
        let (code, output) = script_restore(&fixture.manifest);
        assert_ne!(code, 0);
        assert!(output.contains("FAIL writer_live"), "{output}");
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        assert_eq!(inode(&staged.join(LOCK_BASENAME)), stage_lock);
        assert_eq!(tree_hash(&staged, &[LOCK_BASENAME]), stage_before);
        assert_eq!(inode(&fixture.world), fixture.directory);
        assert!(!fixture.sibling("retired").exists());
        release_guard(guard);
        let (code, output) = script_restore(&fixture.manifest);
        assert_eq!(code, 0, "quiescent stage lineage can be replaced: {output}");
        fixture.assert_installed();
    }
}

#[test]
fn streamed_copy_preserves_regular_file_and_directory_metadata() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::SystemTime;

    let fixture = RestoreFixture::new("metadata-copy", true);
    let directory = fixture.backup.join("offline-copy");
    fs::create_dir(&directory).unwrap();
    let file = directory.join("large.dat");
    fs::write(&file, vec![0x5a; 2 * 1024 * 1024 + 37]).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o750)).unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_234_567_890);
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(time)
        .unwrap();
    File::open(&directory).unwrap().set_modified(time).unwrap();
    let hash = tree_hash(&fixture.backup, &[LOCK_BASENAME, BACKUP_IDENTITY_BASENAME]);
    set_manifest_field(
        &fixture.manifest,
        "backup_tree_sha256",
        serde_json::json!(hash),
    );
    let (code, output) = script_restore(&fixture.manifest);
    assert_eq!(code, 0, "streamed native installation: {output}");
    for relative in ["", "offline-copy", "offline-copy/large.dat"] {
        let source = fs::metadata(fixture.backup.join(relative)).unwrap();
        let installed = fs::metadata(fixture.world.join(relative)).unwrap();
        assert_eq!(installed.permissions().mode(), source.permissions().mode());
        assert_eq!(
            installed.modified().unwrap(),
            source.modified().unwrap(),
            "preserve copy mtime at {relative}"
        );
    }
    fixture.assert_installed();
}

#[test]
fn secondary_copied_stage_descriptor_remains_held_until_installed_boundary_returns() {
    for checkpointed in [false, true] {
        let fixture = RestoreFixture::new("secondary-span", false);
        let stage = fixture.sibling("restore");
        prepare_copied_stage(&fixture, &stage, checkpointed);
        let alias = fixture.scope.path("copied-lock-alias");
        fs::create_dir(&alias).unwrap();
        fs::hard_link(stage.join(LOCK_BASENAME), alias.join(LOCK_BASENAME)).unwrap();
        let copied_inode = inode(&alias.join(LOCK_BASENAME));
        let mut helper = HelperChild::paused(&fixture, "installed");
        assert_ne!(copied_inode, fixture.lock);
        assert!(
            lease_refuses(&alias),
            "deleted copied inode remains guarded through publication"
        );
        helper.resume();
        release_guard(
            WorldLease::acquire(&alias).expect("secondary guard releases only at attempt end"),
        );
        fixture.assert_installed();
    }
}

#[test]
fn uncertain_retirement_barrier_is_retried_before_installed_publication() {
    let mut fixture = RestoreFixture::new("uncertain-retire", false);
    let nested = fixture.world.parent().unwrap().join("nested");
    fs::create_dir(&nested).unwrap();
    let world = nested.join("world");
    fs::rename(&fixture.world, &world).unwrap();
    fixture.world = world;
    set_manifest_field(
        &fixture.manifest,
        "world_path",
        serde_json::json!(fixture.world),
    );
    set_manifest_field(
        &fixture.backup.join(BACKUP_IDENTITY_BASENAME),
        "source",
        serde_json::json!(fixture.world),
    );
    let (code, output) = constructor(
        &fixture,
        r#"
real_rename = module._NativeRename.rename
def failed_after_retire(self, old, new, *, exchange):
    real_rename(self, old, new, exchange=exchange)
    if not exchange:
        raise OSError('typed injected uncertainty after actual retirement')
module._NativeRename.rename = failed_after_retire
"#,
    );
    assert_ne!(code, 0);
    assert!(output.contains("FAIL restore_failed"), "{output}");
    assert_eq!(read_manifest(&fixture.manifest)["restore_stage"], "swapped");
    assert_eq!(inode(&fixture.sibling("retired")), fixture.directory);
    assert!(!fixture.sibling("restore").exists());
    let before = fs::read(&fixture.manifest).unwrap();
    let (code, output) = constructor(
        &fixture,
        r#"
real_sync = module._sync
def refused_parent(path):
    if path == pathlib.Path(sys.argv[3]).parent:
        raise OSError('typed injected pending directory barrier failure')
    real_sync(path)
module._sync = refused_parent
"#,
    );
    assert_ne!(
        code, 0,
        "uncertain parent barrier must be retried before successful publication: {output}"
    );
    assert!(output.contains("FAIL restore_failed"), "{output}");
    assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
    assert_eq!(inode(&fixture.sibling("retired")), fixture.directory);
    assert_eq!(script_restore(&fixture.manifest).0, 0);
    fixture.assert_installed();
}

#[test]
fn backup_overlapping_restore_siblings_refuses_without_deleting_verified_source() {
    for (kind, descendant) in [
        ("restore", false),
        ("restore", true),
        ("retired", false),
        ("retired", true),
    ] {
        let mut fixture = RestoreFixture::new("overlap", false);
        let sibling = fixture.sibling(kind);
        let target = if descendant {
            fs::create_dir(&sibling).unwrap();
            sibling.join("retained-backup")
        } else {
            sibling.clone()
        };
        fs::rename(&fixture.backup, &target)
            .expect("move verified Rust backup into overlap fixture");
        fixture.backup = target;
        set_manifest_field(
            &fixture.manifest,
            "backup_path",
            serde_json::json!(fixture.backup),
        );
        let backup_tree = tree_hash(&fixture.backup, &[]);
        let identity = fs::read(fixture.backup.join(BACKUP_IDENTITY_BASENAME)).unwrap();
        let backup_directory = inode(&fixture.backup);
        let current = tree_hash(&fixture.world, &[]);
        let before = fs::read(&fixture.manifest).unwrap();
        let roots = [
            &fixture.world,
            &fixture.backup,
            &fixture.sibling("restore"),
            &fixture.sibling("retired"),
        ];
        let physical: Vec<_> = roots
            .iter()
            .map(|root| root.exists().then(|| (inode(root), tree_hash(root, &[]))))
            .collect();
        let (code, output) = script_restore(&fixture.manifest);
        assert!(
            fixture.backup.is_dir(),
            "verified backup survives overlap refusal: {output}"
        );
        assert_eq!(inode(&fixture.backup), backup_directory);
        assert_eq!(tree_hash(&fixture.backup, &[]), backup_tree);
        assert_eq!(
            fs::read(fixture.backup.join(BACKUP_IDENTITY_BASENAME)).unwrap(),
            identity
        );
        assert_eq!(inode(&fixture.world), fixture.directory);
        assert_eq!(inode(&fixture.world.join(LOCK_BASENAME)), fixture.lock);
        assert_eq!(tree_hash(&fixture.world, &[]), current);
        assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
        for (root, state) in roots.iter().zip(physical) {
            assert_eq!(
                root.exists().then(|| (inode(root), tree_hash(root, &[]))),
                state
            );
        }
        assert_ne!(code, 0);
        assert!(
            output.contains("FAIL invalid_manifest"),
            "{kind}/{descendant}: {output}"
        );
    }
}

#[test]
fn restore_sibling_symlink_aliases_and_loops_are_typed_immutable_refusals() {
    for kind in ["restore", "retired"] {
        for looped in [false, true] {
            let fixture = RestoreFixture::new("sibling-alias", false);
            let sibling = fixture.sibling(kind);
            let target = if looped { &sibling } else { &fixture.backup };
            std::os::unix::fs::symlink(target, &sibling).unwrap();
            let before = fs::read(&fixture.manifest).unwrap();
            let backup = tree_hash(&fixture.backup, &[]);
            let current = tree_hash(&fixture.world, &[]);
            let alias = inode(&sibling);
            let (code, output) = script_restore(&fixture.manifest);
            assert_ne!(code, 0);
            assert_eq!(inode(&sibling), alias);
            assert_eq!(fs::read_link(&sibling).unwrap(), *target);
            assert_eq!(fs::read(&fixture.manifest).unwrap(), before);
            assert_eq!(tree_hash(&fixture.backup, &[]), backup);
            assert_eq!(tree_hash(&fixture.world, &[]), current);
            assert_eq!(inode(&fixture.world), fixture.directory);
            assert_eq!(inode(&fixture.world.join(LOCK_BASENAME)), fixture.lock);
            assert!(
                output.contains("FAIL invalid_manifest"),
                "{kind}/{looped}: {output}"
            );
        }
    }
}
