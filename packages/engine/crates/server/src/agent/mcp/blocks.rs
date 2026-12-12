// ---------------------------------------------------------------------------
// Block and item tables from the frozen core registry.
// ---------------------------------------------------------------------------

/// Canonical block names by stable number, from the Go core registry.
const BLOCK_NAMES: [&str; 90] = [
    "air",
    "barrier",
    "stone",
    "dirt",
    "grass",
    "bedrock",
    "stone_brick",
    "coal_ore",
    "iron_ore",
    "furnace",
    "iron_block",
    "chest",
    "light_block",
    "cobblestone",
    "smooth_stone",
    "sand",
    "gravel",
    "oak_log",
    "oak_planks",
    "leaves",
    "glass",
    "brick",
    "white_wool",
    "roof_tile",
    "clay",
    "snow_block",
    "mossy_cobblestone",
    "water_source",
    "water_level_1",
    "water_level_2",
    "water_level_3",
    "water_level_4",
    "water_level_5",
    "water_level_6",
    "water_level_7",
    "farmland_dry",
    "farmland_wet",
    "wheat_stage_0",
    "wheat_stage_1",
    "wheat_stage_2",
    "wheat_stage_3",
    "wheat_stage_4",
    "wheat_stage_5",
    "wheat_stage_6",
    "wheat_stage_7",
    "workbench",
    "potato_stage_0",
    "potato_stage_1",
    "potato_stage_2",
    "potato_stage_3",
    "potato_stage_4",
    "potato_stage_5",
    "potato_stage_6",
    "potato_stage_7",
    "carrot_stage_0",
    "carrot_stage_1",
    "carrot_stage_2",
    "carrot_stage_3",
    "carrot_stage_4",
    "carrot_stage_5",
    "carrot_stage_6",
    "carrot_stage_7",
    "door_lower_south_closed",
    "door_lower_south_open",
    "door_lower_west_closed",
    "door_lower_west_open",
    "door_lower_north_closed",
    "door_lower_north_open",
    "door_lower_east_closed",
    "door_lower_east_open",
    "door_upper",
    "torch_standing",
    "torch_wall_pos_x",
    "torch_wall_neg_x",
    "torch_wall_pos_z",
    "torch_wall_neg_z",
    "bed_foot_south",
    "bed_foot_west",
    "bed_foot_north",
    "bed_foot_east",
    "bed_head_south",
    "bed_head_west",
    "bed_head_north",
    "bed_head_east",
    "short_grass",
    "snow_layer_1",
    "snow_layer_2",
    "snow_layer_3",
    "snow_layer_4",
    "oak_sapling",
];

/// Canonical item names by stable number, from the Go core registry: explicit
/// machine names win, otherwise the placed block name is reused.
const ITEM_NAMES: [&str; 66] = [
    "",
    "stone",
    "dirt",
    "grass",
    "stone_brick",
    "coal",
    "raw_iron",
    "iron_ingot",
    "furnace",
    "iron_block",
    "stone_pickaxe",
    "iron_pickaxe",
    "broken_stone_pickaxe",
    "broken_iron_pickaxe",
    "chest",
    "light_block",
    "cobblestone",
    "smooth_stone",
    "sand",
    "gravel",
    "oak_log",
    "oak_planks",
    "leaves",
    "glass",
    "brick",
    "white_wool",
    "roof_tile",
    "clay",
    "snow_block",
    "mossy_cobblestone",
    "stone_hoe",
    "iron_hoe",
    "broken_stone_hoe",
    "broken_iron_hoe",
    "wheat_seeds",
    "wheat",
    "bread",
    "stick",
    "workbench",
    "bone_meal",
    "potato",
    "carrot",
    "poisonous_potato",
    "door",
    "torch",
    "rotten_flesh",
    "bed",
    "wooden_sword",
    "stone_sword",
    "iron_sword",
    "broken_wooden_sword",
    "broken_stone_sword",
    "broken_iron_sword",
    "raw_beef",
    "cooked_beef",
    "empty_bucket",
    "water_bucket",
    "oak_sapling",
    "iron_helmet",
    "iron_chestplate",
    "iron_leggings",
    "iron_boots",
    "bow",
    "arrow",
    "bone",
    "broken_bow",
];

