#!/usr/bin/env python3
"""Verify Rust crate layer rules and production dependencies from cargo metadata."""

from __future__ import annotations

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CONFIG = Path(__file__).resolve().with_name("layers.json")
PINNED_RUST_TOOLCHAIN = "1.97.1"


def cargo_command() -> list[str]:
    """Return the Cargo invocation from CARGO or the pinned rustup toolchain."""
    if configured := os.environ.get("CARGO"):
        return shlex.split(configured)
    if shutil.which("rustup"):
        return ["rustup", "run", PINNED_RUST_TOOLCHAIN, "cargo"]
    return ["cargo"]


def load_workspace_packages(root: Path, workspaces: list[str]) -> list[dict[str, Any]]:
    """Collect cargo metadata packages across configured workspace manifests."""
    cargo = cargo_command()
    packages: list[dict[str, Any]] = []
    for manifest in workspaces:
        cmd = [
            *cargo,
            "metadata",
            "--manifest-path",
            str(root / manifest),
            "--format-version=1",
            "--no-deps",
            "--offline",
            "--locked",
        ]
        res = subprocess.run(cmd, cwd=root, capture_output=True, text=True, check=False)
        if res.returncode != 0:
            raise RuntimeError(
                f"cargo metadata failed ({manifest}): {res.stderr.strip()}"
            )
        packages.extend(json.loads(res.stdout).get("packages", []))
    return packages


def production_dependencies(
    package: dict[str, Any], workspace_names: set[str]
) -> tuple[set[str], set[str]]:
    """Extract non-dev workspace and external dependencies using real package names."""
    ws, ext = set(), set()
    for dep in package.get("dependencies", []):
        if dep.get("kind") == "dev":
            continue
        name = dep["name"]
        if dep.get("source") is None and name in workspace_names:
            ws.add(name)
        else:
            ext.add(name)
    return ws, ext


def validate_metadata(
    config: dict[str, Any], packages: list[dict[str, Any]]
) -> list[str]:
    """Validate crate layout, lib target names, layer direction, and dep allowlists."""
    errors: list[str] = []
    may_depend: dict[str, list[str]] = config["may_depend"]
    specs: dict[str, dict[str, Any]] = config["crates"]
    by_name: dict[str, dict[str, Any]] = {}
    for pkg in packages:
        name = pkg["name"]
        if name in by_name:
            errors.append(f"duplicate workspace package: {name}")
        else:
            by_name[name] = pkg

    ws_names = set(by_name)
    for name in sorted(ws_names - set(specs)):
        errors.append(f"unclassified Rust workspace member: {name}")
    for name in sorted(set(specs) - ws_names):
        errors.append(f"configured crate missing from workspace metadata: {name}")

    for name, pkg in sorted(by_name.items()):
        manifest = Path(pkg["manifest_path"])
        if manifest.parts[-3:] != ("crates", name, "Cargo.toml"):
            errors.append(f"{name}: mismatched crate directory ({manifest})")
        for target in pkg.get("targets", []):
            src = Path(target["src_path"])
            if src.parts[-2:] == ("src", "lib.rs") and target["name"] != name:
                errors.append(
                    f"{name}: src/lib.rs target {target['name']!r} != {name!r}"
                )

        spec = specs.get(name)
        if spec is None:
            continue
        layer = spec["layer"]
        allowed_layers = may_depend.get(layer)
        if allowed_layers is None:
            errors.append(f"{name}: unknown layer {layer!r}")
            continue

        ws_actual, ext_actual = production_dependencies(pkg, ws_names)
        ws_allowed = set(spec.get("workspace_deps", []))
        ext_allowed = set(spec.get("external_deps", []))

        for dep in sorted(ws_actual):
            dep_spec = specs.get(dep)
            if dep_spec and dep_spec["layer"] not in allowed_layers:
                errors.append(
                    f"{name} ({layer}) cannot depend on {dep} ({dep_spec['layer']})"
                )
            if dep not in ws_allowed:
                errors.append(f"{name} cannot depend on workspace crate {dep}")
        for dep in sorted(ext_actual - ext_allowed):
            errors.append(f"{name} cannot depend on external crate {dep}")
        for req in spec.get("required_workspace_deps", []):
            if req not in ws_actual:
                errors.append(f"{name} must depend on workspace crate {req}")
        if spec.get("exact", False):
            missing = sorted((ws_allowed - ws_actual) | (ext_allowed - ext_actual))
            if missing:
                errors.append(
                    f"{name} requires exact production deps (missing: {', '.join(missing)})"
                )
    return errors


def format_listing(config: dict[str, Any], packages: list[dict[str, Any]]) -> str:
    """Format a summary of each crate's layer and production dependencies."""
    specs: dict[str, dict[str, Any]] = config["crates"]
    ws_names = {pkg["name"] for pkg in packages}
    lines = []
    for pkg in sorted(packages, key=lambda item: item["name"]):
        name = pkg["name"]
        layer = specs.get(name, {}).get("layer", "unclassified")
        ws_deps, ext_deps = production_dependencies(pkg, ws_names)
        ws_s = ", ".join(sorted(ws_deps)) or "-"
        ext_s = ", ".join(sorted(ext_deps)) or "-"
        lines.append(f"{name} [{layer}] workspace: {ws_s} | external: {ext_s}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    parser.add_argument("--list", action="store_true", help="List crates and deps.")
    args = parser.parse_args(argv)
    try:
        config = json.loads(args.config.read_text(encoding="utf-8"))
        packages = load_workspace_packages(REPO_ROOT, config["workspaces"])
    except (OSError, KeyError, json.JSONDecodeError, RuntimeError) as error:
        print(f"layer check failed: {error}", file=sys.stderr)
        return 2
    if args.list:
        print(format_listing(config, packages))
    errors = validate_metadata(config, packages)
    for error in errors:
        print(error, file=sys.stderr)
    if errors:
        return 1
    if not args.list:
        print(f"Layer check passed ({len(packages)} workspace crates).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
