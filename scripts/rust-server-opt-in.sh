#!/usr/bin/env bash
set -uo pipefail

SCRIPT_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
RESTORE_HELPER="$(dirname "$SCRIPT_PATH")/rust-server-restore.py"

MANIFEST_BASENAME="activation-manifest.json"
CONTROL_BASENAME="control.sock"
SHUTDOWN_DEADLINE_MS=15000
READY_TIMEOUT_SECS=30

fail() {
    local code="$1"
    shift
    echo "FAIL ${code} $*" >&2
    exit 1
}

usage() {
    cat >&2 <<'USAGE'
usage: rust-server-opt-in.sh activate --world <disposable-copy> --backup <named-copy> --run-dir <explicit> --rust-bin <path> [--dry-run]
       rust-server-opt-in.sh restore --manifest <path>
       rust-server-opt-in.sh --self-test
       rust-server-opt-in.sh --help
USAGE
    exit 2
}

need_python() {
    command -v python3 >/dev/null 2>&1 || fail "activation_failed" "python3 is required"
    python3 - <<'EOF' || fail "activation_failed" "unix python3 stdlib (fcntl) is required"
import sys
if __name__ == "__main__":
    if getattr(__import__("os"), "name", "") != "posix":
        sys.exit(1)
    __import__("fcntl")
EOF
}

# Every helper routed through `py` imports only the standard library, so
# `-S` (skip `site` initialization) and `-E` (ignore PYTHON* environment
# overrides) reduce interpreter startup cost without changing semantics.
py() {
    python3 -S -E - "$@"
}

# An unreaped Linux zombie has exited and released its writer resources;
# PID existence alone cannot prove that it is still running.
process_terminated() {
    py "$1" <<'EOF'
import os, sys

raw = sys.argv[1]
if not raw.isascii() or not raw.isdecimal():
    sys.exit(1)
try:
    pid = int(raw)
except ValueError:
    sys.exit(1)
if pid <= 0:
    sys.exit(1)

def absent():
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    except (OSError, OverflowError, ValueError):
        pass
    return False

if absent():
    sys.exit(0)
if not sys.platform.startswith("linux"):
    sys.exit(1)
try:
    with open("/proc/%d/stat" % pid, encoding="utf-8") as handle:
        stat = handle.read()
except FileNotFoundError:
    sys.exit(0 if absent() else 1)
except (OSError, UnicodeError):
    sys.exit(1)

prefix, close, suffix = stat.rpartition(")")
identity, opening, _ = prefix.partition("(")
identity = identity.strip()
fields = suffix.split()
if not close or not opening or not identity.isascii() or not identity.isdecimal():
    sys.exit(1)
try:
    matches = int(identity) == pid
except ValueError:
    sys.exit(1)
if not matches or not fields or len(fields[0]) != 1 or fields[0] not in "RSDZTtXxKWPI":
    sys.exit(1)
sys.exit(0 if fields[0] == "Z" else 1)
EOF
}

# Canonicalizes one path; refuses when resolution fails.
canon() {
    py "$1" <<'EOF'
import os, sys
print(os.path.realpath(sys.argv[1]))
EOF
}

sha256_file() {
    py "$1" <<'EOF'
import hashlib, sys
digest = hashlib.sha256()
with open(sys.argv[1], "rb") as handle:
    for block in iter(lambda: handle.read(1024 * 1024), b""):
        digest.update(block)
print(digest.hexdigest())
EOF
}

fresh_nonce() {
    py <<'EOF'
import os
print(os.urandom(16).hex())
EOF
}

manifest_get() {
    py "$1" "$2" <<'EOF'
import json, sys
with open(sys.argv[1]) as handle:
    manifest = json.load(handle)
value = manifest.get(sys.argv[2])
if value is None:
    print("", end="")
elif isinstance(value, bool):
    print("true" if value else "false", end="")
elif isinstance(value, (dict, list)):
    print(json.dumps(value, sort_keys=True), end="")
else:
    print(value, end="")
EOF
}

