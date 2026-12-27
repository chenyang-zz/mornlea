#!/usr/bin/env python3
"""Run focused verification checks for changed files."""

from __future__ import annotations

import argparse
import os
import shlex
import subprocess
from collections import defaultdict
from pathlib import Path

AGENT = "agent"
CARGO = ["rustup", "run", "1.97.1", "cargo"]
FLUID_REPLAY_INPUTS = {
    "crates/server/src/rules/fluids.rs",
    "crates/server/src/rules/fluids/rescan.rs",
    "crates/server/src/rules/fluids/scan.rs",
    "crates/server/src/rules/fluids/update.rs",
    "crates/server/src/core/state/fluid_read.rs",
    "crates/server/src/core/step.rs",
    "crates/server/src/core/step/dispatch.rs",
    "crates/world/src/fluid_rules.rs",
    "crates/engine/src/fluid_eval.rs",
    "crates/engine/src/fluid_rescan.rs",
    "crates/engine/src/native/fluid_eval.rs",
    "crates/engine/src/native/fluid_rescan.rs",
}
AGENT_TESTS = {
    "app": "http_v1 gateway_cli",
    "config": "config gateway_cli http_v1",
    "agents": "harness_boundary",
    "domain": "contracts import_boundaries",
    "models": "dialogue planner",
    "persistence": "memory_store",
    "runtime": "leases http_v1",
    "store": "memory_store memory_no_checkpoint leases",
    "tools": "mcp_adapter response_limit",
    "integration": "contracts http_v1",
}
TOOL_UNITTESTS = {
    "tools/layers.json": ("tools/tests/test_layers.py",),
    "tools/check_layers.py": ("tools/tests/test_layers.py",),
    "tools/check_comments.py": ("tools/tests/test_comments.py",),
    "tools/check_docs.py": ("tools/tests/test_docs.py",),
    "tools/check_source.py": ("tools/tests/test_source.py",),
    "tools/check_changed.py": (
        "tools/tests/test_pre_commit.py",
        "tools/tests/test_source.py",
    ),
    ".githooks/pre-commit": ("tools/tests/test_pre_commit.py",),
    "Makefile": ("tools/tests/test_pre_commit.py",),
}


def changed_paths(snapshot_base: str | None) -> set[str]:
    def git(*args: str) -> bytes:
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


def agent_tests_for(path: Path) -> set[Path]:
    tests = Path(AGENT, "tests")
    if path.is_relative_to(tests) and (
        path.match("test_*.py") or path.match("*_test.py")
    ):
        return {path} if path.is_file() else set()
    owners = next(
        (AGENT_TESTS[part] for part in path.parts[1:] if part in AGENT_TESTS),
        "import_boundaries",
    )
    selected = {tests / f"test_{owner}.py" for owner in owners.split()}
    if "src" in path.parts and path.suffix == ".py":
        module = ".".join(
            path.with_suffix("").parts[path.parts.index("src") + 1 :]
        ).removesuffix(".__init__")
        selected.update(
            test
            for test in tests.glob("test_*.py")
            if module in test.read_text(encoding="utf-8")
        )
    return {test for test in selected if test.is_file()}


def rust_checks(crate: str, targets: set[str]):
    package = "godot@0.1.0" if crate == "godot" else crate
    cargo = [*CARGO, "test", "--locked", "-p", package]
    if "" in targets:
        if crate != "server":
            yield ".", cargo
            return
        yield ".", [*cargo, "--lib", "--bins", "--test", "server_contract"]
        targets = targets - {"server_contract"}
    agent_targets = targets & {"agent_process", "server_replay"}
    if agent_targets:
        yield AGENT, ["uv", "sync", "--locked"]
    for target in sorted(targets - {""}):
        cmd = [*cargo, "--test", target]
        if target in agent_targets:
            python = Path(AGENT, ".venv/bin/python").absolute()
            cmd = ["env", f"MORNLEA_AGENT_PYTHON={python}", *cmd]
        yield ".", cmd


