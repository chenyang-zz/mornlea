# Pastelcraft for Mornlea

上游：Pastelcraft（作者 XradicalD，Square Dreams 发行）

上游项目页：https://modrinth.com/resourcepack/pastelcraft

选用版本：Pastelcraft 1.21.11 [R21]（版本 ID `wE5aqTkH`，发布于 2026-02-02）

下载 URL：https://cdn.modrinth.com/data/NmJMsiNC/versions/wE5aqTkH/Pastelcraft%201.21.11%20R21.zip

ZIP sha256：`6cb32d1eb30fa7db4e683cda8f9f24de666b09f819badd8a609c66167a58ebcb`

协议：MIT License

协议正文：https://opensource.org/licenses/MIT（随包附 `LICENSE.txt` 标准 MIT 文本，版权人 XradicalD）

许可注记：ZIP 内未附许可文本，许可依据 Modrinth 页面/API 的 MIT 声明（项目页明示 `Licensed MIT`，
API 返回 `license.id = "MIT"`；ZIP 内 `Read me.txt` 无许可授予语句亦无 `All rights reserved`，
仅有转载署名请求，与 MIT 不冲突）。

Mornlea selected and renamed a subset without pixel transformations.

改名映射（源路径前缀均为 `assets/minecraft/textures/block/`，目标均为 `textures/<槽位>.png`）：

- `stone.png` → `stone`
- `dirt.png` → `dirt`
- `grass_block_side.png` → `grass_side`（源图本身已全不透明，无需合成派生）
- `bedrock.png` → `bedrock`
- `stone_bricks.png` → `stone_brick`
- `coal_ore.png` → `coal_ore`
- `iron_ore.png` → `iron_ore`
- `furnace_front.png` → `furnace`（单层槽位只取正面）
- `iron_block.png` → `iron_block`
- `glass.png` → `glass`
- `cobblestone.png` → `cobblestone`
- `smooth_stone.png` → `smooth_stone`
- `sand.png` → `sand`
- `gravel.png` → `gravel`
- `oak_log.png` → `oak_log_side`
- `oak_log_top.png` → `oak_log_top`
- `oak_planks.png` → `oak_planks`
- `bricks.png` → `brick`
- `white_wool.png` → `white_wool`
- `clay.png` → `clay`
- `snow.png` → `snow_top` 与 `snow_side`（一图两槽）
- `mossy_cobblestone.png` → `mossy_cobblestone`
- `farmland.png` → `farmland_dry`
- `farmland_moist.png` → `farmland_wet`
- `wheat_stage0.png`..`wheat_stage7.png` → `wheat_0`..`wheat_7`
- `potatoes_stage0.png`..`potatoes_stage3.png` → `potato_0`..`potato_3`
- `carrots_stage0.png`..`carrots_stage3.png` → `carrot_0`..`carrot_3`
  （作物槽位必须用 `carrots_stageN`，勿与物品图标 `carrot.png` 混淆）
- `crafting_table_top.png` → `workbench_top`
- `crafting_table_side.png` → `workbench_side`（单层侧面槽位只取 side）
- `torch.png` → `torch`

## Tool icons

Copied verbatim without pixel transformations from `assets/minecraft/textures/item/` in the pinned Pastelcraft archive to `textures/<name>.png`:

- `stone_pickaxe.png` → `textures/stone_pickaxe.png` (atlas layer `86`, broken `88`)
- `iron_pickaxe.png` → `textures/iron_pickaxe.png` (atlas layer `87`, broken `89`)
- `stone_hoe.png` → `textures/stone_hoe.png` (atlas layer `90`, broken `92`)
- `iron_hoe.png` → `textures/iron_hoe.png` (atlas layer `91`, broken `93`)
- `wooden_sword.png` → `textures/wooden_sword.png` (atlas layer `106`, broken `109`)
- `stone_sword.png` → `textures/stone_sword.png` (atlas layer `107`, broken `110`)
- `iron_sword.png` → `textures/iron_sword.png` (atlas layer `108`, broken `111`)
- `stone_shovel.png` → `textures/stone_shovel.png` (atlas layer `173`, broken `175`)
- `iron_shovel.png` → `textures/iron_shovel.png` (atlas layer `174`, broken `176`)
- `shears.png` → `textures/shears.png` (atlas layer `177`, broken `178`)

