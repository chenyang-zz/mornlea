#![deny(unsafe_code)]

//! Opt-in Rust server binary: activation qualification and gameplay serve.
//!
//! Activation mode (default, with `--activation-manifest`) proves exclusive
//! world ownership and answers the local control plane without running ticks.
//! `--serve` enters the gameplay host: the binary only parses flags; assembly
//! and 20 TPS pacing live in `server::runtime::serve`. Orderly
//! shutdown releases the world lock exactly once.

use server::core::contracts::{LoadedValue, SaveKey, ServerError};
use server::runtime::serve::{ServeOptions, arm_stop_on_unix_signal, run as run_serve};
use server::store::atomic_file::AtomicFiles;
use server::store::lease::WorldLease;
use std::fs;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Usage failures exit here; operational failures print one `FAIL <code>`
/// line and exit `1` so the opt-in script can match the failure vocabulary.
const USAGE_EXIT: i32 = 2;

/// Second argument of every control `shutdown` request; larger values are
/// refused before any state changes.
const MAX_SHUTDOWN_DEADLINE_MS: u64 = 30_000;

/// Control requests share one deadline across every read and reply so a
/// slow client cannot monopolize the serial control owner.
const CONTROL_TIMEOUT: Duration = Duration::from_millis(200);
const MAX_CONTROL_REQUEST_BYTES: usize = 4096;

/// Both local socket adapters retain the same bounded connection policy.
trait ControlSocket: Read + Write {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
}

#[cfg(unix)]
impl ControlSocket for std::os::unix::net::UnixStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_write_timeout(self, timeout)
    }
}

#[cfg(not(unix))]
impl ControlSocket for std::net::TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_write_timeout(self, timeout)
    }
}

struct Args {
    world: PathBuf,
    listen: SocketAddr,
    manifest: PathBuf,
    control_socket: PathBuf,
    dry_run: bool,
}

fn usage_error(message: &str) -> ! {
    eprintln!(
        "usage: mornlea-server (--serve --world <path> --listen <127.0.0.1:port> [--max-ticks <n>] [--config <path>] [--trusted-observer]) | (--world <path> --listen <127.0.0.1:port> --activation-manifest <path> --control-socket <path> [--dry-run])"
    );
    eprintln!("error: {message}");
    std::process::exit(USAGE_EXIT);
}

fn fail(code: &str, detail: &str) -> ! {
    eprintln!("FAIL {code} {detail}");
    std::process::exit(1);
}

/// Takes the value following a flag; a missing value is a usage error.
fn take_value(argv: &[String], index: &mut usize, flag: &str) -> String {
    *index += 1;
    argv.get(*index)
        .cloned()
        .unwrap_or_else(|| usage_error(&format!("missing value for {flag}")))
}

/// Parses the frozen flag set; any other flag or a missing value is a usage
/// error rather than an activation failure code.
fn parse_args(argv: &[String]) -> Args {
    let mut world: Option<PathBuf> = None;
    let mut listen: Option<SocketAddr> = None;
    let mut manifest: Option<PathBuf> = None;
    let mut control_socket: Option<PathBuf> = None;
    let mut dry_run = false;
    let mut index = 1;
    while index < argv.len() {
        match argv[index].as_str() {
            "--world" => {
                world = Some(PathBuf::from(take_value(argv, &mut index, "--world")));
            }
            "--listen" => {
                let value = take_value(argv, &mut index, "--listen");
                match value.parse::<SocketAddr>() {
                    Ok(addr) if addr.ip().is_loopback() => listen = Some(addr),
                    _ => usage_error("--listen must name a loopback socket address"),
                }
            }
            "--activation-manifest" => {
                manifest = Some(PathBuf::from(take_value(
                    argv,
                    &mut index,
                    "--activation-manifest",
                )));
            }
            "--control-socket" => {
                control_socket = Some(PathBuf::from(take_value(
                    argv,
                    &mut index,
                    "--control-socket",
                )));
            }
            "--dry-run" => dry_run = true,
            other => usage_error(&format!("unknown flag {other}")),
        }
        index += 1;
    }
    Args {
        world: world.unwrap_or_else(|| usage_error("missing --world")),
        listen: listen.unwrap_or_else(|| usage_error("missing --listen")),
        manifest: manifest.unwrap_or_else(|| usage_error("missing --activation-manifest")),
        control_socket: control_socket.unwrap_or_else(|| usage_error("missing --control-socket")),
        dry_run,
    }
}

