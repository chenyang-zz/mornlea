"""Tests for worktree-local Cargo outputs and tools/rust-cache/rust-cache.sh."""

from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]


def _executable(path: Path, body: str) -> None:
    path.write_text("#!/bin/sh\nset -eu\n" + body, encoding="utf-8")
    path.chmod(0o755)


def _install_stub(tmp_root: Path, body: str) -> Path:
    bin_dir = tmp_root / "mornlea/rust/kache-2.5.1"
    bin_dir.mkdir(parents=True)
    _executable(bin_dir / "kache-engine", "exit 1\n")
    _executable(bin_dir / "kache", 'if [ "$1" = --version ]; then exit 0; fi\n' + body)
    _executable(tmp_root / "curl", "exit 1\n")
    subprocess.run(
        ["make", "install-rust-cache"],
        cwd=REPO_ROOT,
        env=dict(
            os.environ,
            XDG_CACHE_HOME=str(tmp_root),
            PATH=f"{tmp_root}:{os.environ['PATH']}",
        ),
        check=True,
    )
    expected = (REPO_ROOT / "tools/rust-cache/kache.toml").read_bytes()
    assert (bin_dir / "kache.toml").read_bytes() == expected
    return bin_dir


class RustCacheTests(unittest.TestCase):
    def test_install_rejects_unverified_archive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            _executable(
                tmp_path / "curl",
                'while [ "$1" != -o ]; do shift; done\necho invalid > "$2"\n',
            )
            env = dict(
                os.environ,
                XDG_CACHE_HOME=str(tmp_path),
                PATH=f"{tmp_path}:{os.environ['PATH']}",
            )
            res = subprocess.run(
                ["make", "install-rust-cache"],
                cwd=REPO_ROOT,
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("SHA-256 mismatch", res.stderr)
            self.assertEqual(list((tmp_path / "mornlea/rust").iterdir()), [])

    def test_cache_routing_preserves_compiler_invocation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            wrapper = REPO_ROOT / "tools/rust-cache/rust-cache.sh"
            compiler = tmp_path / "rustc"
            _executable(compiler, 'printf "%s\\n" "$@"\nexit 17\n')
            env = dict(os.environ, XDG_CACHE_HOME=str(tmp_path), KACHE_DISABLED="0")
            args = ["--cfg", 'feature="with spaces"']

            def run() -> list[str]:
                res = subprocess.run(
                    [str(wrapper), str(compiler), *args],
                    cwd=tmp_path,
                    env=env,
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(res.returncode, 17)
                return res.stdout.splitlines()

            self.assertEqual(run(), args)
            bin_dir = _install_stub(
                tmp_path,
                'echo "$KACHE_CACHE_DIR"\necho "$KACHE_CONFIG"\nexec "$@"\n',
            )
            self.assertEqual(
                run(),
                [str(bin_dir.parent / "store"), str(bin_dir / "kache.toml"), *args],
            )
            env["KACHE_DISABLED"] = "1"
            self.assertEqual(run(), args)
            env["KACHE_DISABLED"] = "0"
            compiler = compiler.rename(tmp_path / "clippy-driver")
            self.assertEqual(run(), args)

    @unittest.skipUnless(shutil.which("cargo"), "requires cargo")
    def test_cargo_uses_one_store_and_separate_outputs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            env = dict(
                os.environ,
                XDG_CACHE_HOME=str(tmp_path),
                CARGO_HOME=str(tmp_path / "cargo"),
            )
            for key in (
                "RUSTC_WRAPPER",
                "CARGO_BUILD_RUSTC_WRAPPER",
                "CARGO_TARGET_DIR",
                "CARGO_BUILD_TARGET_DIR",
                "CARGO_BUILD_BUILD_DIR",
                "KACHE_DISABLED",
            ):
                env.pop(key, None)
            bin_dir = _install_stub(
                tmp_path,
                'echo "$KACHE_CACHE_DIR" >> "$XDG_CACHE_HOME/calls"\nexec "$@"\n',
            )
            for name in ("primary", "linked", "export"):
                tree = tmp_path / name
                (tree / "src").mkdir(parents=True)
                if name == "primary":
                    (tree / ".git").mkdir()
                elif name == "linked":
                    (tree / ".git").touch()
                for rel in (
                    ".cargo/config.toml",
                    "tools/rust-cache/rust-cache.sh",
                    "tools/rust-cache/kache.toml",
                ):
                    dst = tree / rel
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy(REPO_ROOT / rel, dst)
                (tree / "Cargo.toml").write_text(
                    '[package]\nname="probe"\nversion="0.1.0"\nedition="2021"\n',
                    encoding="utf-8",
                )
                (tree / "src/main.rs").write_text(
                    f'fn main() {{ println!("{name}"); }}\n', encoding="utf-8"
                )
                run_env = dict(env)
                if name == "linked":
                    run_env["CARGO_TARGET_DIR"] = str(tree / "target/alt")
                log = tmp_path / "calls"
                log.write_text("", encoding="utf-8")
                subprocess.run(
                    ["cargo", "build", "--offline", "-p", "probe"],
                    cwd=tree,
                    env=run_env,
                    check=True,
                    capture_output=True,
                )
                calls = set(log.read_text(encoding="utf-8").splitlines())
                if name == "export":
                    self.assertEqual(calls, set())
                else:
                    self.assertEqual(calls, {str(bin_dir.parent / "store")})

            for name, target in (("primary", "target"), ("linked", "target/alt")):
                probe = tmp_path / name / target / "debug/probe"
                self.assertEqual(
                    subprocess.check_output([str(probe)], text=True).strip(), name
                )


if __name__ == "__main__":
    unittest.main()