# Reads several named fields from one manifest record in a single
# interpreter start and prints one decoded value per field, NUL-separated,
# in the argument order. Decoding matches `manifest_get` exactly,
# including the empty value for an absent field, so batching removes
# startup cost only. JSON `\u0000` decodes to a literal NUL inside a
# string field, so a field carrying one would be treated as a separator
# and misalign every later consumer. Fields are checked and emitted one by
# one in argument order, so refusing a later field can leave earlier
# fields already printed; the consumers therefore treat any short batch as
# the typed `invalid_manifest` refusal and never consume a partial stream.
manifest_get_batch() {
    py "$@" <<'EOF'
import json, sys
with open(sys.argv[1]) as handle:
    manifest = json.load(handle)
for name in sys.argv[2:]:
    value = manifest.get(name)
    if value is None:
        text = ""
    elif isinstance(value, bool):
        text = "true" if value else "false"
    elif isinstance(value, (dict, list)):
        text = json.dumps(value, sort_keys=True)
    else:
        text = str(value)
    if "\0" in text:
        print("FAIL invalid_manifest manifest field %s contains an embedded NUL" % name, file=sys.stderr)
        sys.exit(1)
    sys.stdout.write(text + "\0")
EOF
}

# Atomically replaces the manifest record with rendered JSON text.
manifest_put() {
    local manifest="$1"
    local text="$2"
    py "$manifest" "$text" <<'EOF'
import os, sys
path, text = sys.argv[1], sys.argv[2]
staged = "%s.tmp.%d" % (path, os.getpid())
with open(staged, "w") as handle:
    handle.write(text)
    handle.flush()
    os.fsync(handle.fileno())
os.replace(staged, path)
parent = os.open(os.path.dirname(os.path.abspath(path)), os.O_RDONLY)
try:
    os.fsync(parent)
finally:
    os.close(parent)
EOF
}

# Probes the OS world lock without taking ownership: prints FREE when no
# writer holds it and LOCKED otherwise. A missing lock file means no owner.
lock_probe() {
    py "$1" <<'EOF'
import fcntl, os, stat, sys
path = os.path.join(sys.argv[1], "world.lock")
try:
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK)
except FileNotFoundError:
    print("FREE")
else:
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            sys.exit(1)
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        print("LOCKED")
    else:
        fcntl.flock(fd, fcntl.LOCK_UN)
        print("FREE")
    finally:
        os.close(fd)
EOF
}

# Sends one JSON request over the local control socket and prints the
# one-line JSON reply. Prints CONTROL_DOWN when no owner answers.
control_rpc() {
    local socket="$1"
    local request="$2"
    py "$socket" "$request" <<'EOF'
import json, socket as sockmod, sys
path, request = sys.argv[1], sys.argv[2]
client = sockmod.socket(sockmod.AF_UNIX, sockmod.SOCK_STREAM)
client.settimeout(15)
try:
    client.connect(path)
except OSError:
    print("CONTROL_DOWN")
else:
    client.sendall(request.encode("utf-8") + b"\n")
    chunks = []
    while not chunks or not chunks[-1].endswith(b"\n"):
        piece = client.recv(4096)
        if not piece:
            break
        chunks.append(piece)
    print(b"".join(chunks).decode("utf-8").strip())
finally:
    client.close()
EOF
}

tree_hash() {
    python3 "$RESTORE_HELPER" tree-hash "$1"
}

backup_copy() {
    python3 "$RESTORE_HELPER" backup-copy "$@"
}

backup_hash() {
    python3 "$RESTORE_HELPER" backup-hash "$1" "$2"
}

backup_verify() {
    local actual
    actual="$(backup_hash "$1" "$2")" || exit 1
    [ "$actual" = "$3" ] || fail "backup_mismatch" "backup tree diverges from the manifest"
}

