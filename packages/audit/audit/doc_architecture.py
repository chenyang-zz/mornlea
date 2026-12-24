"""Architecture boundary checks for Go real-time ownership, GDScript, and engine access."""

from __future__ import annotations

import os
from pathlib import Path
import re

from audit.common import get_repo_root

PILOT_GO_CLIENT_CORE_PACKAGE = "packages/client/cmd/mornlea-godot-core"
GODOT_PROJECT_ROOT = "apps/mornlea-godot"
GODOT_RUST_CRATE_ROOT = "packages/engine/crates/godot"

GRANDFATHERED_GO_REALTIME_PACKAGES = [
    "packages/client/client",
    "packages/client/cmd/mornlea-godot-core",
    "packages/client/lod",
    "packages/client/mesh",
    "packages/client/presentation",
    "packages/client/runtime",
    "packages/server/cmd/mornlea-server",
    "packages/server/fluid",
    "packages/server/server",
    "packages/server/server/persistence",
    "packages/server/sim/contract",
    "packages/server/sim/entity",
    "packages/server/sim/realm",
    "packages/server/sim/runtime",
    "packages/shared/core",
    "packages/shared/nativeabi",
    "packages/shared/network",
    "packages/shared/network/codec",
    "packages/shared/network/protocol",
    "packages/shared/network/tcp",
    "packages/shared/physics",
    "packages/shared/worldgen",
]

PILOT_BOOTSTRAP_GDSCRIPT = [
    "app/bootstrap/bootstrap.gd",
    "app/bootstrap/setup_required.gd",
]


def is_go_realtime_import(imported: str) -> bool:
    """Check if imported package is part of the real-time boundary."""
    return (
        imported.startswith("packages/shared/network")
        or imported.startswith("packages/server/sim")
        or imported == "packages/client/runtime"
        or imported == "packages/shared/nativeabi"
    )


def package_owns_go_realtime(pkg: str, imports: list[str] | set[str]) -> bool:
    """Determine whether Go package owns real-time responsibilities."""
    if (
        pkg.startswith("packages/tools")
        or pkg == "packages/audit"
        or pkg.startswith("packages/contracts")
    ):
        return False
    if pkg == PILOT_GO_CLIENT_CORE_PACKAGE:
        return True
    for imported in imports:
        if is_go_realtime_import(imported):
            return True
    return (
        pkg
        in (
            "packages/client/client",
            "packages/client/runtime",
            "packages/client/presentation",
        )
        or pkg.startswith("packages/server/sim/")
        or pkg
        in (
            "packages/server/server",
            "packages/server/server/persistence",
            "packages/shared/nativeabi",
        )
        or pkg.startswith("packages/shared/network")
    )


def architecture_realtime_growth_violations(
    packages: dict[str, list[str] | set[str]],
    profile: str,
) -> list[str]:
    """Check that no new Go package assumes real-time ownership beyond grandfathered inventory."""
    inventory = set(GRANDFATHERED_GO_REALTIME_PACKAGES)
    violations: list[str] = []
    for pkg in sorted(packages.keys()):
        if not package_owns_go_realtime(pkg, packages[pkg]):
            continue
        if pkg in inventory:
            if profile == "target" and pkg == PILOT_GO_CLIENT_CORE_PACKAGE:
                continue
            continue
        violations.append(
            f"new Go real-time ownership {pkg} is not in the grandfathered inventory"
        )
    if profile == "pilot" and PILOT_GO_CLIENT_CORE_PACKAGE not in inventory:
        violations.append("pilot profile lost the Go client-core transition exception")
    return violations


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
            for skip in [".godot", ".venv", "tests", "py4godot"]:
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


def architecture_go_host_boundary_from_imports(
    imports: dict[str, list[str] | set[str]],
) -> list[str]:
    """Check that Go packages do not import Godot, Python, or GPU bindings."""
    violations: list[str] = []
    for pkg in sorted(imports.keys()):
        if pkg == "packages/audit":
            continue
        for imported in imports[pkg]:
            lower = imported.lower()
            if "godot" in lower:
                violations.append(f"{pkg} imports Godot binding {imported}")
            elif "py4godot" in lower or "cpython" in lower:
                violations.append(f"{pkg} imports Python runtime binding {imported}")
            elif "webgpu" in lower or "vulkan" in lower:
                violations.append(f"{pkg} imports GPU binding {imported}")
    return violations
