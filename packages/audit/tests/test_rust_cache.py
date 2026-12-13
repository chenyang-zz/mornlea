"""Worktree-local Cargo outputs and optional shared compiler caching."""

import os
import shutil
import subprocess
from pathlib import Path

import pytest


def executable(path: Path, body: str) -> None:
    path.write_text("#!/bin/sh\nset -eu\n" + body)
    path.chmod(0o755)


def install_stub(repo_root: Path, tmp_path: Path, body: str) -> Path:
    bin_dir = tmp_path / "mornlea/rust/kache-2.5.1"
    bin_dir.mkdir(parents=True)
    executable(bin_dir / "kache-engine", "exit 1\n")
    executable(bin_dir / "kache", 'if [ "$1" = --version ]; then exit 0; fi\n' + body)
    # Even a version mismatch must fail offline.
    executable(tmp_path / "curl", "exit 1\n")
    subprocess.run(
        ["make", "install-rust-cache"],
        cwd=repo_root,
        env=dict(
            os.environ,
            XDG_CACHE_HOME=str(tmp_path),
            PATH=f"{tmp_path}:{os.environ['PATH']}",
        ),
        check=True,
    )
    assert (bin_dir / "kache.toml").read_bytes() == (
        repo_root / "scripts/engine/kache.toml"
    ).read_bytes()
    return bin_dir


def test_install_rejects_unverified_archive(repo_root: Path, tmp_path: Path):
    executable(
        tmp_path / "curl", 'while [ "$1" != -o ]; do shift; done\necho invalid > "$2"\n'
    )
    env = dict(
        os.environ,
        XDG_CACHE_HOME=str(tmp_path),
        PATH=f"{tmp_path}:{os.environ['PATH']}",
    )
    result = subprocess.run(
        ["make", "install-rust-cache"],
        cwd=repo_root,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode != 0
    assert "SHA-256 mismatch" in result.stderr
    assert not list((tmp_path / "mornlea/rust").iterdir())


def test_cache_routing_preserves_compiler_invocation(repo_root: Path, tmp_path: Path):
    wrapper = repo_root / "scripts/engine/rust-cache.sh"
    compiler = tmp_path / "rustc"
    executable(compiler, 'printf "%s\\n" "$@"\nexit 17\n')
    env = dict(os.environ, XDG_CACHE_HOME=str(tmp_path), KACHE_DISABLED="0")
    args = ["--cfg", 'feature="with spaces"']

    def run():
        result = subprocess.run(
            [wrapper, compiler, *args],
            cwd=tmp_path,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )
        assert result.returncode == 17
        return result.stdout.splitlines()

    assert run() == args
    bin_dir = install_stub(
        repo_root,
        tmp_path,
        'echo "$KACHE_CACHE_DIR"\necho "$KACHE_CONFIG"\nexec "$@"\n',
    )
    assert run() == [
        str(bin_dir.parent / "store"),
        str(bin_dir / "kache.toml"),
        *args,
    ]
    env["KACHE_DISABLED"] = "1"
    assert run() == args
    env["KACHE_DISABLED"] = "0"
    compiler = compiler.rename(tmp_path / "clippy-driver")
    assert run() == args


@pytest.mark.skipif(not shutil.which("cargo"), reason="requires Cargo")
def test_cargo_uses_one_store_and_separate_outputs(repo_root: Path, tmp_path: Path):
    env = dict(
        os.environ, XDG_CACHE_HOME=str(tmp_path), CARGO_HOME=str(tmp_path / "cargo")
    )
    for name in (
        "RUSTC_WRAPPER",
        "CARGO_BUILD_RUSTC_WRAPPER",
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_TARGET_DIR",
        "CARGO_BUILD_BUILD_DIR",
        "KACHE_DISABLED",
    ):
        env.pop(name, None)
    bin_dir = install_stub(
        repo_root,
        tmp_path,
        'echo "$KACHE_CACHE_DIR" >> "$XDG_CACHE_HOME/calls"\nexec "$@"\n',
    )
    for name in ("primary", "linked", "export"):
        tree = tmp_path / name
        engine = tree / "packages/engine"
        (engine / "src").mkdir(parents=True)
        if name == "primary":
            (tree / ".git").mkdir()
        elif name == "linked":
            (tree / ".git").touch()
        for file in (
            ".cargo/config.toml",
            "scripts/engine/rust-cache.sh",
            "scripts/engine/kache.toml",
        ):
            (tree / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(repo_root / file, tree / file)
        (engine / "Cargo.toml").write_text(
            '[package]\nname="probe"\nversion="0.1.0"\nedition="2021"\n'
        )
        (engine / "src/main.rs").write_text(f'fn main() {{ println!("{name}"); }}\n')
        command = ["cargo", "build", "--offline", "-p", "probe"]
        if name == "primary":
            command += ["--manifest-path", "packages/engine/Cargo.toml"]
        else:
            env["CARGO_TARGET_DIR"] = str(engine / "target/cargo")
        log = tmp_path / "calls"
        log.write_text("")
        subprocess.run(
            command, cwd=tree if name == "primary" else engine, env=env, check=True
        )
        calls = set(log.read_text().splitlines())
        if name == "export":
            assert not calls
        else:
            assert calls == {str(bin_dir.parent / "store")}
    for name, target in (("primary", "target"), ("linked", "target/cargo")):
        probe = tmp_path / name / "packages/engine" / target / "debug/probe"
        assert subprocess.check_output([probe], text=True).strip() == name
