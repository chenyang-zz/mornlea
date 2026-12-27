"""Tests for companion agent service boundaries and contracts."""

import os
from pathlib import Path


def test_companion_agent_repository_boundary(repo_root: Path) -> None:
    """Verify companion agent distribution boundary files and lack of test fixtures in production."""
    agent = repo_root / "packages" / "agent"
    harness = agent / "harness" / "src" / "harness"
    gateway = agent / "app" / "src" / "app" / "gateway"

    required_files = [
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "http-v1"
        / "manifest.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "http-v1"
        / "schema.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "mcp-v1"
        / "manifest.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "mcp-v1"
        / "schema.json",
        agent / "pyproject.toml",
        agent / "uv.lock",
        gateway / "app.py",
        harness / "tools" / "mcp_session.py",
        harness / "agents" / "companion" / "planner_factory.py",
        harness / "domain" / "http_v1.py",
        harness / "store" / "sqlite_memory.py",
        harness / "persistence" / "sqlite_schema.py",
        harness / "store" / "memory_ops.py",
        agent / "tests" / "integration" / "process.py",
    ]

    for req in required_files:
        assert req.is_file(), (
            f"companion agent distribution boundary missing file: {req.relative_to(repo_root)}"
        )

    harness_pyproject = (agent / "harness" / "pyproject.toml").read_text(
        encoding="utf-8"
    )
    for marker in [
        '"../../../packages/contracts/companion-agent/mcp-v1/manifest.json"',
        '"../../../packages/contracts/companion-agent/mcp-v1/schema.json"',
    ]:
        assert marker in harness_pyproject, (
            f"Python wheel missing shared MCP contract: {marker}"
        )

    for pub_dir in [harness, gateway]:
        for root_dir, _, files in os.walk(pub_dir):
            for file in files:
                if file.endswith(".py"):
                    name_lower = file.lower()
                    assert "fake" not in name_lower and "fixture" not in name_lower, (
                        f"test fake/fixture must not enter Python distribution: {Path(root_dir) / file}"
                    )


def test_companion_agent_make_targets(repo_root: Path) -> None:
    """Verify companion-agent Makefile targets, recipes, and command markers."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")

    for target in ["companion-agent-check", "companion-agent-integration"]:
        assert f".PHONY: {target}" in makefile or f" {target} " in makefile, (
            f"Makefile .PHONY missing {target}"
        )
        assert f"make {target}" in makefile, f"make help missing {target}"

    check_recipe = ""
    integration_recipe = ""
    lines = makefile.splitlines()
    for idx, line in enumerate(lines):
        if line == "companion-agent-check:":
            check_recipe = "\n".join(lines[idx + 1 : idx + 10])
        elif line == "companion-agent-integration:":
            integration_recipe = "\n".join(lines[idx + 1 : idx + 10])

    for cmd in [
        "uv sync --locked",
        "uv run ruff format --check .",
        "uv run ruff check .",
        "uv run mypy",
        "uv run pytest -q",
    ]:
        assert cmd in check_recipe, f"companion-agent-check missing command: {cmd}"

    for cmd in [
        "uv sync --locked",
        "tests/integration",
        "MORNLEA_AGENT_PYTHON",
        "--test agent_process",
    ]:
        assert cmd in integration_recipe, (
            f"companion-agent-integration missing marker: {cmd}"
        )


def test_companion_agent_quickstart_selects_rust_process_tests(repo_root: Path) -> None:
    """Verify bilingual test-quickstart docs point to the Rust agent_process integration target."""
    expected_cmd = (
        'MORNLEA_AGENT_PYTHON="$PWD/packages/agent/.venv/bin/python" '
        "cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test agent_process"
    )
    for rel in (
        Path("docs/notes/test-quickstart.md"),
        Path("docs/notes/test-quickstart.zh.md"),
    ):
        quickstart = (repo_root / rel).read_text(encoding="utf-8")
        assert expected_cmd in quickstart, (
            f"{rel.as_posix()} must document the Rust agent_process integration command "
            "with an absolute MORNLEA_AGENT_PYTHON path"
        )
    assert (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "server"
        / "tests"
        / "agent_process.rs"
    ).is_file()