/// Single-product mining drops by block number, from the Go `BlockDrop` table.
const BLOCK_DROPS: [(u16, u16); 52] = [
    (2, 1),
    (3, 2),
    (4, 3),
    (6, 4),
    (7, 5),
    (8, 6),
    (9, 8),
    (10, 9),
    (11, 14),
    (12, 15),
    (13, 16),
    (14, 17),
    (15, 18),
    (16, 19),
    (17, 20),
    (18, 21),
    (19, 22),
    (20, 23),
    (21, 24),
    (22, 25),
    (23, 26),
    (24, 27),
    (25, 28),
    (26, 29),
    (35, 2),
    (36, 2),
    (37, 34),
    (38, 34),
    (39, 34),
    (40, 34),
    (41, 34),
    (42, 34),
    (43, 34),
    (44, 35),
    (45, 38),
    (46, 40),
    (47, 40),
    (48, 40),
    (49, 40),
    (50, 40),
    (51, 40),
    (52, 40),
    (53, 40),
    (62, 43),
    (63, 43),
    (64, 43),
    (65, 43),
    (66, 43),
    (67, 43),
    (68, 43),
    (69, 43),
    (70, 43),
];

/// Torch, bed, sapling drops share one item per family.
const FAMILY_DROPS: [(u16, u16); 14] = [
    (71, 44),
    (72, 44),
    (73, 44),
    (74, 44),
    (75, 44),
    (76, 46),
    (77, 46),
    (78, 46),
    (79, 46),
    (80, 46),
    (81, 46),
    (82, 46),
    (83, 46),
    (89, 57),
];

/// Place delivery set in manifest order: name, block, and item numbers.
pub(super) const PLACE_TABLE: [(&str, u16, u16); 23] = [
    ("brick", 21, 24),
    ("chest", 11, 14),
    ("clay", 24, 27),
    ("cobblestone", 13, 16),
    ("dirt", 3, 2),
    ("furnace", 9, 8),
    ("glass", 20, 23),
    ("grass", 4, 3),
    ("gravel", 16, 19),
    ("iron_block", 10, 9),
    ("leaves", 19, 22),
    ("light_block", 12, 15),
    ("mossy_cobblestone", 26, 29),
    ("oak_log", 17, 20),
    ("oak_planks", 18, 21),
    ("roof_tile", 23, 26),
    ("sand", 15, 18),
    ("smooth_stone", 14, 17),
    ("snow_block", 25, 28),
    ("stone", 2, 1),
    ("stone_brick", 6, 4),
    ("white_wool", 22, 25),
    ("workbench", 45, 38),
];

pub(super) fn block_name(block: u16) -> Option<&'static str> {
    BLOCK_NAMES
        .get(block as usize)
        .copied()
        .filter(|name| !name.is_empty())
}

pub(super) fn block_by_name(name: &str) -> Option<u16> {
    BLOCK_NAMES
        .iter()
        .position(|known| *known == name)
        .map(|index| index as u16)
}

pub(super) fn item_name(item: u16) -> Option<&'static str> {
    ITEM_NAMES
        .get(item as usize)
        .copied()
        .filter(|name| !name.is_empty())
}

fn block_drop(block: u16) -> Option<u16> {
    BLOCK_DROPS
        .iter()
        .find(|(id, _)| *id == block)
        .map(|(_, item)| *item)
        .or_else(|| {
            FAMILY_DROPS
                .iter()
                .find(|(id, _)| *id == block)
                .map(|(_, item)| *item)
        })
}

fn is_crop(block: u16) -> bool {
    (37..=44).contains(&block) || (46..=53).contains(&block) || (54..=61).contains(&block)
}

fn is_farmland(block: u16) -> bool {
    (35..=36).contains(&block)
}

fn is_torch(block: u16) -> bool {
    (71..=75).contains(&block)
}

fn is_wild_grass(block: u16) -> bool {
    block == 84
}

/// Mine semantics and drop name of one exposed block, from the planner rule:
/// containers batch, mature multi-drop crops stay undelivered, crops,
/// farmland, torches, and wild grass are forbidden, and everything else
/// follows the single-drop table.
pub(super) fn mine_description(block: u16) -> (String, Option<String>) {
    let semantics = if block == 11 || block == 9 {
        "container_batch"
    } else if block == 44 || block == 53 || block == 61 {
        "undelivered_multi_drop"
    } else if is_crop(block) || is_farmland(block) {
        "forbidden_farming"
    } else if is_torch(block) {
        "forbidden_torch"
    } else if block_drop(block).is_some() {
        "single_drop"
    } else {
        "no_drop"
    };
    let drop = block_drop(block).and_then(item_name).map(str::to_owned);
    (semantics.to_owned(), drop)
}

/// Planner mine gate: crops, farmland, torches, and wild grass are explicitly
/// refused even where a drop is registered; the rest need a single drop.
pub(super) fn mineable_block(block: u16) -> bool {
    if is_crop(block) || is_farmland(block) || is_torch(block) || is_wild_grass(block) {
        return false;
    }
    block_drop(block).is_some()
}

pub(super) fn place_entry(name: &str) -> Option<(u16, u16)> {
    PLACE_TABLE
        .iter()
        .find(|(known, _, _)| *known == name)
        .map(|(_, block, item)| (*block, *item))
}
