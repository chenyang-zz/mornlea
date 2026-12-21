import argparse
import os
import shlex
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

AUDIT = "packages/audit"
AGENT = "packages/agent"
ENGINE = "packages/engine"
WEBVIEW = f"{ENGINE}/crates/client_legacy/frontend"
FRONTENDS = (WEBVIEW, "packages/tools/agent-board/web")
FLUID_REPLAY_INPUTS = {
    f"{ENGINE}/crates/server/src/rules/fluids.rs",
    f"{ENGINE}/crates/server/src/rules/fluids/rescan.rs",
    f"{ENGINE}/crates/server/src/rules/fluids/scan.rs",
    f"{ENGINE}/crates/server/src/rules/fluids/update.rs",
    f"{ENGINE}/crates/server/src/core/state/fluid_read.rs",
    f"{ENGINE}/crates/server/src/core/step.rs",
    f"{ENGINE}/crates/server/src/core/step/dispatch.rs",
    f"{ENGINE}/crates/world/src/fluid_rules.rs",
    f"{ENGINE}/crates/engine/src/fluid_eval.rs",
    f"{ENGINE}/crates/engine/src/fluid_rescan.rs",
    f"{ENGINE}/crates/engine/src/native/fluid_eval.rs",
    f"{ENGINE}/crates/engine/src/native/fluid_rescan.rs",
}

AUDIT_TESTS = {
    "boundaries": "unit_boundary sim_authority godot documentation",
    "comments": "comments",
    "common": "workspace dependency source_guards identity_and_baseline",
    "dependencies": "dependency documentation source_guards",
    "documentation": "documentation",
    "workspace": "workspace unit_boundary",
}
AGENT_TESTS = {
    "app": "http_v1 gateway_cli",
    "extension-api": "contracts import_boundaries",
    "config": "config gateway_cli http_v1",
    "agents": "harness_boundary",
    "models": "dialogue planner",
    "persistence": "memory_store",
    "runtime": "leases http_v1",
    "store": "memory_store memory_no_checkpoint leases",
    "tools": "mcp_adapter response_limit",
    "integration": "contracts http_v1",
}
DOC_CHECKS = (
    "documentation_manifest_classifies_current_markdown",
    "legacy_documentation_remains_unchanged_until_pair_migration",
    "completed_documentation_pairs_are_synchronized",
    "documentation_links",
    "documentation_semantic_claims",
    "current_documentation_versions",
    "root_guide_indexes_the_shared_instructions",
    "scoped_guides_link_to_existing_targets",
)


def changed_paths(snapshot_base):
    def git(*args):
        return subprocess.check_output(["git", *args])

    if snapshot_base:
        data = git(
            "diff", "--no-renames", "--name-only", "-z", snapshot_base, "HEAD", "--"
        )
    else:
        ref = subprocess.run(
            ["git", "rev-parse", "--verify", "-q", "HEAD"],
            stdout=subprocess.PIPE,
            check=False,
        )
        if ref.returncode == 1:
            head = git("hash-object", "-t", "tree", os.devnull).strip()
        else:
            ref.check_returncode()
            head = ref.stdout.strip()
        data = git("diff", "--no-renames", "--name-only", "-z", head, "--")
        data += git("ls-files", "-z", "--others", "--exclude-standard")
    return {os.fsdecode(p) for p in data.split(b"\0") if p}


def python_tests(project, path):
    tests = Path(project, "tests")
    if path.is_relative_to(tests) and (
        path.match("test_*.py") or path.match("*_test.py")
    ):
        return {path} if path.is_file() else set()
    if project == AUDIT:
        owners = AUDIT_TESTS.get(path.stem, "workspace")
    else:
        owners = next(
            (AGENT_TESTS[p] for p in path.parts[2:] if p in AGENT_TESTS),
            "import_boundaries",
        )
    selected = {tests / f"test_{owner}.py" for owner in owners.split()}
    if project == AGENT and "src" in path.parts and path.suffix == ".py":
        module = ".".join(
            path.with_suffix("").parts[path.parts.index("src") + 1 :]
        ).removesuffix(".__init__")
        selected.update(
            test
            for test in tests.glob("test_*.py")
            if module in test.read_text(encoding="utf-8")
        )
    return selected