# Confines every managed path inside the disposable run root, which itself
# must live inside a system temporary tree. Rejects leaf symlink aliases:
# confinement runs on canonical paths, so an alias can never point outside
# the disposable root, and refusing the leaf keeps the manifest binding
# exactly the directory the operator named. One interpreter start performs
# every canonicalization and alias check in the original order, and each
# refusal keeps its exact typed identity and message.
confine_paths() {
    py "$1" "$2" "$3" <<'EOF' || exit 1
import os, sys
world, backup, run_dir = sys.argv[1], sys.argv[2], sys.argv[3]
def refuse(message):
    print("FAIL invalid_manifest " + message, file=sys.stderr)
    sys.exit(1)
def canon(path):
    try:
        return os.path.realpath(path)
    except OSError:
        return ""
run_canon = canon(run_dir)
inside_root = False
for candidate in (os.environ.get("TMPDIR") or "/tmp", "/tmp", "/var/tmp"):
    tmp_canon = canon(candidate)
    if tmp_canon and run_canon.startswith(tmp_canon + "/"):
        inside_root = True
if not inside_root:
    refuse("run directory escapes the disposable root")
world_canon = canon(world)
backup_canon = canon(backup)
if not world_canon.startswith(run_canon + "/"):
    refuse("world path escapes the disposable root")
if not backup_canon.startswith(run_canon + "/"):
    refuse("backup path escapes the disposable root")
if world_canon == backup_canon:
    refuse("world and backup coincide")
if world_canon == run_canon:
    refuse("world coincides with the run directory")
# Realpath keeps the spelling an operator typed, so on a case-insensitive
# filesystem one directory can answer to WORLD and world while every text
# comparison above still sees two names. Overlap therefore also carries a
# native device/inode ancestry check beside the textual prefixes.
def native_ancestor(root, path):
    try:
        root_info = os.stat(root)
    except FileNotFoundError:
        return False
    except OSError as error:
        refuse("managed path cannot be inspected: " + str(error))
    ancestor = path
    while True:
        try:
            info = os.stat(ancestor)
        except FileNotFoundError:
            info = None
        except OSError as error:
            refuse("managed path cannot be inspected: " + str(error))
        if info is not None and (info.st_dev, info.st_ino) == (root_info.st_dev, root_info.st_ino):
            return True
        if os.path.dirname(ancestor) == ancestor:
            return False
        ancestor = os.path.dirname(ancestor)
if (world_canon.startswith(backup_canon + "/")
        or backup_canon.startswith(world_canon + "/")
        or native_ancestor(world_canon, backup_canon)
        or native_ancestor(backup_canon, world_canon)):
    refuse("world and backup trees overlap")
for path in (world, backup, run_dir):
    if os.path.islink(path):
        refuse("symlink alias in " + path)
EOF
}

manifest_require() {
    python3 "$RESTORE_HELPER" check-manifest "$1" || exit 1
}

# The open directory descriptor serializes manifest changes across commands.
lock_run_directory() {
    exec 9<"$1" || fail "invalid_manifest" "run directory is unavailable"
    py <<'EOF' || exit 1
import fcntl, sys
try:
    fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB)
except BlockingIOError:
    sys.exit("FAIL writer_live another activation or restore owns the run directory")
except OSError as error:
    sys.exit("FAIL invalid_manifest cannot lock the run directory: " + str(error))
EOF
}

