#!/usr/bin/env python3
"""Offline backup restore: one native lease spans copy and durable installation."""

from __future__ import annotations

import ctypes
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import tempfile
from typing import Callable

LOCK = "world.lock"
IDENTITY = ".mornlea-world-backup.json"
CHUNK = 1024 * 1024


class Refusal(Exception):
    def __init__(self, code: str, reason: str):
        super().__init__(reason)
        self.code = code


def _refuse(code: str, reason: str):
    raise Refusal(code, reason)


def _json(path: Path, limit: int, code: str) -> dict:
    def pairs(items):
        result = {}
        for key, value in items:
            if key in result:
                _refuse(code, "duplicate JSON field: " + key)
            result[key] = value
        return result

    try:
        _regular(path, code)
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        with os.fdopen(fd, "rb") as handle:
            raw = handle.read(limit + 1)
    except OSError as error:
        _refuse(code, "JSON record is unavailable: " + str(error))
    if len(raw) > limit:
        _refuse(code, "JSON record exceeds its byte bound")
    try:
        result = json.loads(raw, object_pairs_hook=pairs)
    except (ValueError, UnicodeError) as error:
        _refuse(code, "JSON record does not decode: " + str(error))
    if type(result) is not dict:
        _refuse(code, "JSON record is not an object")
    return result


def _regular(path: Path, code: str = "restore_failed"):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink <= 0:
        _refuse(code, "nonregular or unlinked file: " + str(path))
    return info


def _directory(path: Path, code: str = "restore_failed"):
    info = path.lstat()
    if not stat.S_ISDIR(info.st_mode):
        _refuse(code, "non-directory root: " + str(path))
    return info


def _canonical(path: Path) -> bool:
    try:
        # Non-strict resolution can return the original path for a self-loop.
        return path.is_absolute() and not path.is_symlink() and path.resolve() == path
    except (OSError, RuntimeError):
        return False


def _id(info) -> str:
    return f"{info.st_dev}:{info.st_ino}"


def _walk_error(error):
    raise error


def _entries(root: Path) -> list[Path]:
    _directory(root)
    files = []
    for directory, dirs, names in os.walk(root, onerror=_walk_error):
        for name in dirs:
            _directory(Path(directory) / name)
        for name in names:
            path = Path(directory) / name
            _regular(path)
            files.append(path)
    return sorted(files, key=lambda path: path.relative_to(root).as_posix())


def _tree(root: Path, *, backup: bool = False) -> str:
    digest = hashlib.sha256()
    for path in _entries(root):
        if path.parent == root and (
            path.name == LOCK or (backup and path.name == IDENTITY)
        ):
            continue
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        with os.fdopen(fd, "rb") as handle:
            info = os.fstat(handle.fileno())
            if not stat.S_ISREG(info.st_mode):
                _refuse("restore_failed", "tree file changed type")
            digest.update(path.relative_to(root).as_posix().encode("utf-8"))
            digest.update(b"\0")
            digest.update(info.st_size.to_bytes(8, "little"))
            read = 0
            while piece := handle.read(CHUNK):
                digest.update(piece)
                read += len(piece)
            if read != info.st_size:
                _refuse("restore_failed", "tree file changed size")
    return digest.hexdigest()


def _sync(path: Path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def _publish(path: Path, manifest: dict):
    fd, temporary = tempfile.mkstemp(prefix=path.name + ".restore.", dir=path.parent)
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2, sort_keys=True)
        handle.write("\n")
        handle.flush()
        os.fsync(handle.fileno())
    os.replace(temporary, path)
    _sync(path.parent)


class _NativeRename:
    """Exact libc operations; an unavailable exchange has no delete-gap fallback."""

    def __init__(self):
        libc = ctypes.CDLL(None, use_errno=True)
        if sys.platform.startswith("linux"):
            self.function = getattr(libc, "renameat2", None)
            self.exchange, self.no_replace = 2, 1
            if self.function is not None:
                self.function.argtypes = [
                    ctypes.c_int,
                    ctypes.c_char_p,
                    ctypes.c_int,
                    ctypes.c_char_p,
                    ctypes.c_uint,
                ]
                self.function.restype = ctypes.c_int
            self.linux = True
        elif sys.platform == "darwin":
            self.function = getattr(libc, "renamex_np", None)
            self.exchange, self.no_replace = 2, 4
            if self.function is not None:
                self.function.argtypes = [
                    ctypes.c_char_p,
                    ctypes.c_char_p,
                    ctypes.c_uint,
                ]
                self.function.restype = ctypes.c_int
            self.linux = False
        else:
            self.function = None
        if self.function is None:
            _refuse("restore_failed", "native atomic directory exchange is unavailable")

    def rename(self, old: Path, new: Path, *, exchange: bool):
        flag = self.exchange if exchange else self.no_replace
        if self.linux:
            result = self.function(-100, os.fsencode(old), -100, os.fsencode(new), flag)
        else:
            result = self.function(os.fsencode(old), os.fsencode(new), flag)
        if result != 0:
            cause = ctypes.get_errno()
            raise OSError(cause, os.strerror(cause), str(old), str(new))


