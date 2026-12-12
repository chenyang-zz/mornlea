"""Local release packaging and commit checks."""

from pathlib import Path
import shutil
import subprocess


def test_desktop_package_ships_native_libraries_and_default_notices(
    repo_root: Path, tmp_path: Path
):
    shutil.copy(repo_root / "Makefile", tmp_path)
    release = tmp_path / "packages/engine/target/release"
    release.mkdir(parents=True)
    for lib in ("engine", "client"):
        (release / f"libmornlea_{lib}.dylib").write_text(lib)
    pack = Path("packages/client/assets/packs/pastelcraft")
    notices = ("ATTRIBUTION.md", "LICENSE.txt", "PROVENANCE.json")
    (tmp_path / pack).mkdir(parents=True)
    for name in notices:
        shutil.copy(repo_root / pack / name, tmp_path / pack)
    subprocess.run(
        ["make", "-o", "rust", "build", "GO=true", "CI_CANDIDATE_SHA=" + "a" * 40],
        cwd=tmp_path,
        check=True,
    )
    for lib in ("engine", "client"):
        assert (tmp_path / "bin" / f"libmornlea_{lib}.dylib").read_text() == lib
    for name in notices:
        assert (tmp_path / "bin/third-party/pastelcraft" / name).read_bytes() == (
            repo_root / pack / name
        ).read_bytes()


def test_remote_workflows_are_absent(repo_root: Path):
    directory = repo_root / ".github/workflows"
    assert not [p for p in directory.glob("*") if p.suffix in (".yml", ".yaml")]


def test_local_hook_validates_only_the_index(repo_root: Path, tmp_path: Path):
    def git(*args, check=True):
        return subprocess.run(
            ["git", *args], cwd=tmp_path, text=True, capture_output=True, check=check
        )

    git("init", "-q")
    git("config", "user.name", "Local Test")
    git("config", "user.email", "test@example.invalid")
    git("config", "commit.gpgsign", "false")
    shutil.copy(repo_root / "Makefile", tmp_path)
    hook = Path("scripts/ci/pre-commit")
    (tmp_path / hook.parent).mkdir(parents=True)
    shutil.copy(repo_root / hook, tmp_path / hook)
    git("config", "core.hooksPath", "custom-hooks")
    install = ["make", "install-hooks"]
    assert subprocess.run(install, cwd=tmp_path).returncode != 0
    assert git("config", "core.hooksPath").stdout.strip() == "custom-hooks"
    git("config", "--unset", "core.hooksPath")
    for _ in range(2):
        subprocess.run(install, cwd=tmp_path, check=True)

    (tmp_path / "Makefile").write_text("$(error commits must not run make)\n")
    candidate = tmp_path / "candidate"
    candidate.write_text("bad  \n")
    git("add", ".")
    candidate.write_text("good\n")
    (tmp_path / "untracked").write_text("private")
    assert (
        git("commit", "-m", "test: reject invalid staged file", check=False).returncode
        != 0
    )
    assert git("show", ":candidate").stdout == "bad  \n"
    assert candidate.read_text() == "good\n"
    git("add", "candidate")
    candidate.write_text("bad\n")
    git("commit", "-m", "test: accept valid staged file")
    assert git("show", "HEAD:candidate").stdout == "good\n"
    assert candidate.read_text() == "bad\n"
    assert (tmp_path / "untracked").read_text() == "private"


def test_local_checks_route_by_host_and_stop_at_first_failure(
    repo_root: Path, tmp_path: Path
):
    import os
    from tests.test_ci_workflows import (
        _ci_command_recorder,
        _ci_recorder_source,
        _write_executable,
    )

    runner = Path("scripts/ci/local-check.sh")
    (tmp_path / runner.parent).mkdir(parents=True)
    shutil.copy(repo_root / runner, tmp_path / runner)
    bin_dir, log = _ci_command_recorder(tmp_path)
    _write_executable(bin_dir / "uv", _ci_recorder_source("uv"))
    for script in (
        "ci/doctor.sh",
        "ci/run-integration-server.sh",
        "godot/rollback-check.sh",
        "godot/fetch.sh",
        "godot/build-python-runtime.sh",
        "godot/python-runtime-check.sh",
    ):
        _write_executable(tmp_path / "scripts" / script, _ci_recorder_source(script))
    _write_executable(
        tmp_path / "scripts/ci/platform-id.sh", '#!/bin/sh\necho "$HOST_UNDER_TEST"\n'
    )

    def git(*args):
        subprocess.run(["git", *args], cwd=tmp_path, check=True, capture_output=True)

    git("init", "-q")
    git("config", "user.email", "test@example.invalid")
    git("config", "user.name", "Local Test")
    git("config", "commit.gpgsign", "false")
    git("add", "scripts")
    git("commit", "-m", "test: add runner")

    def run(platform, fail_at=0):
        log.write_text("")
        env = dict(
            os.environ,
            PATH=f"{bin_dir}:{os.environ['PATH']}",
            CI_TEST_ROOT=str(tmp_path),
            CI_TEST_LOG=str(log),
            HOST_UNDER_TEST=platform,
            CI_TEST_FAIL_AT=str(fail_at),
        )
        result = subprocess.run(
            [str(runner)], cwd=tmp_path, env=env, capture_output=True, text=True
        )
        assert result.returncode == (42 if fail_at else 0), result.stderr
        return log.read_text().splitlines()

    mac = run("macos-arm64")
    assert mac[:3] == [
        "make\tci-preflight",
        "make\tci-frontend",
        "make\tci-rust-quality",
    ]
    assert (
        mac.index("make\tci-native-macos")
        < mac.index("make\tci-verify-macos-artifact")
        < mac.index("make\ttest-race")
    )
    assert (
        "ci/run-integration-server.sh\t" in mac and "make\tci-integration-client" in mac
    )
    assert "uv\trun\tpytest\tpackages/audit\t-m\tnative" in mac
    assert mac[-1] == "godot/python-runtime-check.sh\t--exported\t--offline"
    assert run("macos-arm64", 2) == mac[:2]
    linux = run("linux-amd64")
    assert linux[3:8] == [
        f"make\tci-{name}"
        for name in (
            "native-linux",
            "linux-quality",
            "race-server",
            "race-rest",
            "integration-server",
        )
    ]
    assert "make\tgodot-smoke" not in linux

    (tmp_path / "README.md").write_text("docs")
    git("add", "README.md")
    git("commit", "-m", "test: update documentation")
    docs = run("macos-arm64")
    assert "make\tgodot-project-check" in docs and "make\tgodot-smoke" not in docs