cmd_activate() {
    local world="" backup="" run_dir="" rust_bin="" dry_run=0
    while [ $# -gt 0 ]; do
        case "$1" in
            --world|--backup|--run-dir|--rust-bin)
                [ $# -ge 2 ] && [ -n "$2" ] && [ "${2#--}" = "$2" ] || usage
                case "$1" in
                    --world) world="$2" ;;
                    --backup) backup="$2" ;;
                    --run-dir) run_dir="$2" ;;
                    --rust-bin) rust_bin="$2" ;;
                esac
                shift 2 ;;
            --dry-run) dry_run=1; shift ;;
            *) usage ;;
        esac
    done
    [ -n "$world" ] && [ -n "$backup" ] && [ -n "$run_dir" ] && [ -n "$rust_bin" ] || usage
    need_python
    [ -f "$rust_bin" ] && [ -x "$rust_bin" ] || fail "invalid_manifest" "rust binary is absent"
    confine_paths "$world" "$backup" "$run_dir"
    [ -d "$world" ] || fail "invalid_manifest" "world directory is absent"
    [ -f "$world/world.meta" ] || fail "invalid_manifest" "world carries no stored metadata"
    local rust_hash
    rust_hash="$(sha256_file "$rust_bin")" || fail "invalid_manifest" "rust binary does not hash"

    rust_bin="$(canon "$rust_bin")"
    local run_canon world_canon backup_canon
    run_canon="$(canon "$run_dir")"
    world_canon="$(canon "$world")"
    backup_canon="$(canon "$backup")"
    if [ "$dry_run" = "0" ]; then
        lock_run_directory "$run_canon"
    fi
    local manifest="$run_canon/$MANIFEST_BASENAME"
    local socket="$run_canon/$CONTROL_BASENAME"
    local nonce=""
    local backup_tree=""
    local previous_manifest=""
    if [ -e "$manifest" ] || [ -L "$manifest" ]; then
        manifest_require "$manifest"
        local recorded_rust
        recorded_rust="$(manifest_get "$manifest" "executable_sha256")"
        [ "$recorded_rust" = "$rust_hash" ] || fail "identity_mismatch" "rust binary diverges from the manifest"
        [ "$(manifest_get "$manifest" "world_path")" = "$world_canon" ] || fail "identity_mismatch" "manifest names another world"
        [ "$(manifest_get "$manifest" "backup_path")" = "$backup_canon" ] || fail "identity_mismatch" "manifest names another backup"
        [ "$(manifest_get "$manifest" "control_socket")" = "$socket" ] || fail "identity_mismatch" "manifest names another control socket"
        nonce="$(manifest_get "$manifest" "start_nonce")"
        [ -n "$nonce" ] || fail "invalid_manifest" "manifest carries no start nonce"
        case "$(manifest_get "$manifest" "phase")" in
            Prepared|RustRunning|StopRequested|Quiescent)
                local reply
                reply="$(control_rpc "$socket" '{"op":"status"}')" || fail "activation_failed" "control probe refused"
                if [ "$reply" != "CONTROL_DOWN" ]; then
                    local live_nonce live_phase
                    live_nonce="$(py "$reply" <<'EOF'
import json, sys
print(json.loads(sys.argv[1]).get("nonce", ""))
EOF
)"
                    live_phase="$(py "$reply" <<'EOF'
import json, sys
print(json.loads(sys.argv[1]).get("phase", ""))
EOF
)"
                    if [ "$live_nonce" = "$nonce" ] && [ "$live_phase" = "RustRunning" ]; then
                        echo "OK already active manifest=$manifest phase=RustRunning"
                        return 0
                    fi
                    fail "writer_live" "control socket answers for another owner"
                fi
                [ "$(lock_probe "$world_canon")" = "FREE" ] || fail "writer_live" "world lock is already owned"
                ;;
            *) fail "invalid_manifest" "manifest names an unknown phase" ;;
        esac
        case "$(manifest_get "$manifest" "restore_stage")" in
            "") ;;
            backup_installed) nonce="$(fresh_nonce)" ;;
            *) fail "restore_failed" "resume the interrupted restore before activating" ;;
        esac
        backup_tree="$(manifest_get "$manifest" "backup_tree_sha256")"
        backup_verify "$backup_canon" "$world_canon" "$backup_tree"
        previous_manifest="$manifest"
    else
        nonce="$(fresh_nonce)"
        if [ -e "$backup_canon" ]; then
            local current
            backup_tree="$(backup_hash "$backup_canon" "$world_canon")" || exit 1
            current="$(tree_hash "$world_canon")" || fail "invalid_manifest" "world does not hash"
            [ "$backup_tree" = "$current" ] || fail "backup_mismatch" "pre-existing backup diverges from the world"
        fi
    fi

    [ "$(lock_probe "$world_canon")" = "FREE" ] || fail "writer_live" "world lock is already owned"

    if [ "$dry_run" = "1" ]; then
        local probe_manifest="$manifest"
        local scratch_manifest=""
        if [ ! -f "$manifest" ]; then
            scratch_manifest="$(py "${TMPDIR:-/tmp}" <<'EOF'