def commands(paths: set[str]):
    checks: set[tuple[str, ...]] = set()
    unittests: set[str] = set()
    agent_files: set[Path] = set()
    crates: dict[str, set[str]] = defaultdict(set)

    for name in sorted(paths):
        path = Path(name)
        if name.endswith(".md") or name.startswith("docs/"):
            checks.add(("python3", "tools/check_docs.py"))
        elif name in {
            "Cargo.toml",
            "Cargo.lock",
            "tools/layers.json",
            "tests/layers.rs",
        }:
            checks.add(("python3", "tools/check_layers.py"))
            if name == "tools/layers.json":
                unittests.add("tools/tests/test_layers.py")
        elif name.startswith("crates/") and len(path.parts) >= 3:
            crate_root = Path("crates", path.parts[1])
            if not (crate_root / "Cargo.toml").is_file():
                continue
            if path.name == "Cargo.toml":
                checks.add(("python3", "tools/check_layers.py"))
            target = ""
            if len(path.parts) >= 4 and path.parts[2] == "tests":
                candidate = Path(path.parts[3]).stem
                if (crate_root / "tests" / f"{candidate}.rs").is_file():
                    target = candidate
            crates[crate_root.name].add(target)
        elif name.startswith(f"{AGENT}/"):
            agent_files.update(agent_tests_for(path))
        elif name.startswith("contracts/"):
            agent_files.add(Path(AGENT, "tests/test_contracts.py"))
            crates["server"].add("server_contract")
        elif name.startswith(("godot/", "tools/godot/")):
            checks.add(("tools/godot/validate-project.sh",))
            checks.add(("python3", "tools/godot/capability_registry_check.py", "godot"))
            checks.add(("tools/godot/sync-assets.sh", "--check"))
            unittests.add("tools/godot/rust_session_smoke_test.py")
            if name in {"tools/godot/sync-assets.sh", "tools/godot/sync_assets.py"}:
                unittests.add("tools/tests/test_sync_assets.py")
        elif name.startswith("tools/rust-cache/") or name == ".cargo/config.toml":
            unittests.add("tools/tests/test_rust_cache.py")
        elif name.startswith("tools/server/"):
            crates["server"].add("persistence_failure")
        elif name.startswith("tools/tests/") and path.match("test_*.py"):
            if path.is_file():
                unittests.add(name)
        elif name in TOOL_UNITTESTS:
            unittests.update(TOOL_UNITTESTS[name])
            if name == "tools/check_layers.py":
                checks.add(("python3", "tools/check_layers.py"))
            elif name == "tools/check_comments.py":
                checks.add(("python3", "tools/check_comments.py"))
            elif name == "tools/check_docs.py":
                checks.add(("python3", "tools/check_docs.py"))
            elif name == "tools/check_source.py":
                checks.add(("python3", "tools/check_source.py", "--all"))
        elif name.startswith(("tools/", ".githooks/")):
            checks.add(("python3", "tools/check_comments.py"))
            checks.add(("python3", "tools/check_source.py", "--all"))
            if name.startswith("tools/ci/"):
                checks.add(("tools/ci/doctor.sh", "preflight"))
        elif name.startswith(("tests/", "testdata/runtime-migration/")):
            crates["domain"].add("corpus_loader")

    for cmd in sorted(checks):
        yield ".", list(cmd)
    if unittests:
        yield ".", ["python3", "-m", "unittest", *sorted(unittests)]
    if agent_files:
        rel_tests = sorted(str(test.relative_to(AGENT)) for test in agent_files)
        yield AGENT, ["uv", "run", "--locked", "pytest", *rel_tests]
    if paths & FLUID_REPLAY_INPUTS:
        crates["server"].add("server_replay")
    for crate, targets in sorted(crates.items()):
        yield from rust_checks(crate, targets)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)
    plan = list(commands(changed_paths(os.getenv("MORNLEA_VALIDATION_BASE"))))
    if not plan:
        print("No applicable tests for changed files.")
        return 0
    for cwd, cmd in plan:
        rendered = shlex.join(cmd)
        print(
            rendered if cwd == "." else f"(cd {shlex.quote(cwd)} && {rendered})",
            flush=True,
        )
        if not args.dry_run:
            subprocess.run(cmd, cwd=cwd, check=True)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except subprocess.CalledProcessError as exc:
        raise SystemExit(exc.returncode) from exc
    except OSError as exc:
        raise SystemExit(str(exc)) from exc
