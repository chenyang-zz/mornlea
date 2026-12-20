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
    for lib in ("engine", "client_legacy"):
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
    for lib in ("engine", "client_legacy"):
        assert (tmp_path / "bin" / f"libmornlea_{lib}.dylib").read_text() == lib
    for name in notices:
        assert (tmp_path / "bin/third-party/pastelcraft" / name).read_bytes() == (
            repo_root / pack / name
        ).read_bytes()


def test_native_artifact_clis_share_checks_and_remain_standalone(
    repo_root: Path, tmp_path: Path
):
    scripts = tmp_path / "scripts/ci"
    scripts.mkdir(parents=True)
    for name in (
        "package-native-artifact.sh",
        "verify-native-artifact.sh",
        "native-artifact-common.sh",
    ):
        shutil.copy(repo_root / "scripts/ci" / name, scripts / name)

    artifacts = {
        "bin/libmornlea_engine.so": b"engine",
        "bin/mornlea-server": b"server",
        "packages/engine/target/release/libmornlea_engine.so": b"release engine",
    }
    for path, value in artifacts.items():
        destination = tmp_path / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(value)
    (tmp_path / "build").mkdir()

    sha = "a" * 40
    manifest = "build/native.manifest"
    arguments = ["--platform", "linux-amd64", "--sha", sha, "--root", str(tmp_path)]

    def invoke(script: str, *args: str):
        return subprocess.run(
            ["bash", script, *arguments, *args],
            cwd=scripts,
            check=False,
            capture_output=True,
            text=True,
        )

    package = invoke(
        "package-native-artifact.sh", "--manifest", manifest, "--", *reversed(artifacts)
    )
    assert package.returncode == 0, package.stderr
    records = (tmp_path / manifest).read_text(encoding="utf-8").splitlines()
    assert records[:3] == ["version 1", f"sha {sha}", "platform linux-amd64"]
    assert [line.split()[1] for line in records[3:]] == sorted(artifacts)

    verify = invoke("verify-native-artifact.sh", "--manifest", manifest)
    assert verify.returncode == 0, verify.stderr
    assert (
        tmp_path / "packages/engine/target/release/deps/libmornlea_engine.so"
    ).read_bytes() == artifacts["packages/engine/target/release/libmornlea_engine.so"]

    for script, mode in (
        ("package-native-artifact.sh", "packaging"),
        ("verify-native-artifact.sh", "verification"),
    ):
        suffix = ("--", *artifacts) if mode == "packaging" else ()
        refused = invoke(script, "--manifest", "../outside.manifest", *suffix)
        assert refused.returncode != 0
        assert f"native artifact {mode} failed: invalid repository-relative path" in (
            refused.stderr
        )

    outside = tmp_path / "outside"
    outside.mkdir()
    (tmp_path / "bin/escape").symlink_to(outside, target_is_directory=True)
    refused = invoke(
        "package-native-artifact.sh",
        "--manifest",
        manifest,
        "--",
        "bin/escape/engine.so",
    )
    assert refused.returncode != 0
    assert "repository path contains symlink component" in refused.stderr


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
    assert mixed.index("make rust\n") < mixed.index("cargo test")
    assert "--lib" not in mixed and "pnpm" not in mixed

    frontend = tmp_path / "packages/engine/crates/client_legacy/frontend/src/bridge"
    frontend.mkdir(parents=True)
    (frontend / "client.ts").touch()
    web = preview()
    assert "vitest related" in web and "src/bridge/client.ts" in web
    assert "-p client_legacy" not in web


def test_short_crate_names_in_changed_checks(repo_root: Path, monkeypatch):
    import runpy

    monkeypatch.chdir(repo_root)
    commands = runpy.run_path(str(repo_root / "scripts/ci/check-changed.py"))[
        "commands"
    ]
    for source, package in [
        ("include/mornlea_engine.h", "engine"),
        ("include/mornlea_client.h", "client_legacy"),
        ("crates/godot/src/lib.rs", "godot@0.1.0"),
    ]:
        plan = list(commands({f"packages/engine/{source}"}))
        assert ("packages/engine", ["cargo", "test", "--locked", "-p", package]) in plan