import os, sys
fd, path = __import__("tempfile").mkstemp(prefix="optin-manifest-", dir=sys.argv[1])
os.close(fd)
print(path)
EOF
)"
            py "$scratch_manifest" "$world_canon" "$nonce" "$rust_hash" <<'EOF'
import json, sys
path, world, nonce, rust_hash = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
with open(path, "w") as handle:
    json.dump({"start_nonce": nonce, "world_path": world,
               "phase": "Prepared", "executable_sha256": rust_hash}, handle)
EOF
            probe_manifest="$scratch_manifest"
        fi
        local probe_socket="${TMPDIR:-/tmp}/optin-probe-$$.sock"
        local dry_output dry_code
        dry_output="$("$rust_bin" --world "$world_canon" --listen "127.0.0.1:0" --activation-manifest "$probe_manifest" --control-socket "$probe_socket" --dry-run 2>&1)"
        dry_code=$?
        [ -n "$scratch_manifest" ] && rm -f "$scratch_manifest"
        [ "$dry_code" = "0" ] || fail "activation_failed" "rust dry-run refused: $dry_output"
        echo "DRYRUN rust_bin=$rust_bin rust_sha256=$rust_hash world=$world_canon backup=$backup_canon run_dir=$run_canon nonce=$nonce"
        echo "$dry_output"
        echo "DRYRUN complete: no manifest, backup, or writer was created"
        return 0
    fi

    local world_tree record source_sha
    world_tree="$(tree_hash "$world_canon")" || fail "invalid_manifest" "world does not hash"
    if [ -z "$backup_tree" ]; then
        backup_copy "$world_canon" "$backup_canon" "$world_tree" || exit 1
        backup_tree="$world_tree"
    fi

    source_sha="$(git -C "$(dirname "$SCRIPT_PATH")" rev-parse HEAD 2>/dev/null || true)"
    record="$(py "$world_canon" "$backup_canon" "$socket" "$nonce" "$rust_hash" \
        "$world_tree" "$backup_tree" "$source_sha" "$previous_manifest" <<'EOF'
import json, sys, time
world, backup, socket, nonce, rust_hash, world_tree, backup_tree, source_sha, previous = sys.argv[1:]
prior_lease = None
if previous:
    with open(previous) as handle:
        prior_lease = json.load(handle).get("lease_identity")
print(json.dumps({
    "source_sha": source_sha,
    "executable_sha256": rust_hash,
    "world_path": world,
    "backup_path": backup,
    "world_tree_sha256": world_tree,
    "backup_tree_sha256": backup_tree,
    "control_socket": socket,
    "pid": None,
    "start_nonce": nonce,
    "lease_identity": prior_lease,
    "phase": "Prepared",
    "restore_stage": None,
    "last_error": None,
    "created_unix": int(time.time()),
}, indent=2, sort_keys=True))
EOF
)" || fail "invalid_manifest" "manifest cannot be rendered"
    manifest_put "$manifest" "$record" || fail "invalid_manifest" "manifest cannot be published"

    "$rust_bin" --world "$world_canon" --listen "127.0.0.1:0" --activation-manifest "$manifest" --control-socket "$socket" >>"$run_canon/rust-server.log" 2>&1 9<&- &
    local rust_pid=$!
    local deadline
    deadline=$((SECONDS + READY_TIMEOUT_SECS))
    local ready=0
    while [ $SECONDS -lt $deadline ]; do
        if ! kill -0 "$rust_pid" 2>/dev/null; then
            wait "$rust_pid" 2>/dev/null
            fail "activation_failed" "rust binary exited before readiness (see rust-server.log)"
        fi
        local reply
        reply="$(control_rpc "$socket" '{"op":"status"}')" || true
        if [ -n "$reply" ] && [ "$reply" != "CONTROL_DOWN" ]; then
            local live_nonce live_phase
            live_nonce="$(py "$reply" <<'EOF' || true
import json, sys
try:
    print(json.loads(sys.argv[1]).get("nonce", ""))
except Exception:
    pass
