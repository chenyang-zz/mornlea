"""Common repository discovery and subprocess execution utilities for Mornlea audit."""

import subprocess
from pathlib import Path


def _is_repo_root(path: Path) -> bool:
    return (path / "packages" / "engine" / "Cargo.toml").is_file() and (
        path / "Makefile"
    ).is_file()


def get_repo_root() -> Path:
    """Locate the repository root containing packages/engine/Cargo.toml and Makefile."""
    # Traverse upward from current file's location
    for parent in Path(__file__).resolve().parents:
        if _is_repo_root(parent):
            return parent

    # Traverse upward from current working directory as fallback
    cwd = Path.cwd().resolve()
    for parent in [cwd, *cwd.parents]:
        if _is_repo_root(parent):
            return parent

    raise RuntimeError(
        "Could not find repository root containing packages/engine/Cargo.toml and Makefile"
    )


def run_cmd(
    cmd: list[str],
    cwd: Path | None = None,
    *,
    capture_output: bool = True,
    text: bool = True,
    check: bool = False,
    env: dict[str, str] | None = None,
    timeout: float | None = None,
) -> subprocess.CompletedProcess:
    """Execute a subprocess command and return CompletedProcess result."""
    return subprocess.run(
        cmd,
        cwd=cwd,
        capture_output=capture_output,
        text=text,
        check=check,
        env=env,
        timeout=timeout,
    )
