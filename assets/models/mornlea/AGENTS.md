# Mornlea model assets

- `characters/block_farmer_v06/` owns the character and wardrobe. Blender sources define geometry and motion. All modules share a rest skeleton and inverse-bind matrices.
- `tools/prototype_v01/` contains independent rigid tools. Grip and effect markers have no gameplay authority.
- Runtime GLBs use versioned lower_snake_case names. Keep relative paths, `asset_manifest.json`, `SHA256SUMS` and `validation_report.json` consistent with exports. [Integration limitations](README.md) distinguish asset validation from in-game behavior.

`sha256sum -c SHA256SUMS` checks file integrity. Fresh imports verify buffer bounds, finite values, joints, clips and markers.
