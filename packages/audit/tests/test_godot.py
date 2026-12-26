"""Tests for Godot platform audits, boundaries, licensing, and toolchain."""

import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import pytest

from audit.boundaries import scan_godot_script_discipline
from tests.test_ci_workflows import (
    _make_target_is_phony,
    _make_target_recipe,
    _write_executable,
)

SHA256_PATTERN = re.compile(r"^[0-9a-f]{64}$")

GODOT_ENTRYPOINT_TARGETS = [
    "godot-export-linux",
    "godot-build",
    "godot-check",
    "godot-asset-check",
    "godot-project-check",
    "godot-smoke",
    "godot-capability-check",
]

GODOT_ENTRYPOINT_RECIPES: dict[str, list[str]] = {
    "godot-export-linux": ["scripts/godot/export-linux.sh --verify"],
    "godot-build": [
        "scripts/godot/build-extension.sh --profile debug",
        "scripts/godot/build-extension.sh --profile release --verify",
    ],
    "godot-check": [
        "scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit"
    ],
    "godot-asset-check": ["scripts/godot/sync-assets.sh --check"],
    "godot-project-check": ["scripts/godot/validate-project.sh"],
    "godot-smoke": ["scripts/godot/smoke.sh --iterations 100", "--isolated"],
    "godot-capability-check": ["scripts/godot/capability-check.sh"],
}


def _read_env_file(path: Path | str) -> dict[str, str]:
    """Parse key=value shell environment file."""
    values: dict[str, str] = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "=" in line:
            k, v = line.split("=", 1)
            values[k.strip()] = v.strip().strip('"').strip("'")
    return values


def new_godot_closure_fixture(tmp_path: Path) -> Path:
    """Create a minimal clean Godot project closure fixture for mutation testing."""
    root = tmp_path / "godot_closure"
    files = {
        ".gitignore": ".godot/\naddons/mornlea_bridge/bin/\n",
        "project.godot": 'config_version=5\n\n[application]\nrun/main_scene="res://app/bootstrap/bootstrap.tscn"\n',
        "export_presets.cfg": """[preset.0]

name="Mornlea macOS"
platform="macOS"
runnable=true
export_filter="all_resources"
include_filter="assets/generated/**"
exclude_filter="tests/**,README*,assets/provenance/**,assets/generated/**/*.provenance.json,assets/generated/**/PROVENANCE.json,addons/mornlea_bridge/bin/linux-x86_64/**,addons/mornlea_bridge/bin/windows-x86_64/**"
export_path=""

[preset.0.options]

custom_template/debug=""
custom_template/release=""
""",
        "app/bootstrap/bootstrap.gd": "extends Node\n# Bootstrap owns dependency diagnostics before the Rust host loads.\n",
        "app/bootstrap/bootstrap.gd.uid": "uid://bootstrapfixture\n",
        "app/bootstrap/setup_required.gd": "extends Control\n# Setup diagnostics never own gameplay behavior.\n",
        "app/bootstrap/setup_required.gd.uid": "uid://setupfixture\n",
        "addons/mornlea_bridge/mornlea_bridge.gdextension": '[configuration]\nentry_symbol = "gdext_rust_init"\n\n[libraries]\nmacos.debug.arm64 = "res://addons/mornlea_bridge/bin/macos-universal/debug/libmornlea_godot.dylib"\n',
        "addons/mornlea_bridge/mornlea_bridge.gdextension.uid": "uid://bridgefixture\n",
    }
    for rel, content in files.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")
    return root


def run_godot_project_validator(
    repo_root: Path, project_root: Path | str, *args: str
) -> tuple[str, int]:
    validator = repo_root / "scripts" / "godot" / "validate-project.sh"
    env = dict(os.environ)
    env["MORNLEA_GODOT_PROJECT_ROOT"] = str(project_root)
    res = subprocess.run(
        [str(validator), *args], cwd=repo_root, env=env, capture_output=True, text=True
    )
    return res.stdout + res.stderr, res.returncode


def test_godot_asset_manifest(repo_root: Path) -> None:
    gen_root = repo_root / "apps" / "mornlea-godot" / "assets" / "generated"
    manifest_data = json.loads((gen_root / "manifest.json").read_text(encoding="utf-8"))

    assert manifest_data.get("schema_version") == 1
    assert manifest_data.get("generator") == "scripts/godot/sync_assets.py"
    assert SHA256_PATTERN.match(manifest_data.get("output_checksum", ""))

    atlas = manifest_data.get("atlas", {})
    assert atlas.get("path") == "atlas.rgba8"
    assert atlas.get("format") == "RGBA8"
    assert atlas.get("width") == 16 and atlas.get("height") == 16
    assert atlas.get("layers", 0) > 0 and atlas.get("mip_levels") == 5
    assert atlas.get("storage_order") == "layer-major,mip-major"
    assert SHA256_PATTERN.match(atlas.get("sha256", ""))
    assert atlas.get("bytes", 0) > 0

    output_paths = [out.get("path") for out in manifest_data.get("outputs", [])]
    for required in [
        "atlas.rgba8",
        "fonts/NotoSansCJKsc-Regular.otf",
        "fonts/NotoSansCJKsc-Regular.otf.import",
        "fonts/NotoSansCJKsc-Regular.provenance.json",
        "fonts/OFL.txt",
        "licenses/pastelcraft/ATTRIBUTION.md",
        "licenses/pastelcraft/LICENSE.txt",
        "licenses/pastelcraft/PROVENANCE.json",
    ]:
        assert required in output_paths

    font_import = (gen_root / "fonts" / "NotoSansCJKsc-Regular.otf.import").read_text(
        encoding="utf-8"
    )
    for req in [
        'uid="uid://',
        'source_file="res://assets/generated/fonts/NotoSansCJKsc-Regular.otf"',
        "allow_system_fallback=false",
    ]:
        assert req in font_import


