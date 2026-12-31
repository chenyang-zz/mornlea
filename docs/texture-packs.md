# Texture packs and Pastelcraft assets

Mornlea ships with a bundled Pastelcraft texture set and supports live, layered texture-pack switching in the Godot desktop client without restarting.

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

- **Opaque.** Every pixel must have alpha `255`. Opaque terrain discards pixels below `0.5`, so semi-transparent pixels create holes at lower mip levels. Pre-composite overlay art such as `grass_side` onto opaque `dirt` before packing.
- **Cutout.** Every pixel must use binary alpha (`0` or `255`) with no intermediate alpha values.
- **Any.** Any alpha value is allowed (used for water, mining cracks, cow/beef sprites, and item icons).

Mip downsampling uses cutout-preserving max alpha (RGB floor average, alpha max) for layers `12`, `13`, `31..=54`, `59`, `68`, `69..=78`, `81..=113`, `164..=180`, `197..=203`, `222..=249`, `255..=256`, `422..=444`, `450..=452`, `454`, `458..=460`, `463`, and `471..=521`. All other layers use full RGBA floor averaging.

### Overridable slots

The slot table below mirrors [slots.rs](../crates/godot/src/texture_pack/slots.rs). Internal avatar layers (`114..=161`) are not pack-overridable.