def test_server_go_helpers_prepare_native_libraries(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import runpy

    monkeypatch.chdir(tmp_path)
    checks = runpy.run_path(str(repo_root / "scripts/ci/check-changed.py"))[
        "rust_checks"
    ]
    for targets in [{""}, {"", "server_contract", "server_replay"}]:
        commands = list(checks("server", targets))
        assert commands[0] == (".", ["make", "rust"])
        assert commands.count(commands[0]) == 1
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
    replay = list(checks("server", {"server_replay"}))
    assert (".", ["make", "rust"]) not in replay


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
        "go.work",
        "go.work.sum",
        "packages/server/go.mod",
        "packages/server/go.sum",
    ):
        plan = list(commands({name}))
        assert (".", ["scripts/agents/race-changed.sh", "--files", name]) in plan
        assert any(
            "packages/audit/tests/test_workspace.py" in command for _, command in plan
        )
    for name in (
        "packages/engine/Cargo.toml",
        "packages/engine/Cargo.lock",
        "packages/engine/crates/protocol/Cargo.toml",
    ):
        plan = list(commands({name}))
        assert plan.count((".", ["make", "ci-rust-quality"])) == 1


def test_webview_changes_verify_the_bundle(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import runpy

    commands = runpy.run_path(str(repo_root / "scripts/ci/check-changed.py"))[
        "commands"
    ]
    monkeypatch.chdir(tmp_path)
    webview = Path("packages/engine/crates/client_legacy/frontend")
    board = Path("packages/tools/agent-board/web")
    for root in (webview, board):
        (root / "src").mkdir(parents=True)
        for name in ("menu.tsx", "menu.test.tsx"):
            (root / "src" / name).touch()
    bundle_check = (".", ["bash", "scripts/ci/check-webview-dist.sh"])
    for name in (
        "src/menu.tsx",
        "src/menu.test.tsx",
        "vite.config.ts",
        "pnpm-lock.yaml",
        "dist/assets/index.js",
    ):
        plan = list(commands({str(webview / name)}))
        assert plan[-1] == bundle_check
    assert (str(webview), ["corepack", "pnpm", "test", "src/menu.test.tsx"]) in list(
        commands({str(webview / "src/menu.test.tsx")})
    )
    for path in (board / "src/menu.test.tsx", board / "src/menu.tsx"):
        assert bundle_check not in list(commands({str(path)}))


def test_webview_dist_check_compares_the_complete_build(
    repo_root: Path, tmp_path: Path, monkeypatch
):
    import os
    from tests.test_ci_workflows import _write_executable

    script = Path("scripts/ci/check-webview-dist.sh")
    (tmp_path / script.parent).mkdir(parents=True)
    shutil.copy(repo_root / script, tmp_path / script)
    webview = tmp_path / "packages/engine/crates/client_legacy/frontend"
    dist = webview / "dist"
    dist.mkdir(parents=True)
    bundle = dist / "index.js"
    bundle.write_text("stale")
    tools = tmp_path / "tools"
    _write_executable(
        tools / "corepack",
        '#!/bin/sh\nset -eu\ntest "$1 $2 $3" = "pnpm build --outDir"\n'
        'test -f dist/index.js\nprintf fresh > "$4/index.js"\n',
    )
    monkeypatch.setenv("PATH", f"{tools}:{os.environ['PATH']}")

    def check():
        return subprocess.run(
            ["bash", script], cwd=tmp_path, capture_output=True, text=True
        )

    stale = check()
    assert stale.returncode == 1 and "index.js" in stale.stdout
    assert bundle.read_text() == "stale"
    bundle.write_text("fresh")
    assert check().returncode == 0
    (dist / "obsolete.js").touch()
    obsolete = check()
    assert obsolete.returncode == 1 and "obsolete.js" in obsolete.stdout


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


def test_go_test_edits_only_add_their_own_package(repo_root: Path):
    def selected(*paths: str) -> set[str]:
        output = subprocess.check_output(
            ["scripts/agents/race-changed.sh", "--diff", "--files", *paths],
            cwd=repo_root,
            text=True,
        )
        return {
            line.split("/packages/")[1]
            for line in output.splitlines()
            if "/packages/" in line
        }

    assert selected("packages/shared/tuning/tunables_test.go") == {"shared/tuning"}
    source = "packages/server/fluid/eval_native.go"
    dependent = "packages/server/sim/realm/crop_growth_rules_test.go"
    affected = selected(source)
    assert "server/server" in affected
    assert selected(source, dependent) == affected
    workspace = selected("go.work")
    assert {"server/server", "shared/network/codec"} <= workspace
    for path in ("go.work.sum", "packages/server/go.mod", "packages/server/go.sum"):
        assert selected(path) == workspace