def rust_checks(crate, targets):
    package = "godot@0.1.0" if crate == "godot" else crate
    cargo = ["cargo", "test", "--locked", "-p", package]
    # Go helpers in these targets link the engine from this checkout's release
    # directory. A shared Cargo cache alone does not populate that directory.
    if crate == "server" and targets & {"", "server_contract"}:
        yield ".", ["make", "rust"]
    if "" in targets:
        if crate != "server":
            yield ENGINE, cargo
            return
        yield ENGINE, [*cargo, "--lib", "--bins", "--test", "server_contract"]
        targets = targets - {"server_contract"}
    agent_tests = targets & {"agent_process", "server_replay"}
    if agent_tests:
        yield AGENT, ["uv", "sync", "--locked"]
    for target in sorted(targets - {""}):
        cmd = [*cargo, "--test", target]
        if target in agent_tests:
            python = Path(AGENT, ".venv/bin/python").absolute()
            cmd = ["env", f"MORNLEA_AGENT_PYTHON={python}", *cmd]
        yield ENGINE, cmd


def script_test(path):
    if path.match("*_test.py") or path.match("test_*.py"):
        return path
    if str(path) == "apps/mornlea-godot/app/host/feature_host.py":
        return Path("apps/mornlea-godot/tests/unit/test_rust_feature_host.py")
    if str(path) == "apps/mornlea-godot/tests/scripts/visual_capture.py":
        return Path("apps/mornlea-godot/tests/test_visual_capture.py")
    return path.with_name(path.stem.replace("-", "_") + "_test.py")