| Group | Layer | Slots | Alpha |
| --- | --- | --- | --- |
| Terrain blocks | `0..=11` | `stone`, `dirt`, `grass_top`, `grass_side`, `bedrock`, `stone_brick`, `coal_ore`, `iron_ore`, `furnace`, `iron_block`, `chest`, `light_block` | Opaque |
| Transparent blocks | `12..=13` | `leaves`, `glass` | Cutout |
| Terrain blocks | `14..=27` | `cobblestone`, `smooth_stone`, `sand`, `gravel`, `oak_log_side`, `oak_log_top`, `oak_planks`, `brick`, `white_wool`, `roof_tile`, `clay`, `snow_top`, `snow_side`, `mossy_cobblestone` | Opaque |
| Water | `28` | `water` | Any |
| Farmland | `29..=30` | `farmland_dry`, `farmland_wet` | Opaque |
| Crops | `31..=54` | `wheat_0`..`wheat_7`, `potato_0`..`potato_7`, `carrot_0`..`carrot_7` | Cutout |
| Functional blocks | `55..=58` | `door`, `workbench_top`, `workbench_side`, `workbench_bottom` | Opaque |
| Torch | `59` | `torch` | Cutout |
| Bed faces | `60..=67` | `bed_foot_south`, `bed_foot_west`, `bed_foot_north`, `bed_foot_east`, `bed_head_south`, `bed_head_west`, `bed_head_north`, `bed_head_east` | Opaque |
| Flora | `68` | `short_grass` | Cutout |
| Mining cracks | `69..=78` | `crack_0`..`crack_9` | Any |
| Cow and beef | `79..=82` | `cow_hide`, `cow_head`, `raw_beef`, `cooked_beef` | Any |
| Item icons | `83..=113` | `coal`, `raw_iron`, `iron_ingot`, `stone_pickaxe`, `iron_pickaxe`, `broken_stone_pickaxe`, `broken_iron_pickaxe`, `stone_hoe`, `iron_hoe`, `broken_stone_hoe`, `broken_iron_hoe`, `wheat_seeds`, `wheat`, `bread`, `stick`, `bone_meal`, `potato`, `carrot`, `poisonous_potato`, `door_item`, `torch_item`, `rotten_flesh`, `bed`, `wooden_sword`, `stone_sword`, `iron_sword`, `broken_wooden_sword`, `broken_stone_sword`, `broken_iron_sword`, `bucket`, `water_bucket` | Any |
| Snow layers | `162..=163` | `snow_layer_top`, `snow_layer_side` | Opaque |
| Sapling | `164` | `sapling` | Cutout |
| Armor and ranged | `165..=172` | `iron_helmet`, `iron_chestplate`, `iron_leggings`, `iron_boots`, `bow`, `arrow`, `bone`, `broken_bow` | Any |
| Shovels and shears | `173..=178` | `stone_shovel`, `iron_shovel`, `broken_stone_shovel`, `broken_iron_shovel`, `shears`, `broken_shears` | Any |
| Arrow materials | `179..=180` | `flint`, `feather` | Any |
| Lava and deepslate ores | `181..=196` | `lava`, `deepslate_top`, `deepslate_side`, `cobbled_deepslate`, `copper_ore`, `gold_ore`, `redstone_ore`, `lapis_ore`, `diamond_ore`, `deepslate_coal_ore`, `deepslate_iron_ore`, `deepslate_copper_ore`, `deepslate_gold_ore`, `deepslate_redstone_ore`, `deepslate_lapis_ore`, `deepslate_diamond_ore` | Opaque |
| Ore drops and ingots | `197..=203` | `raw_copper`, `copper_ingot`, `raw_gold`, `gold_ingot`, `redstone`, `lapis_lazuli`, `diamond` | Any |
| Multi-species wood, cactus, and gourds | `204..=221` | `birch_log_side`, `birch_log_top`, `spruce_log_side`, `spruce_log_top`, `jungle_log_side`, `jungle_log_top`, `acacia_log_side`, `acacia_log_top`, `birch_planks`, `spruce_planks`, `jungle_planks`, `acacia_planks`, `cactus_top`, `cactus_side`, `pumpkin_top`, `pumpkin_side`, `melon_top`, `melon_side` | Opaque |
| Multi-species leaves | `222..=225` | `birch_leaves`, `spruce_leaves`, `jungle_leaves`, `acacia_leaves` | Cutout |
| Saplings and surface flora | `226..=245` | `birch_sapling`, `spruce_sapling`, `jungle_sapling`, `acacia_sapling`, `dandelion`, `poppy`, `blue_orchid`, `allium`, `azure_bluet`, `oxeye_daisy`, `cornflower`, `lily_of_the_valley`, `fern`, `tall_grass_lower`, `tall_grass_upper`, `large_fern_lower`, `large_fern_upper`, `sugar_cane`, `brown_mushroom`, `red_mushroom` | Cutout |
| Melon slice | `246` | `melon_slice` | Any |
| Architectural cutouts | `247..=249` | `oak_trapdoor`, `ladder`, `iron_bars` | Cutout |
| Lava reaction blocks | `250..=254` | `obsidian`, `basalt_side`, `basalt_top`, `soul_soil`, `blue_ice` | Opaque |
| Fire | `255` | `fire` | Cutout |
| Lava bucket | `256` | `lava_bucket` | Any |
| Sandstone and mineral blocks | `257..=265` | `sandstone_top`, `sandstone_side`, `sandstone_bottom`, `coal_block`, `copper_block`, `gold_block`, `redstone_block`, `lapis_block`, `diamond_block` | Opaque |
| Lighting and workstations | `266..=286` | `glowstone`, `lantern`, `campfire_log`, `campfire_log_lit`, `anvil_base`, `anvil_top`, `chipped_anvil_top`, `damaged_anvil_top`, `enchanting_table_top`, `enchanting_table_side`, `enchanting_table_bottom`, `bookshelf`, `barrel_top`, `barrel_top_open`, `barrel_side`, `barrel_bottom`, `composter_side`, `composter_bottom`, `composter_compost`, `composter_ready`, `oak_sign_board` | Opaque |
| Dyed wool | `287..=301` | `orange_wool`..`black_wool` (15 non-white dye colors) | Opaque |
| Dyed bed faces | `302..=421` | `<color>_bed_foot_{south,west,north,east}` and `<color>_bed_head_{south,west,north,east}` for 15 non-white dye colors | Opaque |
| Dyed bed icons | `422..=436` | `orange_bed`..`black_bed` (15 non-white dye colors) | Any |
| Survival utility items | `437..=444` | `iron_nugget`, `lantern_item`, `campfire_item`, `glowstone_dust`, `paper`, `leather`, `book`, `oak_sign` | Any |
| Gravity blocks | `445..=449` | `red_sand`, `white_concrete_powder`, `white_concrete`, `dragon_egg`, `pointed_dripstone` | Opaque |
| Pointed dripstone item | `450` | `pointed_dripstone_item` | Cutout |
| Leaf loot items | `451` | `apple` | Any |
| Soul fire | `452` | `soul_fire` | Cutout |
| Infiniburn blocks | `453` | `netherrack` | Opaque |
| Fire starter items | `454` | `flint_and_steel` | Any |
| Explosives | `455..=457` | `tnt_side`, `tnt_top`, `tnt_bottom` | Opaque |
| Explosive materials | `458` | `gunpowder` | Any |
| Redstone torches | `459..=460` | `redstone_torch`, `redstone_torch_off` | Cutout |
| Luminous blocks | `461..=462` | `sea_lantern`, `jack_o_lantern` | Opaque |
| Soul torch | `463` | `soul_torch` | Cutout |
| Soul and crimson light blocks | `464..=470` | `soul_lantern`, `soul_campfire_log_lit`, `redstone_lamp`, `redstone_lamp_on`, `shroomlight`, `magma_block`, `crying_obsidian` | Opaque |
| Equipment, shield, milk, and string | `471..=521` | `wooden_pickaxe`, `wooden_shovel`, `wooden_axe`, `wooden_hoe`, `broken_wooden_pickaxe`, `broken_wooden_shovel`, `broken_wooden_axe`, `broken_wooden_hoe`, `stone_axe`, `broken_stone_axe`, `iron_axe`, `broken_iron_axe`, `golden_sword`, `golden_pickaxe`, `golden_shovel`, `golden_axe`, `golden_hoe`, `broken_golden_sword`, `broken_golden_pickaxe`, `broken_golden_shovel`, `broken_golden_axe`, `broken_golden_hoe`, `diamond_sword`, `diamond_pickaxe`, `diamond_shovel`, `diamond_axe`, `diamond_hoe`, `broken_diamond_sword`, `broken_diamond_pickaxe`, `broken_diamond_shovel`, `broken_diamond_axe`, `broken_diamond_hoe`, `leather_helmet`, `leather_chestplate`, `leather_leggings`, `leather_boots`, `chainmail_helmet`, `chainmail_chestplate`, `chainmail_leggings`, `chainmail_boots`, `golden_helmet`, `golden_chestplate`, `golden_leggings`, `golden_boots`, `diamond_helmet`, `diamond_chestplate`, `diamond_leggings`, `diamond_boots`, `shield`, `milk_bucket`, `string` | Any |

