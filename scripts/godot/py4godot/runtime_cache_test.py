"""Exercise the offline installer with tiny archives and a stand-in Linux linker."""

import hashlib
import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
TARGET = "x86_64-unknown-linux-gnu"


def digest(data):
    return hashlib.sha256(data).hexdigest()


class RuntimeCacheTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cache = self.root / "cache"
        self.native = self.cache / "source/rev/native-main" / TARGET / "version"
        scripts = self.root / "repo/scripts/godot"
        fork = scripts / "py4godot"
        (fork / "patches").mkdir(parents=True)
        self.installer = scripts / "build-python-runtime.sh"
        shutil.copyfile(SCRIPTS / self.installer.name, self.installer)
        (fork / "patches/linux-series").touch()
        (fork / "build-inputs.env").write_text("PY4GODOT_BUILD_TARGET=darwin-arm64\n")
        release = self.cache / "test" / TARGET / "py4godot.zip"
        self.create_cache_directory(release.parent)
        with zipfile.ZipFile(release, "w") as archive:
            for name in (
                "LICENSE",
                "Python.svg",
                "python.gdextension",
                "signal_script.py",
            ):
                archive.writestr(f"addon/{name}", "")
            prefix = "addon/cpython-3.14.4-linux64/python"
            for name in ("python", "python3", "python3.14"):
                archive.writestr(
                    f"{prefix}/bin/{name}", '#!/bin/sh\nshift 2\nexec "$@"\n'
                )
            for name in ("pythonscript.so", "main.so"):
                archive.writestr(f"{prefix}/bin/{name}", "")
            package = f"{prefix}/lib/python3.14/site-packages/py4godot"
            archive.writestr(f"{package}/utils/utils.so", "")
            for name in ["Node", *(f"Class{i}" for i in range(40))]:
                archive.writestr(
                    f"{package}/classes/{name}.py",
                    "      singleton = Node()\n      singleton._ptr = ptr\n",
                )
        source = self.root / "src"
        (source / "py4godot/utils").mkdir(parents=True)
        (source / "py4godot/utils/smart_cast.py").touch()
        (source / "generation_files").mkdir()
        self.executable(source / "generation_files/repair_variant_returns.py", "exit 0")
        tar = self.cache / "source/rev/py4godot.tar.gz"
        self.create_cache_directory(tar.parent)
        with tarfile.open(tar, "w:gz") as archive:
            archive.add(source, arcname="src")
        (scripts / "python-version.env").write_text(
            f"""PY4GODOT_VERSION=test
PY4GODOT_CPYTHON_VERSION=3.14.4
PY4GODOT_ARCHIVE_ROOT=addon
PY4GODOT_RELEASE_URL=unused
PY4GODOT_RELEASE_SHA256={digest(release.read_bytes())}
PY4GODOT_SOURCE_REVISION=rev
PY4GODOT_SOURCE_ARCHIVE_ROOT=src
PY4GODOT_SOURCE_ARCHIVE_URL=unused
PY4GODOT_SOURCE_ARCHIVE_SHA256={digest(tar.read_bytes())}
"""
        )
        (fork / "linux-build-inputs.env").write_text(
            f"""PY4GODOT_BUILD_TARGET={TARGET}
PY4GODOT_HARDENED_VERSION=version
PY4GODOT_PATCH_SERIES=linux-series
PY4GODOT_PATCH_SERIES_SHA256={digest(b"")}
PY4GODOT_GCC_VERSION=14.2.0
PY4GODOT_HARDENED_MAIN_SHA256={digest(b"main")}
PY4GODOT_HARDENED_UTILS_SHA256={digest(b"utils")}
"""
        )
        self.executable(
            self.root / "uname", 'case "$1" in -s) echo Linux;; -m) echo x86_64;; esac'
        )
        # Stop at the loader link so native cache publication is the last operation under test.
        self.executable(
            self.root / "g++",
            'if [ "$1" = -dumpfullversion ]; then echo 14.2.0; else exit 29; fi',
        )
        self.executable(
            fork / "build-main.py",
            r"""while [ "$1" != --output ]; do shift; done
out=$2
mkdir -p "$out.build"
echo compiled > "$out.build/link.log"
touch "$out.build/unit-0000.o"
echo called >> "$CALLS"
printf %s "$MAIN" > "$out"
printf %s "$UTILS" > "$(dirname "$out")/utils.so"
""",
        )
        self.calls = self.root / "calls"

    def create_cache_directory(self, path):
        current = self.root
        for name in path.relative_to(self.root).parts:
            current /= name
            current.mkdir(mode=0o700, exist_ok=True)

    def executable(self, path, body):
        path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
        path.chmod(0o700)

    def install(self, main="main", utils="utils"):
        return subprocess.run(
            [
                "bash",
                str(self.installer),
                "--verify",
                "--offline",
                "--cache-dir",
                str(self.cache),
            ],
            env=dict(
                os.environ,
                PATH=f"{self.root}:{os.environ['PATH']}",
                CALLS=str(self.calls),
                MAIN=main,
                UTILS=utils,
            ),
            capture_output=True,
            check=False,
            text=True,
        )

    def test_bad_build_does_not_poison_retry_and_cache_hits_are_verified(self):
        for library in ("main", "utils"):
            result = self.install(**{library: "bad"})
            self.assertIn(f"hardened native {library} checksum mismatch", result.stderr)
            self.assertFalse((self.native / "main.so").exists())
            self.assertFalse((self.native / "utils.so").exists())
        logs = list(self.native.glob("build.*/main.so.build/link.log"))
        self.assertEqual(len(logs), 2)
        for log in logs:
            self.assertEqual(log.read_text(), "compiled\n")
            self.assertFalse((log.parent / "unit-0000.o").exists())
            self.assertEqual(log.parent.parent.stat().st_mode & 0o077, 0)
        retry = self.install()
        self.assertEqual(retry.returncode, 29, retry.stderr)
        self.assertEqual((self.native / "main.so").read_bytes(), b"main")
        self.assertEqual((self.native / "utils.so").read_bytes(), b"utils")
        self.assertEqual(self.install().returncode, 29)
        (self.native / "utils.so").write_bytes(b"bad")
        self.assertIn("hardened native utils checksum mismatch", self.install().stderr)
        self.assertEqual(self.calls.read_text().splitlines(), ["called"] * 3)

    def test_missing_utils_triggers_rebuild_without_losing_valid_main(self):
        self.create_cache_directory(self.native)
        main = self.native / "main.so"
        main.write_bytes(b"main")
        self.assertIn(
            "hardened native main checksum mismatch", self.install(main="bad").stderr
        )
        self.assertEqual(main.read_bytes(), b"main")
        self.assertFalse((self.native / "utils.so").exists())
        retry = self.install()
        self.assertEqual(retry.returncode, 29, retry.stderr)
        self.assertEqual((self.native / "utils.so").read_bytes(), b"utils")

    def test_shared_cache_is_rejected_before_build(self):
        self.cache.chmod(0o777)
        self.assertIn("unsafe cache directory", self.install().stderr)
        self.assertFalse(self.calls.exists())

    def test_linked_native_directory_is_rejected(self):
        linked = self.root / "linked"
        linked.mkdir()
        self.create_cache_directory(self.native.parent)
        self.native.symlink_to(linked, target_is_directory=True)
        self.assertIn("unsafe cache directory", self.install().stderr)
        self.assertFalse(self.calls.exists())
        self.assertEqual(list(linked.iterdir()), [])

    def test_linked_library_is_rejected_before_publication(self):
        linked = self.root / "linked"
        linked.mkdir()
        self.create_cache_directory(self.native)
        (self.native / "utils.so").symlink_to(linked, target_is_directory=True)
        self.assertIn("unsafe cache file", self.install().stderr)
        self.assertFalse(self.calls.exists())
        self.assertEqual(list(linked.iterdir()), [])

    def test_existing_build_logs_are_never_opened(self):
        old = self.native / "main.so.build"
        self.create_cache_directory(old)
        log = old / "link.log"
        log.write_text("old")
        result = self.install()
        self.assertEqual(result.returncode, 29, result.stderr)
        self.assertEqual(log.read_text(), "old")