def commands(paths):
    audit, agent, scripts, go = set(), set(), set(), set()
    crates, web = defaultdict(set), defaultdict(set)
    rust_workspace = False
    for name in paths:
        path = Path(name)
        frontend = next(
            (root for root in FRONTENDS if name.startswith(root + "/")), None
        )
        if name.endswith(".md") or name.startswith("docs/"):
            audit.update(f"test_documentation.py::test_{node}" for node in DOC_CHECKS)
            if name.startswith("docs/architecture-target"):
                audit.add(
                    "test_documentation.py::test_architecture_target_documents_foundation_and_rollback"
                )
        elif name.startswith(AUDIT + "/"):
            audit.update(
                str(p.relative_to(AUDIT + "/tests")) for p in python_tests(AUDIT, path)
            )
        elif name.startswith(AGENT + "/"):
            agent.update(python_tests(AGENT, path))
        elif name.startswith("packages/contracts/companion-agent/") and name.endswith(
            ".json"
        ):
            agent.add(Path(AGENT, "tests/test_contracts.py"))
            audit.add("test_companion_agent.py")
        elif name in {"go.work", "go.work.sum"} or path.name in {"go.mod", "go.sum"}:
            audit.update(["test_workspace.py", "test_unit_boundary.py"])
            go.add(name)
        elif name.startswith("packages/") and name.endswith(".go"):
            go.add(name)
        elif name == "scripts/ci/check-source.py":
            audit.add("test_source_gate.py")
        elif name in {
            "scripts/ci/pre-commit",
            "scripts/ci/check-changed.py",
            "scripts/ci/check-webview-dist.sh",
            "scripts/ci/local-check.sh",
            "scripts/agents/gates.sh",
            "scripts/agents/race-changed.sh",
        }:
            audit.add("test_local_validation.py")
            if name == "scripts/ci/pre-commit":
                audit.update(("test_source_gate.py", "test_commit_formatting.py"))
        elif name == "Makefile" or name.startswith(
            ("scripts/ci/", ".github/workflows/")
        ):
            audit.add("test_ci_workflows.py")
            if name == "Makefile" or name.startswith(".github/"):
                audit.add("test_local_validation.py")
        elif name.startswith("scripts/agent-hooks/"):
            scripts.add(("node", "--test", "scripts/agent-hooks/guard.test.mjs"))
        elif name.startswith(("apps/mornlea-godot/", "scripts/")):
            test = script_test(path)
            if test.is_file():
                scripts.add(
                    (
                        "uv",
                        "run",
                        "--project",
                        AUDIT,
                        "--locked",
                        "python",
                        "-m",
                        "unittest",
                        str(test),
                    )
                )
            elif name.startswith(("apps/mornlea-godot/", "scripts/godot/")):
                audit.add("test_godot.py")
                scripts.add(("make", "godot-project-check"))
            elif name == "scripts/client-native-data.go":
                scripts.add(("go", "run", name, "-check"))
            elif name.startswith("scripts/engine/"):
                audit.add("test_identity_and_baseline.py")
            elif name.startswith("scripts/rust-server-"):
                crates["server"].add("persistence_failure")
        elif frontend:
            web[frontend].add(path.relative_to(frontend))
        elif path.is_relative_to(ENGINE) and path.name in {"Cargo.toml", "Cargo.lock"}:
            # Dependency resolution and features can affect more than the edited crate.
            rust_workspace = True
        elif name.startswith(ENGINE + "/crates/") and len(path.parts) > 4:
            root = Path(*path.parts[:4])
            if not (root / "Cargo.toml").is_file():
                continue
            target = (
                Path(path.parts[5]).stem
                if len(path.parts) >= 6 and path.parts[4] == "tests"
                else ""
            )
            if not (root / "tests" / (target + ".rs")).is_file():
                target = ""
            crates[root.name].add(target)
        elif name.startswith(ENGINE + "/include/"):
            stem = path.stem.removeprefix("mornlea_")
            crates["client_legacy" if stem == "client" else stem].add("")
        elif name.startswith((ENGINE + "/tests/", "testdata/runtime-migration/")):
            crates["domain"].add("corpus_loader")
        elif name.startswith(ENGINE + "/"):
            audit.add("test_identity_and_baseline.py")

    if audit:
        files = sorted(
            f"{AUDIT}/tests/{t}"
            for t in audit
            if "::" not in t or t.split("::")[0] not in audit
        )
        yield (
            ".",
            [
                "uv",
                "run",
                "--project",
                AUDIT,
                "--locked",
                "pytest",
                "-m",
                "not native",
                *files,
            ],
        )
    if agent:
        files = sorted(str(test.relative_to(AGENT)) for test in agent)
        yield AGENT, ["uv", "run", "--locked", "pytest", *files]
    for command in sorted(scripts):
        yield ".", command
    for root, files in sorted(web.items()):
        yield root, ["corepack", "pnpm", "install", "--frozen-lockfile"]
        test_only = all(p.stem.endswith((".test", ".spec")) for p in files)
        if test_only and all((Path(root) / p).is_file() for p in files):
            yield root, ["corepack", "pnpm", "test", *sorted(map(str, files))]
        elif all(p.parts[0] == "src" and (Path(root) / p).is_file() for p in files):
            yield (
                root,
                [
                    "corepack",
                    "pnpm",
                    "exec",
                    "vitest",
                    "related",
                    "--run",
                    "--passWithNoTests",
                    *sorted(map(str, files)),
                ],
            )
        else:
            yield root, ["corepack", "pnpm", "test"]
        # Tailwind scans WebView tests for utility classes too.
        if root == WEBVIEW:
            yield ".", ["bash", "scripts/ci/check-webview-dist.sh"]
    if rust_workspace:
        yield ".", ["make", "ci-rust-quality"]
    else:
        if paths & FLUID_REPLAY_INPUTS:
            crates["server"].add("server_replay")
        for crate, targets in sorted(crates.items()):
            yield from rust_checks(crate, targets)
    if go:
        yield ".", ["scripts/agents/race-changed.sh", "--files", *sorted(go)]


def main():
    parser = argparse.ArgumentParser(description="Run checks for changed files.")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    checks = list(commands(changed_paths(os.getenv("MORNLEA_VALIDATION_BASE"))))
    if not checks:
        print("No applicable tests for changed files.")
    for cwd, argv in checks:
        command = shlex.join(argv)
        print(
            command if cwd == "." else f"(cd {shlex.quote(cwd)} && {command})",
            flush=True,
        )
        if not args.dry_run:
            subprocess.run(argv, cwd=cwd, check=True)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(exc.returncode)
    except OSError as exc:
        sys.exit(str(exc))
