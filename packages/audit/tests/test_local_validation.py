"""Local validation and commit checks."""

from pathlib import Path
import shutil
import subprocess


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
        "godot/rollback-check.sh",
        "godot/fetch.sh",
        "godot/openable-smoke.sh",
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
    assert mac[:6] == [
        "make\tci-preflight",
        "make\tci-rust-quality",
        "make\tci-integration-server",
        "ci/doctor.sh\tgodot-static",
        "make\tgodot-project-check",
        "godot/rollback-check.sh\t",
    ]
    assert mac[6:] == [
        "make\tgodot-asset-check",
        "ci/doctor.sh\tgodot-runtime",
        "godot/fetch.sh\t",
        "make\tgodot-build",
        "make\tgodot-smoke",
        "godot/openable-smoke.sh\t--without-native",
    ]
    assert run("macos-arm64", 2) == mac[:2]
    linux = run("linux-amd64")
    assert linux == mac[:7]
    assert "make\tgodot-smoke" not in linux

    (tmp_path / "README.md").write_text("docs")
    git("add", "README.md")
    git("commit", "-m", "test: update documentation")
    docs = run("macos-arm64")
    assert "make\tgodot-project-check" in docs and "make\tgodot-smoke" not in docs

    (tmp_path / "scripts/ci/local-check.sh").write_text(
        (tmp_path / "scripts/ci/local-check.sh").read_text() + "\n"
    )
    git("add", "scripts/ci/local-check.sh")
    git("commit", "-m", "test: touch script")
    (tmp_path / "README.md").write_text("dirty docs")
    dirty_docs = run("macos-arm64")
    assert (
        "make\tgodot-project-check" in dirty_docs
        and "make\tgodot-smoke" not in dirty_docs
    )
    (tmp_path / "README.md").write_text("docs")
    os.environ["MORNLEA_VALIDATION_BASE"] = "HEAD^"
    try:
        override = run("macos-arm64")
    finally:
        os.environ.pop("MORNLEA_VALIDATION_BASE", None)
    assert "make\tgodot-smoke" in override