### Broken-tool derivation

When a pack overrides an intact tool icon without explicitly providing its matching broken layer, the client deterministically derives the broken layer on top of that icon's own silhouette and palette (`crates/godot/src/texture_pack/broken.rs`): pickaxes snap one prong and chip the other, hoes snap the outer blade stub while keeping the shaft and neck, axes shear the cutting wedge and chip the poll, swords shatter with jagged material-specific fractures (wood splinters, stone chips, iron shears, gold dents, diamond cracks), shovels tear the digging scoop while retaining the spade shoulders, shears snap one jaw short and notch the surviving blade, and bows snap across the upper limb with a loose string:

- `wooden_pickaxe` -> `broken_wooden_pickaxe`
- `stone_pickaxe` -> `broken_stone_pickaxe`
- `iron_pickaxe` -> `broken_iron_pickaxe`
- `golden_pickaxe` -> `broken_golden_pickaxe`
- `diamond_pickaxe` -> `broken_diamond_pickaxe`
- `wooden_shovel` -> `broken_wooden_shovel`
- `stone_shovel` -> `broken_stone_shovel`
- `iron_shovel` -> `broken_iron_shovel`
- `golden_shovel` -> `broken_golden_shovel`
- `diamond_shovel` -> `broken_diamond_shovel`
- `wooden_axe` -> `broken_wooden_axe`
- `stone_axe` -> `broken_stone_axe`
- `iron_axe` -> `broken_iron_axe`
- `golden_axe` -> `broken_golden_axe`
- `diamond_axe` -> `broken_diamond_axe`
- `wooden_hoe` -> `broken_wooden_hoe`
- `stone_hoe` -> `broken_stone_hoe`
- `iron_hoe` -> `broken_iron_hoe`
- `golden_hoe` -> `broken_golden_hoe`
- `diamond_hoe` -> `broken_diamond_hoe`
- `wooden_sword` -> `broken_wooden_sword`
- `stone_sword` -> `broken_stone_sword`
- `iron_sword` -> `broken_iron_sword`
- `golden_sword` -> `broken_golden_sword`
- `diamond_sword` -> `broken_diamond_sword`
- `shears` -> `broken_shears`
- `bow` -> `broken_bow`