/// Loads the manifest record and checks the schema version plus the fields
/// this binary binds before touching the world.
fn load_manifest(path: &Path) -> serde_json::Value {
    let text = fs::read_to_string(path).unwrap_or_else(|_| fail("invalid_manifest", "unreadable"));
    let manifest: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| fail("invalid_manifest", "malformed json"));
    if manifest
        .get("schema_version")
        .and_then(|value| value.as_u64())
        != Some(1)
    {
        fail("invalid_manifest", "unsupported schema_version");
    }
    for field in ["start_nonce", "world_path", "phase"] {
        if manifest
            .get(field)
            .and_then(|value| value.as_str())
            .is_none()
        {
            fail("invalid_manifest", &format!("missing {field}"));
        }
    }
    manifest
}

/// Compares the canonical CLI world against the manifest binding; a mismatch
/// proves the manifest names a different world, never a hash drift.
fn check_world_binding(args: &Args, manifest: &serde_json::Value) -> PathBuf {
    let cli_world = args.world.canonicalize().unwrap_or_else(|_| {
        fail("invalid_manifest", "world path does not resolve");
    });
    let manifest_world = Path::new(manifest_field(manifest, "world_path"));
    let manifest_canonical = manifest_world.canonicalize().unwrap_or_else(|_| {
        fail("invalid_manifest", "manifest world path does not resolve");
    });
    if cli_world != manifest_canonical {
        fail(
            "identity_mismatch",
            "world path differs from the manifest binding",
        );
    }
    if manifest_field(manifest, "start_nonce").is_empty() {
        fail("invalid_manifest", "empty start_nonce");
    }
    cli_world
}