def _copy(backup: Path, staged: Path, *, identity: dict | None = None):
    _entries(backup)
    staged.mkdir()
    for directory, dirs, files in os.walk(backup, onerror=_walk_error):
        destination = staged / Path(directory).relative_to(backup)
        for name in dirs:
            (destination / name).mkdir()
        for name in files:
            if Path(directory) == backup and name in (LOCK, IDENTITY):
                continue
            source, target = Path(directory) / name, destination / name
            fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
            with os.fdopen(fd, "rb") as reader, target.open("xb") as writer:
                shutil.copyfileobj(reader, writer, CHUNK)
                writer.flush()
                shutil.copystat(source, target, follow_symlinks=False)
                os.fsync(writer.fileno())
    if identity is not None:
        _publish(staged / IDENTITY, identity)
    for directory, _, _ in os.walk(staged, topdown=False, onerror=_walk_error):
        target = Path(directory)
        shutil.copystat(
            backup / target.relative_to(staged), target, follow_symlinks=False
        )
        _sync(target)


def _world_seed(world: Path) -> int:
    path = world / "world.meta"
    _regular(path, "backup_mismatch")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    with os.fdopen(fd, "rb") as handle:
        raw = handle.read(78)
    if len(raw) != 77 or raw[:4] != b"MCGM" or int.from_bytes(raw[4:8], "little") != 65:
        _refuse("backup_mismatch", "world metadata header or length is invalid")
    checksum = 0xFFFFFFFF
    for byte in raw[:-4]:
        checksum ^= byte
        for _ in range(8):
            checksum = (checksum >> 1) ^ (0x82F63B78 if checksum & 1 else 0)
    if (checksum ^ 0xFFFFFFFF) != int.from_bytes(raw[-4:], "little"):
        _refuse("backup_mismatch", "world metadata checksum differs")
    return int.from_bytes(raw[8:16], "little", signed=True)


def _backup_hash(backup: Path, source: Path) -> str:
    try:
        _directory(backup, "backup_mismatch")
        identity = _json(backup / IDENTITY, 4096, "backup_mismatch")
        name, seed = identity.get("source"), identity.get("seed")
        if (
            identity.keys() != {"source", "seed"}
            or type(name) is not str
            or not Path(name).is_absolute()
            or Path(name).resolve() != source
            or type(seed) is not int
            or seed != _world_seed(backup)
        ):
            _refuse(
                "backup_mismatch",
                "backup identity differs from its source or stored seed",
            )
        return _tree(backup, backup=True)
    except (OSError, ValueError, RuntimeError, Refusal) as error:
        _refuse("backup_mismatch", str(error))