## Installing and switching packs

Place unpacked v1 pack directories under `<user_data_dir>/texturepacks/`. Click **Open Folder** inside the **Texture Packs** screen to create and open that directory.

The client persists enabled packs to `<user_data_dir>/texture_packs.txt`, one directory name per line, ordered highest priority first. Blank lines and invalid names are skipped.

Open **Texture Packs** from either:

- the connect screen (**Texture Packs** button below the address actions), or
- the in-game pause menu (**Texture Packs** button).

Toggle packs on or off, reorder enabled packs with the up/down controls, and click **Done** to apply. Higher rows override lower rows, and all enabled packs sit above the fixed **Default (Pastelcraft)** base layer.

Switching runs file I/O on a background worker thread and swaps the composed atlas live across terrain, mining cracks, HUD/container icons, dropped items, and the held-item viewmodel with no restart required. If any pack in the selected stack fails validation (unreadable file, bad `pack.json`, wrong PNG size, or alpha-rule violation):

- during an in-game switch, the active stack remains unchanged and the error displays in the **Texture Packs** overlay;
- during startup, the client falls back to the bundled default atlas, resets `texture_packs.txt`, logs a warning, and surfaces the error the next time **Texture Packs** is opened.

Pressing `Escape` cancels draft edits (unless a reload is in progress) and returns to the pause menu when opened in-game.

Format v1 has no ZIP support, animation, PBR channels, or face remapping, and is not compatible with Minecraft or Luanti pack manifests.

### Legacy `texturePackPath` config key

In `config.json`, `texturePackPath` must be a single-line string with no CR or LF characters and at most 1024 UTF-8 bytes. The headless server validates `texturePackPath` syntax when present and never reads or distributes pack files. The Godot desktop client ignores `texturePackPath` and uses `<user_data_dir>/texturepacks/` and `texture_packs.txt` instead.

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

- `atlas.rgba8`: layer-major, mip-major RGBA8 terrain atlas (16x16 base, 5 mip levels, 522 layers).
- `fonts/`: registered `NotoSansCJKsc-Regular.otf`, its `.import` sidecar (`allow_system_fallback=false`), provenance JSON, and `OFL.txt`.
- `licenses/pastelcraft/`: copied `ATTRIBUTION.md`, `LICENSE.txt`, and `PROVENANCE.json`.
- `manifest.json`: deterministic output list with per-file SHA-256 digests and aggregate `output_checksum`.

Do not place hand-authored files or symbolic links under `godot/assets/generated/`. `tools/godot/sync-assets.sh --check` (also invoked by `make godot-asset-check` and `make godot-export-linux`) rejects missing, modified, undeclared, or symlinked files.