/// Records the stable file identity behind the acquired lock so a later
/// resume can prove the lock file was never replaced mid-flight.
fn lease_identity(world: &Path) -> String {
    let metadata = fs::metadata(world.join("world.lock"))
        .unwrap_or_else(|_| fail("writer_live", "lock file vanished after acquire"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("world.lock:{}:{}", metadata.dev(), metadata.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        format!("world.lock:{}", world.join("world.lock").to_string_lossy())
    }
}

/// Atomically replaces the manifest record; the binary owns these fields
/// only while it holds the world lock, the script owns them otherwise.
fn store_manifest(path: &Path, manifest: &serde_json::Value) {
    let staged = path.with_extension(format!("tmp.{}", std::process::id()));
    let text = serde_json::to_string_pretty(manifest)
        .unwrap_or_else(|_| fail("invalid_manifest", "manifest does not render"));
    fs::write(&staged, text).unwrap_or_else(|_| fail("invalid_manifest", "manifest not writable"));
    fs::rename(&staged, path).unwrap_or_else(|_| fail("invalid_manifest", "manifest not replaced"));
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    if argv.iter().any(|a| a == "--serve") {
        serve_main(&argv);
        return;
    }
    let args = parse_args(&argv);
    let mut manifest = load_manifest(&args.manifest);
    let world = check_world_binding(&args, &manifest);
    let nonce = manifest_field(&manifest, "start_nonce").to_owned();
    match manifest_field(&manifest, "phase") {
        "Prepared" | "RustRunning" | "StopRequested" | "Quiescent" => {}
        "DataVerified" | "PreviousRunning" => fail(
            "writer_live",
            "manifest already belongs to the previous runtime",
        ),
        _ => fail("invalid_manifest", "unknown phase"),
    }

    if !world.join("world.meta").is_file() {
        fail("invalid_manifest", "world carries no stored metadata");
    }
    // The game port is a reservation held for the process lifetime, never a
    // served endpoint; gameplay transport stays a recorded limitation.
    let _game_port: std::net::TcpListener = match std::net::TcpListener::bind(args.listen) {
        Ok(listener) => listener,
        Err(_) => fail("activation_failed", "loopback game port is not bindable"),
    };
    let _lease = match WorldLease::acquire(&world) {
        Ok(lease) => lease,
        Err(error) => {
            // Contention refuses as a live writer; a lock alias refuses as
            // an invalid world; any other I/O failure aborts activation.
            let code = match error {
                ServerError::Io {
                    kind: std::io::ErrorKind::WouldBlock,
                    ..
                } => "writer_live",
                ServerError::InvalidInput { .. } => "invalid_manifest",
                _ => "activation_failed",
            };
            fail(code, "world lock is not acquirable");
        }
    };
    let identity = lease_identity(&world);
    let mut files = match AtomicFiles::open(&world) {
        Ok(files) => files,
        Err(_) => fail("incompatible_save", "stored world does not open"),
    };
    match files.load(SaveKey::Metadata) {
        Ok(LoadedValue::Metadata(_)) => {}
        Ok(_) => fail(
            "incompatible_save",
            "metadata key decodes to another family",
        ),
        Err(_) => fail("incompatible_save", "stored metadata does not decode"),
    }

    if args.dry_run {
        println!(
            "DRYRUN OK manifest={} world={} nonce={} lock=free store=loaded",
            args.manifest.display(),
            world.display(),
            nonce,
        );
        return;
    }

    manifest["phase"] = serde_json::Value::from("RustRunning");
    manifest["pid"] = serde_json::Value::from(std::process::id() as u64);
    manifest["lease_identity"] = serde_json::Value::from(identity);
    manifest["last_error"] = serde_json::Value::Null;
    store_manifest(&args.manifest, &manifest);
    println!(
        "mornlea-server ready world={} control={}",
        world.display(),
        args.control_socket.display()
    );
    let _ = std::io::stdout().flush();

    serve_control(&args, &nonce, &mut files);
}

/// Gameplay serve entry: parse flags only; assembly lives in `runtime::serve`.
fn serve_main(argv: &[String]) {
    let mut world: Option<PathBuf> = None;
    let mut listen: Option<SocketAddr> = None;
    let mut max_ticks: Option<u64> = None;
    let mut config: Option<PathBuf> = None;
    let mut attach_trusted_observer_on_accept = false;
    let mut index = 1;
    while index < argv.len() {
        match argv[index].as_str() {
            "--serve" => {}
            "--world" => {
                world = Some(PathBuf::from(take_value(argv, &mut index, "--world")));
            }
            "--listen" => {
                let value = take_value(argv, &mut index, "--listen");
                match value.parse::<SocketAddr>() {
                    Ok(addr) if addr.ip().is_loopback() => listen = Some(addr),
                    _ => usage_error("--listen must name a loopback socket address"),
                }
            }
            "--max-ticks" => {
                let value = take_value(argv, &mut index, "--max-ticks");
                max_ticks =
                    Some(value.parse::<u64>().unwrap_or_else(|_| {
                        usage_error("--max-ticks must be a non-negative integer")
                    }));
            }
            "--config" => {
                config = Some(PathBuf::from(take_value(argv, &mut index, "--config")));
            }
            "--trusted-observer" => {
                attach_trusted_observer_on_accept = true;
            }
            other => usage_error(&format!("unknown flag {other}")),
        }
        index += 1;
    }
    let world = world.unwrap_or_else(|| usage_error("missing --world"));
    let listen = listen.unwrap_or_else(|| usage_error("missing --listen"));
    // `--max-ticks` is optional: omit for production (run until SIGINT/SIGTERM).
    let _ = fs::create_dir_all(&world);
    let stop = Arc::new(AtomicBool::new(false));
    arm_stop_on_unix_signal(Arc::clone(&stop));
    match run_serve(
        ServeOptions {
            world,
            listen,
            max_ticks,
            config,
            attach_trusted_observer_on_accept,
        },
        Arc::clone(&stop),
    ) {
        Ok(ticks) => {
            println!("mornlea-server serve stopped ticks={ticks}");
        }
        Err(error) => {
            eprintln!("FAIL serve {error}");
            std::process::exit(1);
        }
    }
}

#[path = "mornlea-server/control.rs"]
mod control;
#[cfg(not(unix))]
use self::control::serve_control_tcp;
use self::control::{manifest_field, serve_control};
#[cfg(test)]
#[path = "mornlea-server/control_reply_tests.rs"]
mod control_reply_tests;