EOF
)"
            live_phase="$(py "$reply" <<'EOF' || true
import json, sys
try:
    print(json.loads(sys.argv[1]).get("phase", ""))
except Exception:
    pass
EOF
)"
            if [ "$live_nonce" = "$nonce" ] && [ "$live_phase" = "RustRunning" ]; then
                ready=1
                break
            fi
        fi
        sleep 1
    done
    if [ "$ready" != "1" ]; then
        kill -9 "$rust_pid" 2>/dev/null || true
        wait "$rust_pid" 2>/dev/null || true
        fail "activation_failed" "rust binary never reported readiness"
    fi
    [ "$(manifest_get "$manifest" "phase")" = "RustRunning" ] || fail "activation_failed" "rust binary never recorded its phase"
    echo "OK active manifest=$manifest phase=RustRunning pid=$rust_pid"
}

stop_rust_owner() {
    local manifest="$1"
    local world="$2"
    local socket="$3"
    local nonce="$4"
    local phase
    phase="$(manifest_get "$manifest" "phase")"
    case "$phase" in
        Prepared|RustRunning|StopRequested|Quiescent)
            ;;
        *) fail "invalid_manifest" "manifest names an unknown phase" ;;
    esac
    local last_code
    last_code="$(py "$(manifest_get "$manifest" "last_error")" <<'EOF'
import json, sys
try:
    print(json.loads(sys.argv[1]).get("code", ""))
except Exception:
    print("")
EOF
)"
    [ "$last_code" != "shutdown_failed" ] || fail "shutdown_failed" "a failed shutdown retains its phase"
    local reply
    reply="$(control_rpc "$socket" '{"op":"status"}')" || fail "shutdown_failed" "control probe refused"
    if [ "$reply" != "CONTROL_DOWN" ]; then
        local live_nonce
        live_nonce="$(py "$reply" <<'EOF'
import json, sys
print(json.loads(sys.argv[1]).get("nonce", ""))
EOF
)"
        [ "$live_nonce" = "$nonce" ] || fail "writer_live" "control socket answers for another owner"
        reply="$(control_rpc "$socket" '{"op":"shutdown","deadline_ms":'"$SHUTDOWN_DEADLINE_MS"'}')" || fail "shutdown_failed" "shutdown request refused"
        local shut_phase shut_error
        shut_phase="$(py "$reply" <<'EOF'
import json, sys
try:
    print(json.loads(sys.argv[1]).get("phase", ""))
except Exception:
    print("")
EOF
)"
        shut_error="$(py "$reply" <<'EOF'
import json, sys
try:
    print(json.loads(sys.argv[1]).get("error", ""))
except Exception:
    print("")
EOF
)"
        [ -z "$shut_error" ] || fail "shutdown_failed" "rust shutdown reported $shut_error"
        [ "$shut_phase" = "Quiescent" ] || fail "shutdown_failed" "rust shutdown never quiesced"
        local pid
        pid="$(manifest_get "$manifest" "pid")"
        if [ -n "$pid" ]; then
            local deadline
            deadline=$((SECONDS + SHUTDOWN_DEADLINE_MS / 1000 + 10))
            while [ $SECONDS -lt $deadline ]; do
                process_terminated "$pid" && break
                sleep 1
            done
            process_terminated "$pid" || fail "shutdown_failed" "rust process termination was not proven"
        fi
        [ "$(manifest_get "$manifest" "phase")" = "Quiescent" ] || fail "shutdown_failed" "quiescent phase was never recorded"
    else
        [ "$(lock_probe "$world")" = "FREE" ] || fail "writer_live" "world lock is already owned"
    fi
    [ "$(lock_probe "$world")" = "FREE" ] || fail "writer_live" "world lock never released"
}

