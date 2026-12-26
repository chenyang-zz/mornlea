"""Tests for repository root discovery and command execution helpers."""

from pathlib import Path

from audit.common import get_repo_root, run_cmd


def test_repo_root_resolves_and_contains_active_markers() -> None:
    root = get_repo_root()
    assert isinstance(root, Path)
    assert root.is_dir()
    assert (root / "packages" / "engine" / "Cargo.toml").is_file()
    assert (root / "Makefile").is_file()
    assert (root / "packages").is_dir()


def test_repo_root_fixture_matches(repo_root: Path) -> None:
    assert repo_root == get_repo_root()
    assert (repo_root / "packages" / "engine" / "Cargo.toml").is_file()
    assert (repo_root / "Makefile").is_file()


def test_run_cmd_executes_successfully() -> None:
    root = get_repo_root()
    result = run_cmd(["echo", "mornlea-audit"], cwd=root)
    assert result.returncode == 0
    assert result.stdout.strip() == "mornlea-audit"