def test_changed_checks_select_only_affected_files(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import sys

    monkeypatch.delenv("MORNLEA_VALIDATION_BASE", raising=False)
    runner = repo_root / "scripts/ci/check-changed.py"

    def git(*args):
        subprocess.run(["git", *args], cwd=tmp_path, check=True, capture_output=True)

    def preview():
        return subprocess.check_output(
            [sys.executable, runner, "--dry-run"], cwd=tmp_path, text=True
        )

    git("init", "-q")
    paths = [
        "README.md",
        "packages/audit/tests/test_documentation.py",
        "packages/audit/tests/test_comments.py",
        "packages/agent/tests/test_planner.py",
        "packages/agent/tests/test_dialogue.py",
        "packages/engine/crates/server/Cargo.toml",
        "packages/engine/crates/server/tests/server_contract.rs",
    ]
    for name in paths:
        path = tmp_path / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
    source = (
        tmp_path
        / "packages/agent/harness/src/harness/agents/companion/planner_factory.py"
    )
    source.parent.mkdir(parents=True)
    source.touch()
    planner_test = tmp_path / "packages/agent/tests/test_planner.py"
    planner_test.write_text(
        "from harness.agents.companion.planner_factory import PlannerHarness"
    )
    git("add", ".")
    git(
        "-c",
        "user.name=Local Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "test: add planner",
    )
    assert "pytest" not in preview()
    monkeypatch.setenv(
        "MORNLEA_VALIDATION_BASE",
        subprocess.check_output(
            ["git", "hash-object", "-t", "tree", "/dev/null"], cwd=tmp_path, text=True
        ).strip(),
    )
    initial = preview()
    assert "test_comments.py" in initial and "test_planner.py" in initial
    monkeypatch.delenv("MORNLEA_VALIDATION_BASE")
    source.write_text("class PlannerHarness: pass")
    source_plan = preview()
    assert "test_planner.py" in source_plan and "test_dialogue.py" not in source_plan
    git("restore", str(source))

    (tmp_path / "README.md").write_text("documentation")
    docs = preview()
    assert "test_documentation.py" in docs
    assert all(
        tool not in docs
        for tool in (
            "test_comments.py",
            "cargo",
            "make rust",
            "pnpm",
            "go test",
            "local-check",
        )
    )
    git("restore", "README.md")

    planner = "packages/agent/tests/test_planner.py"
    (tmp_path / planner).write_text("def test_plan(): pass")
    plan = preview()
    assert "pytest" in plan and "test_planner.py" in plan
    assert "test_dialogue" not in plan and "packages/audit" not in plan
    git("restore", planner)

    (tmp_path / "packages/audit/tests/test_new case.py").touch()
    test = preview()
    assert "test_new case.py" in test and "test_comments.py" not in test
    contract = "packages/engine/crates/server/tests/server_contract"
    (tmp_path / contract).mkdir()
    git("mv", "README.md", f"{contract}/topic.rs")
    mixed = preview()
    assert "test_documentation.py" in mixed and "test_new case.py" in mixed
    assert "-p server --test server_contract" in mixed and "--workspace" not in mixed
    assert "make rust" not in mixed
    assert "--lib" not in mixed and "pnpm" not in mixed


def test_short_crate_names_in_changed_checks(repo_root: Path, monkeypatch):
    import runpy

    monkeypatch.chdir(repo_root)
    commands = runpy.run_path(str(repo_root / "scripts/ci/check-changed.py"))[
        "commands"
    ]
    for source, package in [
        ("include/mornlea_engine.h", "engine"),
        ("crates/godot/src/lib.rs", "godot@0.1.0"),
    ]:
        plan = list(commands({f"packages/engine/{source}"}))
        assert ("packages/engine", ["cargo", "test", "--locked", "-p", package]) in plan


def test_server_targets_run_without_legacy_make_rust(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import runpy

    monkeypatch.chdir(tmp_path)
    checks = runpy.run_path(str(repo_root / "scripts/ci/check-changed.py"))[
        "rust_checks"
    ]
    for targets in [
        {""},
        {"", "server_contract", "server_replay"},
        {"persistence_failure"},
    ]:
        commands = list(checks("server", targets))
        assert (".", ["make", "rust"]) not in commands
    assert list(checks("server", {"persistence_failure"})) == [
        (
            "packages/engine",
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "server",
                "--test",
                "persistence_failure",
            ],
        )
    ]


def test_fluid_changes_select_the_server_replay(repo_root: Path, monkeypatch):
    import runpy

    monkeypatch.chdir(repo_root)
    commands = runpy.run_path("scripts/ci/check-changed.py")["commands"]
    for source in (
        "crates/server/src/rules/fluids.rs",
        "crates/server/src/core/step.rs",
        "crates/server/src/core/step/dispatch.rs",
        "crates/engine/src/native/fluid_eval.rs",
        "crates/engine/src/native/fluid_rescan.rs",
    ):
        plan = list(commands({f"packages/engine/{source}"}))
        assert any(
            cmd[-4:] == ["-p", "server", "--test", "server_replay"] for _, cmd in plan
        )


def test_dependency_metadata_selects_runtime_tests(repo_root: Path, monkeypatch):
    import runpy

    monkeypatch.chdir(repo_root)
    commands = runpy.run_path("scripts/ci/check-changed.py")["commands"]
    for name in (
        "packages/engine/Cargo.toml",
        "packages/engine/Cargo.lock",
        "packages/engine/crates/protocol/Cargo.toml",
    ):
        plan = list(commands({name}))
        assert plan.count((".", ["make", "ci-rust-quality"])) == 1


def test_hook_leaves_pytest_to_explicit_changed_checks(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import os
    from tests.test_ci_workflows import _write_executable

    def git(*args, check=True):
        return subprocess.run(
            ["git", *args], cwd=tmp_path, text=True, capture_output=True, check=check
        )

    git("init", "-q")
    git("config", "user.name", "Local Test")
    git("config", "user.email", "test@example.invalid")
    git("config", "commit.gpgsign", "false")
    for name in (
        "Makefile",
        "scripts/ci/pre-commit",
        "scripts/ci/check-source.py",
        "scripts/ci/check-changed.py",
    ):
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(repo_root / name, tmp_path / name)
    folder = tmp_path / "packages/audit/tests"
    folder.mkdir(parents=True)
    candidate = folder / "test_comments.py"
    candidate.touch()
    git("add", ".")
    git("commit", "-qm", "test: add hook fixture")
    git("config", "core.hooksPath", "scripts/ci")
    tools = tmp_path / "tools"
    log = tmp_path / "selected"
    _write_executable(
        tools / "uv",
        '#!/bin/sh\ncase " $* " in *" ruff format "*) exit 0 ;; esac\nprintf "%s\\n" "$@" > "$SELECTION"\nexit "$RESULT"\n',
    )
    monkeypatch.setenv("PATH", f"{tools}:{os.environ['PATH']}")
    monkeypatch.setenv("SELECTION", str(log))
    monkeypatch.setenv("RESULT", "42")
    candidate.write_text("staged")
    git("add", "packages/audit")
    candidate.write_text("unstaged")
    git("commit", "-m", "test: validate staged source without launching tests")
    assert not log.exists()
    result = subprocess.run(["make", "check-changed"], cwd=tmp_path)
    assert result.returncode != 0
    args = log.read_text().splitlines()
    assert "pytest" in args and [a for a in args if a.endswith(".py")] == [
        "packages/audit/tests/test_comments.py"
    ]
    monkeypatch.setenv("RESULT", "0")
    subprocess.run(["make", "check-changed"], cwd=tmp_path, check=True)
    assert git("show", "HEAD:packages/audit/tests/test_comments.py").stdout == "staged"
    assert candidate.read_text() == "unstaged"