cmd_restore() {
    [ $# -eq 2 ] && [ "$1" = "--manifest" ] && [ -n "$2" ] || usage
    local manifest="$2"
    need_python
    manifest_require "$manifest"
    manifest="$(canon "$manifest")"
    local world backup socket nonce expected_backup
    {
        IFS= read -rd '' world || fail "invalid_manifest" "manifest field batch is incomplete"
        IFS= read -rd '' backup || fail "invalid_manifest" "manifest field batch is incomplete"
        IFS= read -rd '' socket || fail "invalid_manifest" "manifest field batch is incomplete"
        IFS= read -rd '' nonce || fail "invalid_manifest" "manifest field batch is incomplete"
        IFS= read -rd '' expected_backup || fail "invalid_manifest" "manifest field batch is incomplete"
    } < <(manifest_get_batch "$manifest" "world_path" "backup_path" "control_socket" "start_nonce" "backup_tree_sha256")
    local run="$(dirname "$manifest")"
    confine_paths "$world" "$backup" "$run"
    lock_run_directory "$run"
    [ "$socket" = "$run/$CONTROL_BASENAME" ] || fail "identity_mismatch" "manifest names another control socket"
    backup_verify "$backup" "$world" "$expected_backup"
    stop_rust_owner "$manifest" "$world" "$socket" "$nonce"
    python3 "$RESTORE_HELPER" "$manifest" "$world" "$backup" "$nonce" || exit 1
    echo "OK restored manifest=$manifest phase=Quiescent retired=$world.retired.$nonce"
}

cmd_self_test() {
    need_python
    local rust_bin="${MORNLEA_RUST_SERVER_BIN:-}"
    [ -n "$rust_bin" ] && [ -x "$rust_bin" ] || fail "activation_failed" "MORNLEA_RUST_SERVER_BIN must name the rebuilt Rust binary"
    local root run world backup manifest before pid=""
    root="$(mktemp -d "${TMPDIR:-/tmp}/os-XXXXXX")" || fail "activation_failed" "temporary root is unavailable"
    run="$root/run"
    world="$run/world"
    backup="$run/backup"
    manifest="$run/$MANIFEST_BASENAME"
    cleanup_self_test() {
        [ -z "$pid" ] || process_terminated "$pid" || kill -9 "$pid" 2>/dev/null || true
        rm -rf "$root"
    }
    trap cleanup_self_test EXIT
    "$rust_bin" --serve --world "$world" --listen "127.0.0.1:0" --max-ticks 0 || fail "activation_failed" "self-test could not create a Rust world"
    before="$(tree_hash "$world")" || fail "activation_failed" "prepared world does not hash"

    local activation=(activate --world "$world" --backup "$backup" --run-dir "$run" --rust-bin "$rust_bin")
    bash "$SCRIPT_PATH" "${activation[@]}" --dry-run || fail "activation_failed" "self-test dry-run refused"
    [ ! -e "$manifest" ] && [ ! -e "$backup" ] || fail "activation_failed" "dry-run creates activation artifacts"

    bash "$SCRIPT_PATH" "${activation[@]}" || fail "activation_failed" "self-test activate refused"
    pid="$(manifest_get "$manifest" "pid")"
    [ "$(manifest_get "$manifest" "phase")" = "RustRunning" ] || fail "activation_failed" "activation never became ready"
    [ "$(lock_probe "$world")" = "LOCKED" ] || fail "activation_failed" "activation never owned the world lease"
    [ "$(tree_hash "$world")" = "$before" ] || fail "activation_failed" "activation wrote world bytes"

    printf '%s\n' 'later world data' > "$world/restore-probe" || fail "activation_failed" "self-test world is not writable"
    bash "$SCRIPT_PATH" restore --manifest "$manifest" || fail "activation_failed" "self-test restore refused"
    [ "$(manifest_get "$manifest" "phase")" = "Quiescent" ] || fail "activation_failed" "restore never became quiescent"
    [ "$(tree_hash "$world")" = "$before" ] || fail "activation_failed" "restore did not reinstall the backup"
    pid=""
    echo "SELFTEST activation, dry-run, and restore passed"
    cleanup_self_test
    trap - EXIT
}

case "${1:-}" in
    activate) shift; cmd_activate "$@" ;;
    restore) shift; cmd_restore "$@" ;;
    --self-test) shift; [ $# -eq 0 ] || usage; cmd_self_test ;;
    *) usage ;;
esac
