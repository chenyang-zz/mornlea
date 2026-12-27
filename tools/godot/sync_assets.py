#!/usr/bin/env python3
"""Verify and materialize deterministic Godot generated assets without legacy Go."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
GENERATOR = "tools/godot/sync_assets.py"
MANIFEST_NAME = "manifest.json"

ATLAS_PATH = "atlas.rgba8"
ATLAS_FORMAT = "RGBA8"
ATLAS_LAYER_SIZE = 16
ATLAS_MIP_LEVELS = 5
ATLAS_STORAGE_ORDER = "layer-major,mip-major"
ATLAS_LAYER_BYTES = (16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1) * 4
MIN_ATLAS_LAYERS = 79

REQUIRED_OUTPUTS = (
    ATLAS_PATH,
    "fonts/NotoSansCJKsc-Regular.otf",
    "fonts/NotoSansCJKsc-Regular.otf.import",
    "fonts/NotoSansCJKsc-Regular.provenance.json",
    "fonts/OFL.txt",
    "licenses/pastelcraft/ATTRIBUTION.md",
    "licenses/pastelcraft/LICENSE.txt",
    "licenses/pastelcraft/PROVENANCE.json",
)

FONT_IMPORT_PATH = "fonts/NotoSansCJKsc-Regular.otf.import"
FONT_IMPORT_REQUIRED = (
    'uid="uid://',
    'source_file="res://assets/generated/fonts/NotoSansCJKsc-Regular.otf"',
    "allow_system_fallback=false",
)


class AssetSyncError(RuntimeError):
    """Raised when generated Godot assets fail integrity or contract checks."""


def _sha256_file(path: Path) -> tuple[str, int]:
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as handle:
        while chunk := handle.read(65_536):
            digest.update(chunk)
            size += len(chunk)
    return digest.hexdigest(), size


def _collect_asset_files(root: Path) -> list[str]:
    if root.is_symlink():
        raise AssetSyncError(f"generated asset symlink is forbidden: {root}")
    if not root.exists():
        raise AssetSyncError(f"generated asset directory is missing: {root}")
    if not root.is_dir():
        raise AssetSyncError(f"generated asset root must be a directory: {root}")

    files: list[str] = []
    for current, dirnames, filenames in os.walk(root, followlinks=False):
        current_path = Path(current)
        dirnames.sort()
        filenames.sort()
        for name in dirnames:
            candidate = current_path / name
            if candidate.is_symlink():
                rel = candidate.relative_to(root).as_posix()
                raise AssetSyncError(f"generated asset symlink is forbidden: {rel}")
        for name in filenames:
            candidate = current_path / name
            rel = candidate.relative_to(root).as_posix()
            if candidate.is_symlink():
                raise AssetSyncError(f"generated asset symlink is forbidden: {rel}")
            if rel == MANIFEST_NAME:
                continue
            files.append(rel)
    return sorted(files)


def _output_checksum(outputs: list[dict[str, Any]]) -> str:
    digest = hashlib.sha256()
    for entry in outputs:
        line = f"{entry['path']}\0{entry['sha256']}\0{entry['bytes']}\n"
        digest.update(line.encode("utf-8"))
    return digest.hexdigest()


def _validate_font_import(root: Path) -> None:
    import_path = root / FONT_IMPORT_PATH
    if not import_path.is_file():
        raise AssetSyncError(f"missing generated asset: {FONT_IMPORT_PATH}")
    text = import_path.read_text(encoding="utf-8")
    for required in FONT_IMPORT_REQUIRED:
        if required not in text:
            raise AssetSyncError(
                f"font import sidecar missing required marker {required!r}"
            )


def _atlas_record(sha: str, size: int) -> dict[str, Any]:
    if size <= 0 or size % ATLAS_LAYER_BYTES != 0:
        raise AssetSyncError(
            f"atlas byte length {size} is not a positive multiple of {ATLAS_LAYER_BYTES}"
        )
    layers = size // ATLAS_LAYER_BYTES
    if layers < MIN_ATLAS_LAYERS:
        raise AssetSyncError(
            f"atlas has {layers} layers, need at least {MIN_ATLAS_LAYERS}"
        )
    return {
        "path": ATLAS_PATH,
        "format": ATLAS_FORMAT,
        "width": ATLAS_LAYER_SIZE,
        "height": ATLAS_LAYER_SIZE,
        "layers": layers,
        "mip_levels": ATLAS_MIP_LEVELS,
        "storage_order": ATLAS_STORAGE_ORDER,
        "sha256": sha,
        "bytes": size,
    }


def build_manifest(root: Path) -> dict[str, Any]:
    files = _collect_asset_files(root)
    missing = [path for path in REQUIRED_OUTPUTS if path not in files]
    if missing:
        raise AssetSyncError(f"missing generated asset: {missing[0]}")

    outputs: list[dict[str, Any]] = []
    atlas_digest: tuple[str, int] | None = None
    for rel in files:
        sha, size = _sha256_file(root / rel)
        outputs.append({"path": rel, "sha256": sha, "bytes": size})
        if rel == ATLAS_PATH:
            atlas_digest = (sha, size)

    _validate_font_import(root)
    assert atlas_digest is not None
    atlas = _atlas_record(*atlas_digest)
    return {
        "schema_version": SCHEMA_VERSION,
        "generator": GENERATOR,
        "output_checksum": _output_checksum(outputs),
        "atlas": atlas,
        "outputs": outputs,
    }


def render_manifest(manifest: dict[str, Any]) -> bytes:
    return (json.dumps(manifest, indent=2) + "\n").encode("utf-8")


def verify_directory(root: Path) -> tuple[dict[str, Any], bytes]:
    actual_files = _collect_asset_files(root)
    manifest_path = root / MANIFEST_NAME
    if manifest_path.is_symlink() or not manifest_path.is_file():
        raise AssetSyncError(f"missing generated asset: {MANIFEST_NAME}")

    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise AssetSyncError(f"invalid asset manifest: {exc}") from exc

    if not isinstance(manifest, dict):
        raise AssetSyncError("invalid asset manifest: expected JSON object")
    if (
        type(manifest.get("schema_version")) is not int
        or manifest.get("schema_version") != SCHEMA_VERSION
    ):
        raise AssetSyncError(
            f"unsupported manifest schema_version: {manifest.get('schema_version')!r}"
        )
    if manifest.get("generator") != GENERATOR:
        raise AssetSyncError(
            f"unexpected manifest generator: {manifest.get('generator')!r}"
        )

    outputs = manifest.get("outputs")
    if not isinstance(outputs, list) or not outputs:
        raise AssetSyncError("manifest outputs must be a non-empty list")

    declared: dict[str, tuple[str, int]] = {}
    ordered_outputs: list[dict[str, Any]] = []
    for item in outputs:
        if not isinstance(item, dict):
            raise AssetSyncError("manifest output entry must be an object")
        rel = item.get("path")
        sha = item.get("sha256")
        size = item.get("bytes")
        if (
            not isinstance(rel, str)
            or not rel
            or rel in declared
            or not isinstance(sha, str)
            or len(sha) != 64
            or type(size) is not int
            or size < 0
        ):
            raise AssetSyncError(f"malformed manifest output entry: {item!r}")
        declared[rel] = (sha, size)
        ordered_outputs.append({"path": rel, "sha256": sha, "bytes": size})

    if [item["path"] for item in ordered_outputs] != sorted(declared):
        raise AssetSyncError("manifest outputs are not sorted by path")
    for required in REQUIRED_OUTPUTS:
        if required not in declared:
            raise AssetSyncError(f"missing generated asset: {required}")

    actual_set = set(actual_files)
    declared_set = set(declared)
    extra = sorted(actual_set - declared_set)
    if extra:
        raise AssetSyncError(f"unexpected generated asset: {extra[0]}")
    missing = sorted(declared_set - actual_set)
    if missing:
        raise AssetSyncError(f"missing generated asset: {missing[0]}")

    for rel, (expected_sha, expected_size) in declared.items():
        actual_sha, actual_size = _sha256_file(root / rel)
        if actual_sha != expected_sha or actual_size != expected_size:
            raise AssetSyncError(f"generated asset content differs: {rel}")

    if manifest.get("output_checksum") != _output_checksum(ordered_outputs):
        raise AssetSyncError(
            "generated asset content differs: manifest output_checksum"
        )

    expected_atlas = _atlas_record(*declared[ATLAS_PATH])
    if manifest.get("atlas") != expected_atlas:
        raise AssetSyncError("generated asset content differs: manifest atlas metadata")

    _validate_font_import(root)

    canonical = render_manifest(manifest)
    if manifest_path.read_bytes() != canonical:
        raise AssetSyncError(f"generated asset content differs: {MANIFEST_NAME}")
    return manifest, canonical


def check_directory(source_root: Path, output_root: Path) -> None:
    source_manifest, source_bytes = verify_directory(source_root)
    if output_root.is_symlink():
        raise AssetSyncError(f"generated asset symlink is forbidden: {output_root}")
    if output_root.exists() and output_root.resolve() == source_root.resolve():
        return

    output_manifest, output_bytes = verify_directory(output_root)
    if output_bytes == source_bytes:
        return

    source_entries = {
        item["path"]: (item["sha256"], item["bytes"])
        for item in source_manifest["outputs"]
    }
    output_entries = {
        item["path"]: (item["sha256"], item["bytes"])
        for item in output_manifest["outputs"]
    }
    extra = sorted(set(output_entries) - set(source_entries))
    if extra:
        raise AssetSyncError(f"unexpected generated asset: {extra[0]}")
    missing = sorted(set(source_entries) - set(output_entries))
    if missing:
        raise AssetSyncError(f"missing generated asset: {missing[0]}")
    for rel, expected in source_entries.items():
        if output_entries[rel] != expected:
            raise AssetSyncError(f"generated asset content differs: {rel}")
    raise AssetSyncError(f"generated asset content differs: {MANIFEST_NAME}")


def sync_directory(
    source_root: Path, output_root: Path, *, refresh_manifest: bool
) -> None:
    if refresh_manifest:
        manifest = build_manifest(source_root)
        (source_root / MANIFEST_NAME).write_bytes(render_manifest(manifest))
    source_manifest, manifest_bytes = verify_directory(source_root)
    if output_root.is_symlink():
        raise AssetSyncError(f"generated asset symlink is forbidden: {output_root}")
    if output_root.exists() and not output_root.is_dir():
        raise AssetSyncError(f"generated asset root must be a directory: {output_root}")
    if output_root.exists() and output_root.resolve() == source_root.resolve():
        return

    output_root.parent.mkdir(parents=True, exist_ok=True)
    stage_dir = Path(tempfile.mkdtemp(prefix=".sync-assets-", dir=output_root.parent))
    try:
        for item in source_manifest["outputs"]:
            rel = item["path"]
            src = source_root / rel
            dst = stage_dir / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dst)
        (stage_dir / MANIFEST_NAME).write_bytes(manifest_bytes)
        verify_directory(stage_dir)
        if output_root.exists():
            shutil.rmtree(output_root)
        stage_dir.rename(output_root)
    finally:
        if stage_dir.exists():
            shutil.rmtree(stage_dir)


def main(argv: list[str] | None = None) -> int:
    default_root = (
        Path(__file__).resolve().parents[2] / "godot" / "assets" / "generated"
    )
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=default_root)
    parser.add_argument("--output", type=Path, default=default_root)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--refresh-manifest", action="store_true")
    args = parser.parse_args(argv)

    try:
        if args.check:
            check_directory(args.source, args.output)
        else:
            sync_directory(
                args.source, args.output, refresh_manifest=args.refresh_manifest
            )
    except AssetSyncError as exc:
        print(f"sync-assets: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