The PNG files under `assets/packs/pastelcraft/textures/` are unmodified upstream assets. Broken tool variants exist only as derived layers in `godot/assets/generated/atlas.rgba8`, produced deterministically from the matching intact 16x16 icon (0-indexed coordinates, `x` right, `y` down):

1. Clear every pixel with `x + (15 - y) >= 21` to `(0, 0, 0, 0)`.
2. Keep only the 8-connected opaque component containing the handle seed pixel, chosen as the opaque pixel maximizing `y - x` (breaking ties in row-major order: `y` first, then `x`); clear all other opaque pixels to `(0, 0, 0, 0)`.

Lower mip levels use 2x2 box averaging for RGB (integer floor division by 4) and logical-OR alpha (`255` if any child pixel has alpha `> 0`, else `0`).

## 未映射槽位（程序化回退）

以下槽位在上游没有直接对应的 16×16 素材，包内不放同名文件，程序化像素原样生效，
不得用别图硬凑：

- `chest`（上游仅 entity 箱子 atlas，非 16×16）
- `light_block`（无对应物，Mornlea 原创层）
- `roof_tile`（无直接对应；`red_terracotta`/釉陶图案语义不符）
- `water`（`water_still.png` 是 16×512 动画条带，非直接对应）
- `potato_4`..`potato_7`、`carrot_4`..`carrot_7`（上游各仅 4 阶段）
- `door`（`oak_door_bottom/top.png` 是双格门模型半扇，非单层语义）
- `workbench_bottom`（上游无 `crafting_table_bottom`）
- `short_grass`（上游为灰度图，需生物群系染色；Mornlea 无染色路径，直接使用呈近白色难辨，退回程序化绿色）
- `grass_top`（上游为灰度图，需生物群系染色；Mornlea 无染色路径，直接使用呈灰白色，退回程序化绿色）
- `leaves`（上游为灰度图，需生物群系染色；Mornlea 无染色路径，直接使用呈灰白色，退回程序化绿色）
- `crack_0`..`crack_9`（上游 `destroy_stage_0..9.png` 是灰度 overlay 图，需乘法混合染色；Mornlea 裂纹按直接像素采样，直接使用呈灰白色、与程序化暖棕裂纹贴合度差，退回程序化）
- `bed_foot_south`/`bed_foot_west`/`bed_foot_north`/`bed_foot_east`/
  `bed_head_south`/`bed_head_west`/`bed_head_north`/`bed_head_east`
 （`entity/bed/*.png` 是 64×64 实体 atlas，非 16×16）
- `cow_hide`、`cow_head`（无对应物，与旧包语义一致）

## 16x16 Food (beef icons)

Author: ARoachIFoundOnMyPillow

Upstream page: https://opengameart.org/content/16x16-food

Files: `food/steak_raw.png` → `textures/raw_beef.png`,
`food/steak_grilled.png` → `textures/cooked_beef.png`

License: Creative Commons Zero v1.0 Universal (CC0 1.0)

Canonical license text: https://creativecommons.org/publicdomain/zero/1.0/

Mornlea selected and renamed the two icons without pixel transformations.
Both files are 16x16 and are applied through the `raw_beef`/`cooked_beef`
pack slots; when the files are absent the procedural beef fallback pixels apply.

## Cattle hide and head (procedural)

`cow_hide` and `cow_head` have no upstream files: they are original procedural
pixels generated by the assets registry (cream base with brown patches, head
with eyes and muzzle). No external attribution applies; the pack carries no
`cow_hide.png` or `cow_head.png`, so the procedural pixels always survive.
The preferred Minetest `mobs_animal` cow texture could not be pinned to a
verifiable per-file CC0 source, so no external cow pixels were vendored.
