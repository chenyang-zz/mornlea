# Texture packs and Pastelcraft assets

Mornlea ships with a bundled Pastelcraft texture subset and deterministic Godot asset generation. The texture pack v1 directory format also defines how block textures are structured and validated.

## Texture pack format v1

A v1 texture pack is a directory containing `pack.json` and an optional `textures/` subdirectory:

```text
my-pack/
  pack.json
  textures/
    stone.png
    wheat_7.png
```

`pack.json` must be at most 4 KiB and contain integer `format: 1` and a non-empty `name`:

```json
{
  "format": 1,
  "name": "My Pack"
}
```

Leading and trailing whitespace is trimmed from `name`. The trimmed result must be non-empty and at most 128 UTF-8 bytes. Unknown JSON fields are ignored with a warning.

### Texture files and alpha rules

Every file under `textures/` is optional and uses a case-sensitive path of the form `textures/<slot>.png`. Each provided file must be a 16x16 PNG at most 64 KiB, converted to 8-bit RGBA on load. Unknown filenames are ignored.

Alpha channel rules match the terrain render pass for each slot:

- **Opaque layers (default).** Every pixel must have alpha `255`. Opaque terrain discards pixels with alpha below `0.5`, so semi-transparent pixels create holes and vanish at lower mip levels. Pre-composite overlay art such as `grass_side` onto opaque `dirt` before packing.
- **Cutout layers (`leaves`, `glass`, `wheat_0` through `wheat_7`, and `short_grass`).** Every pixel must use binary alpha (`0` or `255`) with no intermediate alpha values so cutout mip downsampling preserves coverage.

Fallback order for any missing slot is bundled Pastelcraft texture first, then original procedural pixels. When an explicit pack directory, manifest, or known texture file is unreadable, malformed, or wrong-sized, loading fails instead of silently skipping the pack.

### Configuration limits

In `config.json`, `texturePackPath` must be a single-line string containing no CR or LF characters and at most 1024 UTF-8 bytes. Relative paths resolve from the configuration directory. An empty string selects the bundled default pack.

Packs load at startup only, with no ZIP support, hot reload, animation, PBR channels, or face remapping. The headless server validates `texturePackPath` syntax when present and never reads or distributes pack files. Format v1 is not compatible with Minecraft or Luanti pack manifests.

## Bundled Pastelcraft pack

Pastelcraft is Mornlea's default texture set: block textures and tool item icons use the pinned Pastelcraft release wherever an upstream equivalent exists, and procedural pixels are only a fallback for unmapped slots. When adding a block or item, source its texture from the pinned Pastelcraft release first, and author procedural pixels only when Pastelcraft has no equivalent.

The default texture source lives under `assets/packs/pastelcraft/`:

- `assets/packs/pastelcraft/pack.json`: pack manifest (`format: 1`, `Pastelcraft for Mornlea`).
- `assets/packs/pastelcraft/textures/`: 56 renamed 16x16 PNG files with no pixel edits.
- `assets/packs/pastelcraft/LICENSE.txt`: MIT license text for Pastelcraft.
- `assets/packs/pastelcraft/ATTRIBUTION.md`: upstream version, rename table, tool icon atlas mapping, unmapped fallback list, and CC0 beef icon attribution.
- `assets/packs/pastelcraft/PROVENANCE.json`: per-file upstream hashes and records.

Default block textures and tool icons (pickaxes, hoes, swords, shovels, and shears) come from `Pastelcraft 1.21.11 [R21]` (MIT, by XradicalD and Square Dreams); broken tool atlas layers are derived deterministically from the matching intact tool icon without modifying the source PNGs. `raw_beef.png` and `cooked_beef.png` come from OpenGameArt `16x16 Food` (CC0 1.0, by ARoachIFoundOnMyPillow). Unmapped or biome-tinted slots (`grass_top`, `leaves`, `short_grass`, `water`, `chest`, `light_block`, `roof_tile`, `door`, `workbench_bottom`, `crack_0` through `crack_9`, bed faces, `cow_hide`, and `cow_head`) intentionally fall back to Mornlea's procedural pixels.

## Godot generated asset pipeline

The Godot client consumes deterministic generated assets under `godot/assets/generated/`, built and verified by `tools/godot/sync-assets.sh` (running `tools/godot/sync_assets.py`):

```bash
# Materialize generated assets
tools/godot/sync-assets.sh

# Verify atlas, font, notices, and SHA-256 digests
tools/godot/sync-assets.sh --check
```

`godot/assets/generated/` contains:

- `atlas.rgba8`: layer-major, mip-major RGBA8 terrain atlas (16x16 base, 5 mip levels, 179 layers).
- `fonts/`: registered `NotoSansCJKsc-Regular.otf`, its `.import` sidecar (`allow_system_fallback=false`), provenance JSON, and `OFL.txt`.
- `licenses/pastelcraft/`: copied `ATTRIBUTION.md`, `LICENSE.txt`, and `PROVENANCE.json`.
- `manifest.json`: deterministic output list with per-file SHA-256 digests and aggregate `output_checksum`.

Do not place hand-authored files or symbolic links under `godot/assets/generated/`. `tools/godot/sync-assets.sh --check` (also invoked by `make godot-asset-check` and `make godot-export-linux`) rejects missing, modified, undeclared, or symlinked files.
