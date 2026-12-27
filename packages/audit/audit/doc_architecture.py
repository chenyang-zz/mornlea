"""Architecture boundary checks for Godot GDScript and engine access."""

from __future__ import annotations

import os
import re
from pathlib import Path

from audit.common import get_repo_root

GODOT_PROJECT_ROOT = "apps/mornlea-godot"
GODOT_RUST_CRATE_ROOT = "packages/engine/crates/godot"

PILOT_BOOTSTRAP_GDSCRIPT = [
    "app/bootstrap/bootstrap.gd",
    "app/bootstrap/setup_required.gd",
]


def architecture_gdscript_violations(
    repo_root: Path | None = None, profile: str = "target"
) -> list[str]:
    """Scan Godot project scripts for GDScript files outside approved Bootstrap allowlist."""
    if repo_root is None:
        repo_root = get_repo_root()
    allow = set(PILOT_BOOTSTRAP_GDSCRIPT)
    violations: list[str] = []
    project_root = repo_root / GODOT_PROJECT_ROOT
    if project_root.is_dir():
        for dirpath, dirnames, filenames in os.walk(project_root):
            for skip in [".godot", ".venv", "tests"]:
                if skip in dirnames:
                    dirnames.remove(skip)
            for f in filenames:
                if f.endswith(".gd"):
                    rel = Path(dirpath, f).relative_to(project_root).as_posix()
                    if rel not in allow:
                        violations.append(
                            f"production GDScript outside Bootstrap: {rel}"
                        )
    if profile == "pilot":
        for rel in PILOT_BOOTSTRAP_GDSCRIPT:
            if not (project_root / rel).is_file():
                violations.append(f"pilot Bootstrap script is missing: {rel}")
    return violations


def architecture_engine_access_from_texts(cargo: str, sources: list[str]) -> list[str]:
    """Detect direct engine references in Godot Rust extension crate."""
    violations: list[str] = []
    if re.search(r'(?m)^\s*engine\s*=|\bpackage\s*=\s*["\']engine["\']', cargo):
        violations.append("Godot Cargo.toml references engine")
    for marker in ["mornlea_engine", "mornlea_engine.h", "nativeabi"]:
        if marker in cargo:
            violations.append(f"Godot Cargo.toml references {marker}")
    for source in sources:
        if re.search(r"\bengine\s*::|\bextern\s+crate\s+engine\b", source):
            violations.append("Godot source references engine")
        for marker in [
            "mornlea_engine",
            "mornlea_engine.h",
            "FluidEvalBatch",
            "nativeabi",
        ]:
            if marker in source:
                violations.append(f"Godot source references {marker}")
    return violations


def architecture_godot_engine_access_violations(
    repo_root: Path | None = None,
) -> list[str]:
    """Verify the Godot crate does not call numerical engine directly."""
    if repo_root is None:
        repo_root = get_repo_root()
    cargo_path = repo_root / GODOT_RUST_CRATE_ROOT / "Cargo.toml"
    cargo = cargo_path.read_text(encoding="utf-8") if cargo_path.is_file() else ""
    sources: list[str] = []
    src_dir = repo_root / GODOT_RUST_CRATE_ROOT / "src"
    if src_dir.is_dir():
        for p in src_dir.rglob("*.rs"):
            if p.is_file():
                sources.append(p.read_text(encoding="utf-8"))
    return architecture_engine_access_from_texts(cargo, sources)