def _backup_copy(source: Path, destination: Path, expected_hash: str):
    try:
        fd = os.open(
            source / LOCK,
            os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK,
            0o600,
        )
        with os.fdopen(fd, "rb") as lock:
            info = os.fstat(lock.fileno())
            if not stat.S_ISREG(info.st_mode):
                _refuse("backup_mismatch", "world lease is not a regular file")
            try:
                fcntl.flock(lock.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                _refuse("writer_live", "native world lease is already owned")
            if _id(_regular(source / LOCK)) != _id(info):
                _refuse("identity_mismatch", "world lease changed before backup")
            identity = {"source": str(source), "seed": _world_seed(source)}
            destination.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
                stage = Path(temporary) / "backup"
                _copy(source, stage, identity=identity)
                if _backup_hash(stage, source) != expected_hash:
                    _refuse(
                        "backup_mismatch",
                        "staged backup differs from the source digest",
                    )
                _NativeRename().rename(stage, destination, exchange=False)
                _sync(destination.parent)
    except (OSError, ValueError) as error:
        _refuse("backup_mismatch", str(error))


def _manifest(path: Path) -> dict:
    manifest = _json(path, CHUNK, "invalid_manifest")
    for field in (
        "start_nonce",
        "world_path",
        "backup_path",
        "control_socket",
        "executable_sha256",
        "world_tree_sha256",
        "backup_tree_sha256",
        "phase",
    ):
        value = manifest.get(field)
        if type(value) is not str or not value or "\0" in value:
            _refuse("invalid_manifest", "missing or invalid " + field)
    if re.fullmatch(r"[0-9a-f]{32}", manifest["start_nonce"]) is None:
        _refuse("invalid_manifest", "invalid restore nonce")
    if "restore_stage" not in manifest:
        _refuse("invalid_manifest", "restore stage is absent")
    if manifest["restore_stage"] not in (None, "staged", "swapped", "backup_installed"):
        _refuse("invalid_manifest", "unrecognized restore stage")
    return manifest


def _restore(
    manifest_path: Path,
    world: Path,
    backup: Path,
    nonce: str,
    *,
    boundary: Callable[[str], None] | None = None,
) -> Path:
    """Keep all flock descriptors until every actual filesystem boundary returns.

    The private callback observes real durable operations for owned crash tests;
    the CLI never supplies it and has no fault-control environment surface.
    """
    descriptors = []
    try:
        paths = (manifest_path, world, backup)
        for path in paths:
            if not _canonical(path):
                _refuse(
                    "invalid_manifest",
                    "managed paths must be canonical without symlink aliases",
                )
        run = manifest_path.parent
        _directory(run, "invalid_manifest")
        temporary_roots = (
            Path(tempfile.gettempdir()).resolve(),
            Path("/tmp").resolve(),
            Path("/var/tmp").resolve(),
        )
        if not any(
            run != root and run.is_relative_to(root) for root in temporary_roots
        ):
            _refuse("invalid_manifest", "run directory escapes temporary roots")
        manifest = _manifest(manifest_path)
        if (
            manifest["world_path"] != str(world)
            or manifest["backup_path"] != str(backup)
            or manifest["start_nonce"] != nonce
        ):
            _refuse("identity_mismatch", "restore arguments differ from the manifest")
        staged = Path(f"{world}.restore.{nonce}")
        retired = Path(f"{world}.retired.{nonce}")
        roots = (world, backup, staged, retired)
        for index, root in enumerate(roots):
            if (
                not _canonical(root)
                or root == run
                or not root.is_relative_to(run)
                or manifest_path.is_relative_to(root)
            ):
                _refuse(
                    "invalid_manifest",
                    "restore root aliases, contains the manifest or escapes the run directory",
                )
            for other in roots[index + 1 :]:
                if root.is_relative_to(other) or other.is_relative_to(root):
                    _refuse("invalid_manifest", "managed restore roots overlap")
        stage = manifest["restore_stage"]
        backup_hash = manifest["backup_tree_sha256"]
        if re.fullmatch(r"[0-9a-f]{64}", backup_hash) is None:
            _refuse("invalid_manifest", "invalid backup digest")
        if _backup_hash(backup, world) != backup_hash:
            _refuse("backup_mismatch", "backup tree differs from the manifest")
        for path in (world, staged, retired):
            if not _canonical(path):
                _refuse("invalid_manifest", "restore sibling is a symlink alias")
            if path.exists():
                _directory(path, "invalid_manifest")
        if not world.exists():
            _refuse("invalid_manifest", "current world is absent")

        protected = set()

        def hold(path: Path, expected: str | None = None):
            try:
                before = _regular(path, "identity_mismatch")
                fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
            except OSError as error:
                _refuse(
                    "identity_mismatch", "world lease is unavailable: " + str(error)
                )
            descriptors.append(fd)
            info = os.fstat(fd)
            if (
                not stat.S_ISREG(info.st_mode)
                or info.st_nlink <= 0
                or _id(before) != _id(info)
            ):
                _refuse(
                    "identity_mismatch",
                    "opened lease differs from its regular pathname",
                )
            if expected is not None and expected != "world.lock:" + _id(info):
                _refuse(
                    "identity_mismatch",
                    "original world lease differs from the manifest",
                )
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError as error:
                if error.errno in (errno.EAGAIN, errno.EACCES):
                    _refuse("writer_live", "native world lease is already owned")
                raise
            if _id(_regular(path, "identity_mismatch")) != _id(info):
                _refuse("identity_mismatch", "lease pathname changed after flock")
            protected.add(_id(info))
            return info

        held = hold(world / LOCK, manifest.get("lease_identity", ""))
        if manifest.get("lease_identity") != "world.lock:" + _id(held):
            _refuse(
                "identity_mismatch", "original world lease differs from the manifest"
            )

        def observe(name):
            if boundary is not None:
                boundary(name)

        def lease(root):
            if _id(_regular(root / LOCK, "identity_mismatch")) != _id(held):
                _refuse(
                    "identity_mismatch", "managed world has a separate lock lineage"
                )

        def protect_stage():
            if staged.exists():
                _entries(staged)
                lock = staged / LOCK
                if (
                    lock.exists()
                    and _id(_regular(lock, "identity_mismatch")) not in protected
                ):
                    hold(lock)

        def bind_stage():
            protect_stage()
            lock = staged / LOCK
            if lock.exists():
                if _id(_regular(lock, "identity_mismatch")) == _id(held):
                    return
                lock.unlink()
            os.link(world / LOCK, lock, follow_symlinks=False)
            shutil.copystat(backup, staged, follow_symlinks=False)
            _sync(staged)
            _sync(world.parent)

        def role(root, directory_id, digest):
            if _id(_directory(root)) != directory_id:
                _refuse("restore_failed", "original directory identity changed")
            lease(root)
            if _tree(root) != digest:
                _refuse("restore_failed", "recorded directory role hash changed")

        def installed():
            _directory(world)
            lease(world)
            if _tree(world) != backup_hash:
                _refuse("restore_failed", "installed world differs from the backup")

        observe("locked")
        native = _NativeRename()
        original_id = manifest.get("restore_directory_identity")
        original_hash = manifest.get("restore_original_tree_sha256")
        if stage is not None and (
            not isinstance(original_id, str)
            or re.fullmatch(r"[0-9]+:[0-9]+", original_id) is None
            or not isinstance(original_hash, str)
            or re.fullmatch(r"[0-9a-f]{64}", original_hash) is None
        ):
            _refuse("invalid_manifest", "invalid original restore role checkpoint")
        if stage == "backup_installed":
            installed()
            if retired.exists():
                lease(retired)
                if _id(_directory(retired)) == _id(_directory(world)):
                    _refuse(
                        "identity_mismatch",
                        "retired and current directory identities coincide",
                    )
                role(retired, original_id, original_hash)
            _sync(world.parent)
            _sync(manifest_path.parent)
            observe("installed")
            return retired
        if stage is None:
            if retired.exists():
                _refuse("restore_failed", "fresh restore has an existing retired world")
            protect_stage()
            if staged.exists():
                shutil.rmtree(staged)
                _sync(world.parent)
            _copy(backup, staged)
            original_id = _id(_directory(world))
            original_hash = _tree(world)
            if _tree(staged) != backup_hash:
                _refuse("restore_failed", "staged copy differs from backup")
            bind_stage()
            manifest.update(
                restore_stage="staged",
                restore_directory_identity=original_id,
                restore_original_tree_sha256=original_hash,
            )
            _publish(manifest_path, manifest)
            observe("staged")
            stage = "staged"
        if stage == "staged":
            if retired.exists():
                _refuse("restore_failed", "retired sibling collides before exchange")
            current_id = _id(_directory(world))
            staged_id = _id(_directory(staged))
            if current_id == original_id:
                role(world, original_id, original_hash)
                if _tree(staged) != backup_hash:
                    _refuse("restore_failed", "staged backup differs before exchange")
                bind_stage()
                lease(staged)
                native.rename(world, staged, exchange=True)
                _sync(world.parent)
                observe("swapped")
            elif staged_id != original_id:
                _refuse(
                    "restore_failed",
                    "neither directory owns the recorded original role",
                )
            role(staged, original_id, original_hash)
            installed()
            _sync(world.parent)
            manifest["restore_stage"] = "swapped"
            _publish(manifest_path, manifest)
            stage = "swapped"
        if stage == "swapped":
            installed()
            if staged.exists():
                role(staged, original_id, original_hash)
                if retired.exists():
                    _refuse(
                        "restore_failed", "retired sibling collides before retirement"
                    )
                native.rename(staged, retired, exchange=False)
                _sync(world.parent)
                observe("retired")
            role(retired, original_id, original_hash)
            installed()
            _sync(world.parent)
            manifest.update(
                phase="Quiescent",
                restore_stage="backup_installed",
                world_tree_sha256=backup_hash,
            )
            _publish(manifest_path, manifest)
            observe("installed")
            return retired
        _refuse("invalid_manifest", "restore checkpoint cannot continue")
    except Refusal:
        raise
    except (OSError, ValueError, TypeError) as error:
        _refuse("restore_failed", str(error))
    finally:
        for fd in reversed(descriptors):
            os.close(fd)


if __name__ == "__main__":
    try:
        args = sys.argv[1:]
        if len(args) == 2 and args[0] == "check-manifest":
            _manifest(Path(args[1]))
        elif len(args) == 2 and args[0] == "tree-hash":
            print(_tree(Path(args[1])))
        elif len(args) == 3 and args[0] == "backup-hash":
            print(_backup_hash(Path(args[1]), Path(args[2])))
        elif len(args) == 4 and args[0] == "backup-copy":
            _backup_copy(Path(args[1]), Path(args[2]), args[3])
        elif len(args) == 4:
            _restore(Path(args[0]), Path(args[1]), Path(args[2]), args[3])
        else:
            _refuse(
                "invalid_manifest", "restore requires manifest, world, backup and nonce"
            )
    except Refusal as error:
        print(f"FAIL {error.code} {error}", file=sys.stderr)
        sys.exit(1)
    except (OSError, ValueError) as error:
        print(f"FAIL restore_failed {error}", file=sys.stderr)
        sys.exit(1)