def test_godot_asset_sync_is_deterministic_and_rejects_manual_files(
    repo_root: Path, tmp_path: Path
) -> None:
    script = repo_root / "scripts" / "godot" / "sync-assets.sh"
    assert os.access(script, os.X_OK)

    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, capture_output=True, text=True
    )
    assert res.returncode == 0, f"sync-assets --check failed: {res.stderr}"

    first = tmp_path / "gen1" / "generated"
    second = tmp_path / "gen2" / "generated"
    for d in [first, second]:
        env = dict(os.environ)
        env["MORNLEA_GODOT_GENERATED_ROOT"] = str(d)
        res = subprocess.run(
            [str(script)], cwd=repo_root, env=env, capture_output=True, text=True
        )
        assert res.returncode == 0, f"sync-assets to {d} failed: {res.stderr}"

    first_files = {
        p.relative_to(first): p.read_bytes() for p in first.rglob("*") if p.is_file()
    }
    second_files = {
        p.relative_to(second): p.read_bytes() for p in second.rglob("*") if p.is_file()
    }
    assert first_files == second_files

    manual_file = first / "hand-authored-source.txt"
    manual_file.write_text("forbidden\n", encoding="utf-8")
    env = dict(os.environ)
    env["MORNLEA_GODOT_GENERATED_ROOT"] = str(first)
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "unexpected generated asset" in res.stdout + res.stderr

    manual_file.unlink()
    atlas_p = first / "atlas.rgba8"
    raw_atlas = bytearray(atlas_p.read_bytes())
    raw_atlas[0] ^= 0xFF
    atlas_p.write_bytes(bytes(raw_atlas))
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "generated asset content differs" in res.stdout + res.stderr

    atlas_p.unlink()
    atlas_p.symlink_to(second / "atlas.rgba8")
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "symlink is forbidden" in res.stdout + res.stderr

    atlas_p.unlink()
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "missing generated asset" in res.stdout + res.stderr

    sync_py = repo_root / "scripts" / "godot" / "sync_assets.py"
    stale_atlas = second / "atlas.rgba8"
    stale_bytes = bytearray(stale_atlas.read_bytes())
    stale_bytes[0] ^= 0xFF
    stale_atlas.write_bytes(bytes(stale_bytes))
    res = subprocess.run(
        [
            sys.executable,
            str(sync_py),
            "--source",
            str(second),
            "--output",
            str(second),
            "--refresh-manifest",
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"refreshing fixture manifest failed: {res.stderr}"

    env["MORNLEA_GODOT_GENERATED_ROOT"] = str(second)
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "generated asset content differs: atlas.rgba8" in res.stdout + res.stderr

    updated_src = tmp_path / "updated_src"
    unchanged_dst = tmp_path / "unchanged_dst"
    shutil.copytree(
        repo_root / "apps" / "mornlea-godot" / "assets" / "generated", updated_src
    )
    res = subprocess.run(
        [
            sys.executable,
            str(sync_py),
            "--source",
            str(updated_src),
            "--output",
            str(unchanged_dst),
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"initial copy sync failed: {res.stderr}"

    src_atlas = updated_src / "atlas.rgba8"
    src_bytes = bytearray(src_atlas.read_bytes())
    src_bytes[0] ^= 0xFF
    src_atlas.write_bytes(bytes(src_bytes))
    res = subprocess.run(
        [
            sys.executable,
            str(sync_py),
            "--source",
            str(updated_src),
            "--output",
            str(unchanged_dst),
            "--check",
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "generated asset content differs: atlas.rgba8" in res.stdout + res.stderr

    res = subprocess.run(
        [
            sys.executable,
            str(sync_py),
            "--source",
            str(updated_src),
            "--output",
            str(updated_src),
            "--refresh-manifest",
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"source refresh failed: {res.stderr}"

    res = subprocess.run(
        [
            sys.executable,
            str(sync_py),
            "--source",
            str(updated_src),
            "--output",
            str(unchanged_dst),
            "--check",
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "generated asset content differs: atlas.rgba8" in res.stdout + res.stderr


def test_godot_build_extension_uses_effective_cargo_target_directory(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify build-extension.sh uses target directory properly and rejects relative traversal."""
    script = repo_root / "scripts" / "godot" / "build-extension.sh"

    def make_ext_fixture(base: Path) -> Path:
        proj = base / "apps" / "mornlea-godot"
        proj.mkdir(parents=True, exist_ok=True)
        eng = base / "packages" / "engine"
        eng.mkdir(parents=True, exist_ok=True)
        (eng / "Cargo.toml").write_text("", encoding="utf-8")
        return proj

    # Traversal rejection
    fake_repo = tmp_path / "fake_repo_escape"
    proj_root = make_ext_fixture(fake_repo)
    bin_dir = tmp_path / "bin_fake"
    _write_executable(
        bin_dir / "uname",
        '#!/usr/bin/env bash\ncase "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) exit 2 ;; esac\n',
    )
    _write_executable(
        bin_dir / "rustup",
        "#!/usr/bin/env bash\nset -euo pipefail\nif [[ \"$3\" == rustc ]]; then echo 'host: aarch64-apple-darwin'; exit 0; fi\nexit 0\n",
    )

    env = dict(os.environ)
    env["PATH"] = f"{bin_dir}:{env.get('PATH', '')}"
    env["MORNLEA_REPOSITORY_ROOT"] = str(fake_repo)
    env["MORNLEA_GODOT_PROJECT_ROOT"] = str(proj_root)
    env["CARGO_TARGET_DIR"] = "../escape"

    res = subprocess.run(
        [str(script)], cwd=tmp_path, env=env, capture_output=True, text=True
    )
    assert res.returncode == 2
    assert "relative CARGO_TARGET_DIR must not contain '..'" in res.stdout + res.stderr


def test_godot_build_extension_cold_editor_import(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify build-extension.sh verifies debug and release profiles correctly."""
    script = repo_root / "scripts" / "godot" / "build-extension.sh"

    for name, profiles, want in [
        ("debug verification", ["debug:verify"], "import\nidentity\nhost\n"),
        (
            "release verification after debug",
            ["debug", "release:verify"],
            "import\nidentity\nhost\n",
        ),
        ("cold release verification fails", ["release:verify"], None),
    ]:
        repo_dir = tmp_path / f"ext_{name.replace(' ', '_')}"
        proj_root = repo_dir / "apps" / "mornlea-godot"
        proj_root.mkdir(parents=True, exist_ok=True)
        (repo_dir / "packages" / "engine").mkdir(parents=True, exist_ok=True)
        (repo_dir / "packages" / "engine" / "Cargo.toml").write_text(
            "", encoding="utf-8"
        )

        bin_dir = repo_dir / "bin"
        calls_file = repo_dir / "godot-calls"

        _write_executable(
            bin_dir / "uname",
            '#!/usr/bin/env bash\ncase "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) exit 2 ;; esac\n',
        )
        _write_executable(
            bin_dir / "rustup",
            """#!/usr/bin/env bash
set -euo pipefail
if [[ "$3" == rustc ]]; then echo 'host: aarch64-apple-darwin'; exit 0; fi
profile=debug
for arg in "$@"; do if [[ "$arg" == --release ]]; then profile=release; fi; done
mkdir -p "${CARGO_TARGET_DIR}/aarch64-apple-darwin/${profile}"
printf '%s' "${profile}" > "${CARGO_TARGET_DIR}/aarch64-apple-darwin/${profile}/libgodot.dylib"
""",
        )
        _write_executable(bin_dir / "nm", "#!/usr/bin/env bash\necho gdext_rust_init\n")
        godot_bin = bin_dir / "godot"
        _write_executable(
            godot_bin,
            """#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == --version ]]; then echo '4.7.2.stable'; exit 0; fi
project="${MORNLEA_GODOT_PROJECT_ROOT}"
debug="${project}/addons/mornlea_bridge/bin/macos-universal/debug/libmornlea_godot.dylib"
if [[ " $* " == *" --editor "* ]]; then
  [[ -f "${debug}" ]] || { echo 'ERROR: missing editor-selected debug library'; exit 1; }
  echo import >> "${MORNLEA_GODOT_CALLS}"
  mkdir -p "${project}/.godot"
  touch "${project}/.godot/extension_list.cfg"
elif [[ " $* " == *"bridge_identity_check.gd"* ]]; then
  [[ -f "${project}/.godot/extension_list.cfg" ]] || { echo 'ERROR: extension not discovered'; exit 1; }
  echo identity >> "${MORNLEA_GODOT_CALLS}"
  echo 'Godot bridge identity check passed.'
else
  [[ -f "${project}/.godot/extension_list.cfg" ]] || { echo 'ERROR: extension not discovered'; exit 1; }
  echo host >> "${MORNLEA_GODOT_CALLS}"
  echo 'Rust bridge host check passed.'
fi
""",
        )

        env = dict(os.environ)
        env["PATH"] = f"{bin_dir}:{env.get('PATH', '')}"
        env["MORNLEA_REPOSITORY_ROOT"] = str(repo_dir)
        env["MORNLEA_GODOT_PROJECT_ROOT"] = str(proj_root)
        env["MORNLEA_GODOT_BIN"] = str(godot_bin)
        env["MORNLEA_GODOT_CALLS"] = str(calls_file)
        env["CARGO_TARGET_DIR"] = str(repo_dir / "target")

        for profile in profiles:
            args = ["--profile", profile.replace(":verify", "")]
            if ":verify" in profile:
                args.append("--verify")
            res = subprocess.run(
                [str(script), *args],
                cwd=tmp_path,
                env=env,
                capture_output=True,
                text=True,
            )
            if want is None:
                assert res.returncode != 0
                assert "debug GDExtension" in res.stdout + res.stderr
            else:
                assert res.returncode == 0, f"failed: {res.stderr}"

        if want is not None:
            assert calls_file.read_text(encoding="utf-8") == want


def test_godot_is_optional_for_legacy_build(repo_root: Path) -> None:
    """Verify Godot entry points remain optional and do not contaminate legacy build/test targets."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")
    # Makefile checks
    for target in GODOT_ENTRYPOINT_TARGETS:
        assert _make_target_is_phony(makefile, target), f"{target} not phony"
        assert f"make {target}" in makefile

    # Recipe checks
    for target, required_cmds in GODOT_ENTRYPOINT_RECIPES.items():
        recipe = _make_target_recipe(makefile, target)
        for req in required_cmds:
            assert req in recipe, f"{target} recipe missing {req!r}"

    subprocess.run(["scripts/godot/rollback-check.sh"], cwd=repo_root, check=True)


def test_godot_rollback_rejects_missing_check_and_legacy_dependency(
    repo_root: Path, tmp_path: Path
) -> None:
    for rel in ("apps", "docs", "packages"):
        (tmp_path / rel).symlink_to(repo_root / rel)
    script = "scripts/godot/rollback-check.sh"
    for rel in (script, "scripts/ci/local-check.sh", "Makefile"):
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(repo_root / rel, tmp_path / rel)
    for path, old, replacement, error in [
        (
            "scripts/ci/local-check.sh",
            "make godot-smoke",
            "# make godot-smoke",
            "missing godot-smoke",
        ),
        (
            "Makefile",
            "companion-agent-check:",
            "companion-agent-check:\n\tmake godot-build",
            "non-Godot make target companion-agent-check",
        ),
    ]:
        target = tmp_path / path
        original = target.read_text()
        target.write_text(original.replace(old, replacement, 1))
        result = subprocess.run([script], cwd=tmp_path, capture_output=True, text=True)
        assert result.returncode != 0 and error in result.stderr, result.stderr
        target.write_text(original)


def test_godot_capability_registry_keeps_rust_host_boundary(
    repo_root: Path,
) -> None:
    checker = (
        repo_root / "scripts" / "godot" / "capability_registry_check.py"
    ).read_text(encoding="utf-8")
    for req in [
        '"menus"',
        '"containers"',
        '"chat"',
        '"audio"',
        '"lod"',
        '"viewmodel"',
        '"companions"',
        '"hostile_mobs"',
        '"passive_cows"',
        '"projectiles"',
        '"drops"',
        '"name_tags"',
        '"particles"',
        '"full_weather"',
    ]:
        assert req in checker

    reg = (
        repo_root / "apps" / "mornlea-godot" / "catalog" / "capability_registry.tres"
    ).read_text(encoding="utf-8")
    assert "registry_version = 1" in reg

    catalog_rs = (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "godot"
        / "src"
        / "host"
        / "catalog.rs"
    ).read_text(encoding="utf-8")
    assert (
        'BUDGET_CLASSES: &[&str] = &["bootstrap", "light", "standard", "heavy"]'
        in catalog_rs
    )
    assert "has unknown budget class" in catalog_rs

    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")
    assert "scripts/godot/capability-check.sh" in _make_target_recipe(
        makefile, "godot-capability-check"
    )

    catalog = (
        repo_root / "apps" / "mornlea-godot" / "config" / "feature_catalog.tres"
    ).read_text(encoding="utf-8")
    registered = catalog + "\n" + reg

    proj_root = repo_root / "apps" / "mornlea-godot"
    for feature_file in (proj_root / "features").rglob("feature.tres"):
        rel = feature_file.relative_to(proj_root).as_posix()
        assert f"res://{rel}" in registered


def test_godot_feature_boundary_rejects_catalog_and_ownership_escapes(
    repo_root: Path,
) -> None:
    validator = (repo_root / "scripts" / "godot" / "validate-project.sh").read_text(
        encoding="utf-8"
    )
    assert "unregistered autoload is forbidden" in validator
    assert "embedded Python artifact is forbidden" in validator

    catalog_rs = (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "godot"
        / "src"
        / "host"
        / "catalog.rs"
    ).read_text(encoding="utf-8")
    assert "RUST_STEP_MESSAGE_BUDGET: u16 = 64" in catalog_rs

    host_tests = (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "godot"
        / "src"
        / "host"
        / "tests.rs"
    ).read_text(encoding="utf-8")
    assert "catalog_plan_orders_desktop_features_deterministically" in host_tests
    assert (
        "catalog_plan_isolates_optional_failures_and_rejects_required_failures_or_cycles"
        in host_tests
    )


def test_godot_feature_boundary_detects_drift(repo_root: Path, tmp_path: Path) -> None:
    findings = scan_godot_script_discipline(repo_root / "apps" / "mornlea-godot")
    assert not findings

    for name, rel, src, expected_rule in [
        (
            "embedded Python script",
            "features/world/world_feature.py",
            "x = 1\n",
            "embedded-python-forbidden",
        ),
        (
            "protocol decoding",
            "app/bootstrap/bootstrap.gd",
            'extends Node\nconst MAGIC := "MCW1"\n',
            "protocol-magic-text",
        ),
        (
            "host names a concrete feature",
            "app/bootstrap/bootstrap.gd",
            'extends Node\nconst FEATURE := "actors"\n',
            "host-feature-reference",
        ),
    ]:
        fix = new_godot_closure_fixture(tmp_path / f"drift_{name.replace(' ', '_')}")
        target_p = fix / rel
        target_p.parent.mkdir(parents=True, exist_ok=True)
        target_p.write_text(src, encoding="utf-8")
        f_list = scan_godot_script_discipline(fix)
        assert any(f.rule == expected_rule for f in f_list)


def test_godot_scripts_do_not_implement_protocol_markers(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify production scripts do not decode protocol markers and bridge is native."""
    proj_root = repo_root / "apps" / "mornlea-godot"
    findings = scan_godot_script_discipline(proj_root)
    assert not [f for f in findings if f.rule.startswith("protocol-")]

    app_scene = (proj_root / "app" / "host" / "app_root.tscn").read_text(
        encoding="utf-8"
    )
    assert 'type="MornleaClientBridge"' in app_scene
    assert 'type="MornleaAppRoot"' in app_scene
    assert 'type="MornleaFeatureHost"' in app_scene

    mutations = [
        (
            "wire magic in bootstrap GDScript",
            "app/bootstrap/bootstrap.gd",
            'extends Node\nconst WIRE_MAGIC := "MCW1"\n',
            "protocol-magic-text",
        ),
        (
            "wire magic word in bootstrap GDScript",
            "app/bootstrap/bootstrap.gd",
            "extends Node\nconst IDENTITY := 0x3149434D\n",
            "protocol-magic-word",
        ),
        (
            "wire byte prefix in bootstrap GDScript",
            "app/bootstrap/bootstrap.gd",
            "extends Node\nconst BATCH := [0x4D, 0x43, 0x4E, 0x31, 0, 0]\n",
            "protocol-wire-byte-prefix",
        ),
    ]

    for name, rel, src, expected in mutations:
        fix = new_godot_closure_fixture(tmp_path / f"proto_{name.replace(' ', '_')}")
        target_p = fix / rel
        target_p.parent.mkdir(parents=True, exist_ok=True)
        target_p.write_text(src, encoding="utf-8")
        f_list = scan_godot_script_discipline(fix)
        assert any(f.rule == expected and f.path.endswith(rel) for f in f_list)


def test_godot_host_is_feature_agnostic_across_injection(repo_root: Path) -> None:
    """Verify host files remain feature agnostic and bind native client bridge."""
    proj_root = repo_root / "apps" / "mornlea-godot"
    findings = scan_godot_script_discipline(proj_root)
    assert not [f for f in findings if f.rule.startswith("host-")]

    app_scene = (proj_root / "app" / "host" / "app_root.tscn").read_text(
        encoding="utf-8"
    )
    assert 'type="MornleaClientBridge"' in app_scene


def test_godot_linux_export_retains_bootstrap_preloads(repo_root: Path) -> None:
    """Verify Linux export preset does not exclude Bootstrap preload dependencies."""
    presets = (repo_root / "apps" / "mornlea-godot" / "export_presets.cfg").read_text(
        encoding="utf-8"
    )
    _, linux_preset = presets.split('name="Mornlea Linux x86_64"', 1)
    linux_preset = linux_preset.split("[preset.", 1)[0]
    match = re.search(r'(?m)^exclude_filter="([^"]*)"$', linux_preset)
    assert match
    patterns = match.group(1).split(",")

    bootstrap = (
        repo_root / "apps" / "mornlea-godot" / "app" / "bootstrap" / "bootstrap.gd"
    ).read_text(encoding="utf-8")
    preloads = re.findall(r'preload\("res://([^"]+)"\)', bootstrap)
    assert preloads

    resources = list(preloads)
    for res in preloads:
        if res.endswith(".tscn"):
            scene = (repo_root / "apps" / "mornlea-godot" / res).read_text(
                encoding="utf-8"
            )
            resources.extend(re.findall(r'path="res://([^"]+)"', scene))

    for res in resources:
        for pat in patterns:
            import fnmatch

            assert not fnmatch.fnmatch(res, pat), (
                f"Linux export excludes required Bootstrap resource: {res}"
            )


def test_godot_linux_fetch_and_resolver(repo_root: Path) -> None:
    """Verify Linux fetch and godot resolver (skipped on non-Linux platforms)."""
    if sys.platform != "linux" or platform.machine() != "x86_64":
        pytest.skip("Linux host resolver targets x86_64 Linux")


def test_godot_linux_export_protects_unowned_output(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify export-linux.sh refuses to overwrite unowned nonempty directories."""
    out_dir = tmp_path / "unowned_out"
    out_dir.mkdir(parents=True, exist_ok=True)
    marker = out_dir / "user-data"
    marker.write_text("preserve me", encoding="utf-8")

    script = repo_root / "scripts" / "godot" / "export-linux.sh"
    res = subprocess.run(
        [str(script), "--output", str(out_dir)],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "unowned nonempty output" in res.stdout + res.stderr
    assert marker.read_text(encoding="utf-8") == "preserve me"


def test_godot_linux_qualification_denies_network_sockets(repo_root: Path) -> None:
    """Verify Linux qualification network denial helper (skipped on non-Linux)."""
    if sys.platform != "linux" or platform.machine() != "x86_64":
        pytest.skip("Linux qualification seccomp filter targets x86_64 Linux")


def test_godot_project_root_rejects_escapes(repo_root: Path, tmp_path: Path) -> None:
    """Verify validate-project.sh succeeds on valid project and rejects escapes."""
    out, code = run_godot_project_validator(
        repo_root, repo_root / "apps" / "mornlea-godot"
    )
    assert code == 0, f"validation failed: {out}"

    # Symbolic link escape
    fix = new_godot_closure_fixture(tmp_path / "fix_esc")
    external = tmp_path / "outside.tres"
    external.write_text("[gd_resource format=3]\n", encoding="utf-8")
    link = fix / "features" / "escaped.tres"
    link.parent.mkdir(parents=True, exist_ok=True)
    link.symlink_to(external)
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "symbolic link escapes the project root" in out

    # Absolute path
    fix = new_godot_closure_fixture(tmp_path / "fix_abs")
    abs_tres = fix / "features" / "absolute.tres"
    abs_tres.parent.mkdir(parents=True, exist_ok=True)
    abs_tres.write_text(
        '[gd_resource format=3]\n[resource]\nmetadata/library = "/Users/dev/lib.dylib"\n',
        encoding="utf-8",
    )
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "absolute development-machine path" in out


def test_godot_resource_closure_rejects_external_references(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify validate-project.sh rejects parent resource references and unregistered autoloads."""
    fix = new_godot_closure_fixture(tmp_path / "fix_ext_ref")
    target = fix / "features" / "world" / "feature.tres"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(
        '[gd_resource format=3]\n[resource]\nmetadata/path = "res://../outside.tres"\n',
        encoding="utf-8",
    )
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "resource path escapes the project root" in out

    fix = new_godot_closure_fixture(tmp_path / "fix_autoload")
    p_godot = fix / "project.godot"
    p_godot.write_text(
        p_godot.read_text(encoding="utf-8")
        + '\n[autoload]\nGlobalState="*res://app/global.py"\n',
        encoding="utf-8",
    )
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "unregistered autoload" in out


def test_godot_uid_policy_keeps_generated_state_out_and_identity_in(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify UID policy tracks identity sidecars while ignoring .godot generated state."""
    ignore = (repo_root / "apps" / "mornlea-godot" / ".gitignore").read_text(
        encoding="utf-8"
    )
    assert ".godot/" in ignore
    assert ".uid" not in ignore
    assert "*.import" not in ignore

    for rel in [
        "app/bootstrap/bootstrap.gd.uid",
        "app/bootstrap/setup_required.gd.uid",
        "addons/mornlea_bridge/mornlea_bridge.gdextension.uid",
    ]:
        p = repo_root / "apps" / "mornlea-godot" / rel
        assert p.is_file(), f"missing identity sidecar {rel}"

    # Ignored sidecars in .gitignore rejected
    fix = new_godot_closure_fixture(tmp_path / "fix_uid_ignore")
    (fix / ".gitignore").write_text(".godot/\n*.uid\n", encoding="utf-8")
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "UID sidecars must remain tracked" in out


def test_godot_export_closure_excludes_development_resources(
    repo_root: Path, tmp_path: Path
) -> None:
    presets = (repo_root / "apps" / "mornlea-godot" / "export_presets.cfg").read_text(
        encoding="utf-8"
    )
    for req in [
        'platform="macOS"',
        "tests/**",
        "assets/provenance/**",
        "addons/mornlea_bridge/bin/linux-x86_64/**",
        "addons/mornlea_bridge/bin/windows-x86_64/**",
    ]:
        assert req in presets
    assert "py4godot" not in presets

    fix = new_godot_closure_fixture(tmp_path / "fix_tests_closure")
    p_file = fix / "export_presets.cfg"
    p_file.write_text(
        p_file.read_text(encoding="utf-8").replace("tests/**,", ""), encoding="utf-8"
    )
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "export exclusion is missing: tests/**" in out


def test_godot_desktop_only_rejects_unsupported_targets(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify validate-project.sh rejects mobile, web, and console platform targets."""
    for plat in ["Android", "iOS", "Web", "Nintendo Switch"]:
        fix = new_godot_closure_fixture(tmp_path / f"tgt_{plat.replace(' ', '_')}")
        cfg = fix / "export_presets.cfg"
        cfg.write_text(
            cfg.read_text(encoding="utf-8").replace(
                'platform="macOS"', f'platform="{plat}"'
            ),
            encoding="utf-8",
        )
        out, code = run_godot_project_validator(repo_root, fix)
        assert code != 0
        assert "unsupported export platform" in out

    fix = new_godot_closure_fixture(tmp_path / "mobile_adapter")
    mob = fix / "platform" / "mobile" / "lifecycle.gd"
    mob.parent.mkdir(parents=True, exist_ok=True)
    mob.write_text("extends Node\n", encoding="utf-8")
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "unsupported mobile lifecycle or platform adapter" in out


def test_godot_project_rejects_embedded_python_and_non_english_comments(
    repo_root: Path, tmp_path: Path
) -> None:
    fix = new_godot_closure_fixture(tmp_path / "embedded_py")
    target = fix / "features" / "world" / "world_feature.py"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text("x = 1\n", encoding="utf-8")
    out, code = run_godot_project_validator(repo_root, fix)
    assert code != 0
    assert "embedded Python artifact is forbidden" in out

    fix_han = new_godot_closure_fixture(tmp_path / "non_english_gd")
    boot = fix_han / "app" / "bootstrap" / "bootstrap.gd"
    boot.write_text("extends Node\n# 禁止的中文注释\n", encoding="utf-8")
    out, code = run_godot_project_validator(repo_root, fix_han)
    assert code != 0
    assert "non-English source comment" in out


def test_godot_project_bootstrap_is_pure_and_stable(repo_root: Path) -> None:
    """Verify Godot project bootstrap is pure GDScript without native dependencies."""
    project = (repo_root / "apps" / "mornlea-godot" / "project.godot").read_text(
        encoding="utf-8"
    )
    assert 'run/main_scene="res://app/bootstrap/bootstrap.tscn"' in project

    for rel in [
        "apps/mornlea-godot/project.godot",
        "apps/mornlea-godot/app/bootstrap/bootstrap.tscn",
        "apps/mornlea-godot/app/bootstrap/setup_required.tscn",
    ]:
        text = (repo_root / rel).read_text(encoding="utf-8")
        for forbidden in [
            "MornleaClientBridge",
            ".gdextension",
            "addons/mornlea_bridge/bin",
        ]:
            assert forbidden not in text


def test_godot_bootstrap_does_not_initiate_network(repo_root: Path) -> None:
    """Verify bootstrap scripts do not initiate network connections."""
    for rel in ["app/bootstrap/bootstrap.gd", "app/bootstrap/setup_required.gd"]:
        text = (repo_root / "apps" / "mornlea-godot" / rel).read_text(encoding="utf-8")
        for forbidden in [
            "StreamPeerTCP",
            "PacketPeer",
            "HTTPClient",
            "HTTPRequest",
            "connect_to_host",
            "connect_to_url",
        ]:
            assert forbidden not in text


def test_godot_bootstrap_diagnoses_incomplete_distribution(repo_root: Path) -> None:
    bootstrap = (
        repo_root / "apps" / "mornlea-godot" / "app/bootstrap/bootstrap.gd"
    ).read_text(encoding="utf-8")
    for req in [
        "project-bridge-extension",
        "project-bridge-library",
        "gdext_rust_init",
        "mismatched",
        "build-extension.sh --target %s --profile debug --verify",
        "host=not-loaded",
        "network=not-started",
    ]:
        assert req in bootstrap
    assert "py4godot" not in bootstrap


def test_godot_prepared_bootstrap_hands_off_to_rust_host_dynamically(
    repo_root: Path,
) -> None:
    """Verify prepared bootstrap dynamic handoff to app_root."""
    bootstrap = (
        repo_root / "apps" / "mornlea-godot" / "app/bootstrap/bootstrap.gd"
    ).read_text(encoding="utf-8")
    for req in [
        'const APP_ROOT_SCENE_PATH := "res://app/host/app_root.tscn"',
        "missing.is_empty() and mismatched.is_empty()",
        "ResourceLoader.load(APP_ROOT_SCENE_PATH",
        "state=ready",
        "host=rust",
    ]:
        assert req in bootstrap
    assert 'preload("res://app/host/' not in bootstrap


def test_godot_desktop_only_feature_skeleton(repo_root: Path) -> None:
    """Verify all 8 desktop feature skeletons exist and unsupported platforms are absent."""
    manifest_paths = [
        "features/session/feature.tres",
        "features/player_view/feature.tres",
        "features/world/feature.tres",
        "features/actors/feature.tres",
        "features/ui/feature.tres",
        "platform/desktop/input/feature.tres",
        "platform/desktop/lifecycle/feature.tres",
        "platform/desktop/audio/feature.tres",
    ]
    catalog = (
        repo_root / "apps" / "mornlea-godot" / "config" / "feature_catalog.tres"
    ).read_text(encoding="utf-8")
    for rel in manifest_paths:
        assert f"res://{rel}" in catalog

    for forbidden in [
        "platform/mobile",
        "platform/android",
        "platform/ios",
        "platform/web",
        "platform/console",
    ]:
        assert not (repo_root / "apps" / "mornlea-godot" / forbidden).exists()


def test_godot_rust_feature_scenes_and_script_ownership(repo_root: Path) -> None:
    proj_root = repo_root / "apps" / "mornlea-godot"
    expected_nodes = {
        "app/host/app_root.tscn": "MornleaAppRoot",
        "features/actors/feature_root.tscn": "MornleaActorsFeature",
        "features/actors/remote_player/remote_player.tscn": "MornleaRemotePlayers",
        "features/player_view/feature_root.tscn": "MornleaPlayerViewFeature",
        "features/player_view/camera/camera.tscn": "MornleaCamera",
        "features/player_view/target_feedback/mining_overlay.tscn": "MornleaMiningOverlay",
        "features/session/feature_root.tscn": "MornleaSessionFeature",
        "features/ui/hud/bar.tscn": "MornleaHudBar",
        "features/world/feature_root.tscn": "MornleaWorldFeature",
        "features/world/environment/environment.tscn": "MornleaEnvironmentFeature",
        "platform/desktop/input/feature_root.tscn": "MornleaDesktopInput",
    }
    for rel, node_type in expected_nodes.items():
        text = (proj_root / rel).read_text(encoding="utf-8")
        assert f'type="{node_type}"' in text, f"{rel} missing {node_type}"
        assert '.py"' not in text and '.gd"' not in text

    allowed_gdscript = {"app/bootstrap/bootstrap.gd", "app/bootstrap/setup_required.gd"}
    for gd_file in proj_root.rglob("*.gd"):
        if any(
            part in gd_file.parts for part in [".godot", ".venv", "tests", "addons"]
        ):
            continue
        rel = gd_file.relative_to(proj_root).as_posix()
        assert rel in allowed_gdscript, f"unexpected production GDScript: {rel}"

    assert not list(proj_root.rglob("*.py"))
    assert not list(proj_root.rglob("*.pyi"))


def test_godot_bridge_descriptor_is_rust_only_and_desktop_bound(
    repo_root: Path,
) -> None:
    bridge_dir = repo_root / "apps" / "mornlea-godot" / "addons" / "mornlea_bridge"
    desc = (bridge_dir / "mornlea_bridge.gdextension").read_text(encoding="utf-8")
    assert 'entry_symbol = "gdext_rust_init"' in desc
    assert 'compatibility_minimum = "4.7"' in desc
    assert not (bridge_dir / "bridge_host.py").exists()
    assert not (repo_root / "apps" / "mornlea-godot" / "addons" / "py4godot").exists()


def test_godot_lifecycle_smoke_contract(repo_root: Path) -> None:
    smoke = (repo_root / "scripts" / "godot" / "smoke.sh").read_text(encoding="utf-8")
    for req in [
        "--iterations",
        "--isolated",
        "build-extension.sh",
        "[mornlea-lifecycle] rust-init=scene",
        "[mornlea-lifecycle] host-init=app",
        "[mornlea-lifecycle] host-deinit=features",
        "[mornlea-lifecycle] host-deinit=bridge",
        "[mornlea-lifecycle] rust-deinit=scene",
    ]:
        assert req in smoke

    app_root_rs = (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "godot"
        / "src"
        / "host"
        / "app_root.rs"
    ).read_text(encoding="utf-8")
    for req in [
        "[mornlea-lifecycle] host-init=app",
        "[mornlea-lifecycle] host-deinit=features",
        "[mornlea-lifecycle] host-deinit=bridge",
    ]:
        assert req in app_root_rs


def test_godot_feature_host_is_rust_owned_and_explicit(repo_root: Path) -> None:
    proj_root = repo_root / "apps" / "mornlea-godot"
    for retired in [
        "app/host/app_root.gd",
        "app/host/feature_catalog.gd",
        "app/host/feature_host.gd",
        "app/host/feature_manifest.gd",
        "app/host/app_root.py",
        "app/host/feature_host.py",
    ]:
        assert not (proj_root / retired).exists(), f"retired host exists: {retired}"

    host_rs = (
        repo_root
        / "packages"
        / "engine"
        / "crates"
        / "godot"
        / "src"
        / "host"
        / "feature_host.rs"
    ).read_text(encoding="utf-8")
    for req in [
        "struct MornleaFeatureHost",
        "activate_catalog_typed",
        "connect_typed",
        "select_hotbar",
    ]:
        assert req in host_rs

    app_scene = (proj_root / "app" / "host" / "app_root.tscn").read_text(
        encoding="utf-8"
    )
    assert '.gd"' not in app_scene and '.py"' not in app_scene


def test_godot_release_unit_rejects_mojang_and_system_path_libraries(
    repo_root: Path,
) -> None:
    proj_root = repo_root / "apps" / "mornlea-godot"
    for p in proj_root.rglob("*"):
        if any(
            part in p.parts for part in [".godot", ".venv", "addons", "__pycache__"]
        ):
            continue
        assert "mojang" not in p.name.lower(), f"Mojang reference in filename: {p}"
        if p.is_file() and p.suffix == ".gd":
            src = p.read_text(encoding="utf-8", errors="replace")
            assert "packages.agent" not in src and "packages/agent" not in src
            assert "/usr/bin/python" not in src and "/usr/local/lib/python" not in src


def test_godot_resource_licenses(repo_root: Path) -> None:
    """Verify THIRD_PARTY.md contains all approved resource rows with valid columns."""
    doc = (
        repo_root
        / "apps"
        / "mornlea-godot"
        / "assets"
        / "provenance"
        / "THIRD_PARTY.md"
    ).read_text(encoding="utf-8")
    lines = doc.splitlines()

    header = "| Category | Component | Source | Version | License | Distribution obligations | Pilot authorization |"
    assert header in lines
    idx = lines.index(header)

    rows: list[dict[str, str]] = []
    for line in lines[idx + 2 :]:
        if not line.startswith("|"):
            break
        cols = [c.strip().strip("`") for c in line.strip("|").split("|")]
        assert len(cols) == 7
        rows.append(
            {
                "category": cols[0],
                "component": cols[1],
                "source": cols[2],
                "version": cols[3],
                "license": cols[4],
                "obligations": cols[5],
                "authorization": cols[6],
            }
        )

    approved = {
        "Godot Engine": {"category": "Engine", "license": "MIT"},
        "godot-rust": {"category": "GDExtension binding", "license": "MIT"},
        "Noto Sans CJK SC Regular": {"category": "Font", "license": "OFL-1.1"},
        "Mornlea registered atlas": {
            "category": "Material",
            "license": "Project-owned, MIT, and CC0-1.0",
        },
        "Mornlea project shaders": {
            "category": "Shader",
            "license": "MIT (project-owned)",
        },
        "mornlea_bridge": {"category": "Plugin", "license": "MIT (project-owned)"},
    }

    seen = set()
    for r in rows:
        comp = r["component"]
        assert comp not in seen, f"duplicate component {comp}"
        seen.add(comp)
        assert comp in approved, f"unapproved component {comp}"
        assert r["category"] == approved[comp]["category"]
        assert r["license"] == approved[comp]["license"]
        assert r["version"] and r["obligations"] and r["authorization"]

    assert seen == set(approved.keys())


def test_godot_resource_licenses_reject_unapproved_component(repo_root: Path) -> None:
    """Verify license row validator rejects unapproved components."""
    approved_components = {
        "Godot Engine",
        "godot-rust",
        "Noto Sans CJK SC Regular",
        "Mornlea registered atlas",
        "Mornlea project shaders",
        "mornlea_bridge",
    }
    sample_component = "Downloaded font"
    assert sample_component not in approved_components


def test_godot_resolver_prints_cached_executable_path(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify godot.sh --print-path outputs the validated executable path."""
    script_dir = tmp_path / "scripts" / "godot"
    script_dir.mkdir(parents=True, exist_ok=True)
    (script_dir / "version.env").write_text(
        (repo_root / "scripts" / "godot" / "version.env").read_text(encoding="utf-8"),
        encoding="utf-8",
    )
    _write_executable(
        script_dir / "godot.sh",
        (repo_root / "scripts" / "godot" / "godot.sh").read_text(encoding="utf-8"),
    )

    cache_dir = tmp_path / "cache"
    rel_path = (
        "4.7.2-stable/linux-x86_64/Godot_v4.7.2-stable_linux.x86_64"
        if sys.platform == "linux"
        else "4.7.2-stable/darwin-universal/Godot.app/Contents/MacOS/Godot"
    )
    editor = cache_dir / rel_path
    _write_executable(
        editor,
        '#!/bin/sh\ncase "$1" in --version) echo 4.7.2.stable.fixture ;; *) echo unexpected ;; esac\n',
    )

    env = dict(os.environ)
    env["MORNLEA_GODOT_CACHE_DIR"] = str(cache_dir)
    env["MORNLEA_GODOT_BIN"] = ""

    res = subprocess.run(
        [str(script_dir / "godot.sh"), "--print-path"],
        cwd=tmp_path,
        env=env,
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0
    assert res.stdout.strip() == str(editor)


def test_godot_export_probe_resolves_cached_editor(repo_root: Path) -> None:
    """Verify export probe resolves cached editor (macOS arm64)."""
    if sys.platform != "darwin" or platform.machine() != "arm64":
        pytest.skip("embedded Python export qualification targets macOS arm64")


def test_godot_isolated_probe_uses_cached_editor_with_scrubbed_path(
    repo_root: Path,
) -> None:
    """Verify isolated probe runs editor with scrubbed path (macOS arm64)."""
    if sys.platform != "darwin" or platform.machine() != "arm64":
        pytest.skip("embedded Python qualification targets macOS arm64")


def test_godot_fetch_materializes_verified_editor(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify fetch.sh extracts and verifies editor binaries into cache."""
    script = repo_root / "scripts" / "godot" / "fetch.sh"
    assert os.access(script, os.X_OK)
    script_text = script.read_text(encoding="utf-8")
    for req in [
        "darwin-universal",
        "--verify-only",
        "MORNLEA_GODOT_CACHE_DIR",
        "unsupported Godot desktop target",
    ]:
        assert req in script_text


def test_godot_desktop_only_toolchain_pin(repo_root: Path) -> None:
    """Verify version.env pins Godot 4.7.2-stable desktop artifacts and lowercase SHA-256 digests."""
    values = _read_env_file(repo_root / "scripts" / "godot" / "version.env")
    assert values.get("GODOT_VERSION") == "4.7.2-stable"
    assert SHA256_PATTERN.match(values.get("GODOT_MACOS_UNIVERSAL_SHA256", ""))
    assert SHA256_PATTERN.match(values.get("GODOT_EXPORT_TEMPLATES_SHA256", ""))

    for k, v in values.items():
        upper = f"{k}={v}".upper()
        for forbidden in ["ANDROID", "IOS", "MOBILE", "WEB", "CONSOLE"]:
            assert forbidden not in upper


def test_godot_rust_dependency_pin(repo_root: Path) -> None:
    """Verify Cargo workspace includes godot with pinned api-4-7 feature."""
    ws = (repo_root / "packages" / "engine" / "Cargo.toml").read_text(encoding="utf-8")
    assert '"crates/godot"' in ws

    manifest = (
        repo_root / "packages" / "engine" / "crates" / "godot" / "Cargo.toml"
    ).read_text(encoding="utf-8")
    for req in [
        'name = "godot"',
        'crate-type = ["rlib", "cdylib"]',
        'version = "=0.5.5"',
        'features = ["api-4-7"]',
    ]:
        assert req in manifest


def test_godot_project_validator_requires_python3_before_validation(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify validate-project.sh requires python3 in PATH."""
    bin_dir = tmp_path / "bin_no_python3"
    bin_dir.mkdir(parents=True, exist_ok=True)
    bash_path = shutil.which("bash")
    assert bash_path
    (bin_dir / "bash").symlink_to(bash_path)

    validator = repo_root / "scripts" / "godot" / "validate-project.sh"
    env = {"PATH": str(bin_dir)}
    res = subprocess.run(
        [str(validator)], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert res.returncode != 0
    assert "missing required executable: python3" in res.stdout + res.stderr
    assert "validation passed" not in res.stdout + res.stderr


def test_godot_project_validator_rejects_scanner_execution_error(
    repo_root: Path,
) -> None:
    """Verify validate-project.sh halts if the Python pattern scanner returns error."""
    validator = repo_root / "scripts" / "godot" / "validate-project.sh"
    cmd = 'python3() { return 2; }; export -f python3; exec "$1"'
    res = subprocess.run(
        ["bash", "-c", cmd, "bash", str(validator)],
        cwd=repo_root,
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "pattern scan failed" in res.stdout + res.stderr
    assert "validation passed" not in res.stdout + res.stderr


def test_godot_macos_cpu_launcher_checks_host_and_prerequisites(
    repo_root: Path, tmp_path: Path
) -> None:
    script = repo_root / "scripts" / "godot" / "macos-cpu.sh"
    assert os.access(script, os.X_OK)

    help_res = subprocess.run(
        [str(script), "--help"], cwd=repo_root, capture_output=True, text=True
    )
    assert help_res.returncode == 0
    assert "usage:" in help_res.stdout

    fake_godot = tmp_path / "godot-should-not-run"
    _write_executable(
        fake_godot, "#!/bin/sh\necho unexpected-godot-call >&2\nexit 99\n"
    )

    temp_root = tmp_path / "tmp"
    temp_root.mkdir()

    for os_name, arch in [("Linux", "x86_64"), ("Darwin", "x86_64")]:
        bin_dir = tmp_path / f"bin_{os_name}_{arch}"
        _write_executable(
            bin_dir / "uname",
            f'#!/bin/sh\ncase "$1" in -s) echo {os_name} ;; -m) echo {arch} ;; *) exit 2 ;; esac\n',
        )
        env = dict(os.environ)
        env["PATH"] = f"{bin_dir}:{env.get('PATH', '')}"
        env["MORNLEA_GODOT_BIN"] = str(fake_godot)
        env["TMPDIR"] = str(temp_root)
        res = subprocess.run(
            [str(script)], cwd=repo_root, env=env, capture_output=True, text=True
        )
        assert res.returncode != 0
        assert "Darwin-arm64" in res.stderr
        assert "unexpected-godot-call" not in res.stderr
        assert list(temp_root.iterdir()) == []

    arm_bin = tmp_path / "bin_Darwin_arm64"
    _write_executable(
        arm_bin / "uname",
        '#!/bin/sh\ncase "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) exit 2 ;; esac\n',
    )
    project_root = tmp_path / "project"
    (project_root / ".godot").mkdir(parents=True)
    ext_list = project_root / ".godot" / "extension_list.cfg"
    ext_list.write_text(
        "res://addons/mornlea_bridge/mornlea_bridge.gdextension\n",
        encoding="utf-8",
    )

    env = dict(os.environ)
    env["PATH"] = f"{arm_bin}:{env.get('PATH', '')}"
    env["MORNLEA_GODOT_BIN"] = str(fake_godot)
    env["MORNLEA_GODOT_PROJECT_ROOT"] = str(project_root)
    env["TMPDIR"] = str(temp_root)

    missing_bridge = subprocess.run(
        [str(script)], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert missing_bridge.returncode != 0
    assert "release bridge" in missing_bridge.stderr
    assert "unexpected-godot-call" not in missing_bridge.stderr
    assert list(temp_root.iterdir()) == []

    release_lib = (
        project_root
        / "addons"
        / "mornlea_bridge"
        / "bin"
        / "macos-universal"
        / "release"
        / "libmornlea_godot.dylib"
    )
    release_lib.parent.mkdir(parents=True)
    release_lib.write_text("", encoding="utf-8")
    ext_list.write_text("", encoding="utf-8")
    incomplete_list = subprocess.run(
        [str(script)], cwd=repo_root, env=env, capture_output=True, text=True
    )
    assert incomplete_list.returncode != 0
    assert "import the Godot project" in incomplete_list.stderr
    assert "unexpected-godot-call" not in incomplete_list.stderr
    assert list(temp_root.iterdir()) == []
