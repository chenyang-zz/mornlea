const BLOCK_NAMES: [&str; 105] = [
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
    "lava_source",
    "deepslate",
    "cobbled_deepslate",
    "copper_ore",
    "gold_ore",
    "redstone_ore",
    "lapis_ore",
    "diamond_ore",
    "deepslate_coal_ore",
    "deepslate_iron_ore",
    "deepslate_copper_ore",
    "deepslate_gold_ore",
    "deepslate_redstone_ore",
    "deepslate_lapis_ore",
    "deepslate_diamond_ore",
];

const ITEM_NAMES: [&str; domain::items::ITEM_ID_MAX as usize] = [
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
    "stone_shovel",
    "iron_shovel",
    "broken_stone_shovel",
    "broken_iron_shovel",
    "shears",
    "broken_shears",
    "flint",
    "feather",
    "deepslate",
    "cobbled_deepslate",
    "raw_copper",
    "copper_ingot",
    "raw_gold",
    "gold_ingot",
    "redstone",
    "lapis_lazuli",
    "diamond",
    "birch_log",
    "spruce_log",
    "jungle_log",
    "acacia_log",
    "birch_planks",
    "spruce_planks",
    "jungle_planks",
    "acacia_planks",
    "birch_leaves",
    "spruce_leaves",
    "jungle_leaves",
    "acacia_leaves",
    "birch_sapling",
    "spruce_sapling",
    "jungle_sapling",
    "acacia_sapling",
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "fern",
    "sugar_cane",
    "cactus",
    "brown_mushroom",
    "red_mushroom",
    "pumpkin",
    "melon",
    "melon_slice",
    "oak_stairs",
    "cobblestone_stairs",
    "oak_slab",
    "cobblestone_slab",
    "oak_fence",
    "oak_fence_gate",
    "oak_trapdoor",
    "ladder",
    "cobblestone_wall",
    "glass_pane",
    "iron_bars",
    "white_carpet",
    "lava_bucket",
    "obsidian",
    "basalt",
    "soul_soil",
    "blue_ice",
    "sandstone",
    "coal_block",
    "copper_block",
    "gold_block",
    "redstone_block",
    "lapis_block",
    "diamond_block",
    "iron_nugget",
    "lantern",
    "campfire",
    "glowstone",
    "glowstone_dust",
    "orange_wool",
    "magenta_wool",
    "light_blue_wool",
    "yellow_wool",
    "lime_wool",
    "pink_wool",
    "gray_wool",
    "light_gray_wool",
    "cyan_wool",
    "purple_wool",
    "blue_wool",
    "brown_wool",
    "green_wool",
    "red_wool",
    "black_wool",
    "orange_bed",
    "magenta_bed",
    "light_blue_bed",
    "yellow_bed",
    "lime_bed",
    "pink_bed",
    "gray_bed",
    "light_gray_bed",
    "cyan_bed",
    "purple_bed",
    "blue_bed",
    "brown_bed",
    "green_bed",
    "red_bed",
    "black_bed",
    "anvil",
    "chipped_anvil",
    "damaged_anvil",
    "enchanting_table",
    "bookshelf",
    "paper",
    "leather",
    "book",
    "barrel",
    "composter",
    "oak_sign",
    "red_sand",
    "white_concrete_powder",
    "white_concrete",
    "dragon_egg",
    "pointed_dripstone",
    "apple",
    "flint_and_steel",
    "netherrack",
    "tnt",
    "gunpowder",
    "redstone_torch",
    "sea_lantern",
    "jack_o_lantern",
    "soul_torch",
    "soul_lantern",
    "soul_campfire",
    "redstone_lamp",
    "shroomlight",
    "magma_block",
    "crying_obsidian",
];

const FLOWING_LAVA_NAMES: [&str; 7] = [
    "lava_level_1",
    "lava_level_2",
    "lava_level_3",
    "lava_level_4",
    "lava_level_5",
    "lava_level_6",
    "lava_level_7",
];

pub(super) fn block_name(block: u16) -> Option<&'static str> {
    if let Some(name) = BLOCK_NAMES.get(block as usize).copied() {
        return (!name.is_empty()).then_some(name);
    }
    let state = domain::blocks::state_of(block)?;
    Some(match state.block() {
        domain::blocks::BlockId::Door => match state.door_half()? {
            domain::blocks::DoorHalf::Upper => "door_upper",
            domain::blocks::DoorHalf::Lower => match (state.facing()?, state.open()?) {
                (domain::blocks::HorizontalFacing::South, false) => "door_lower_south_closed",
                (domain::blocks::HorizontalFacing::South, true) => "door_lower_south_open",
                (domain::blocks::HorizontalFacing::West, false) => "door_lower_west_closed",
                (domain::blocks::HorizontalFacing::West, true) => "door_lower_west_open",
                (domain::blocks::HorizontalFacing::North, false) => "door_lower_north_closed",
                (domain::blocks::HorizontalFacing::North, true) => "door_lower_north_open",
                (domain::blocks::HorizontalFacing::East, false) => "door_lower_east_closed",
                (domain::blocks::HorizontalFacing::East, true) => "door_lower_east_open",
            },
        },
        domain::blocks::BlockId::Lava => {
            let level = state.lava_level()?;
            if level == 0 {
                "lava_source"
            } else {
                FLOWING_LAVA_NAMES.get(usize::from(level - 1)).copied()?
            }
        }
        other => other.name(),
    })
}

pub(super) fn block_by_name(name: &str) -> Option<u16> {
    if let Some(index) = BLOCK_NAMES.iter().position(|known| *known == name) {
        return Some(index as u16);
    }
    if let Some(index) = FLOWING_LAVA_NAMES.iter().position(|known| *known == name) {
        return Some(domain::blocks::LAVA_FALLING + index as u16);
    }
    let id = domain::blocks::BlockId::from_name(name)?;
    let default_id = id.default_state_id();
    (block_name(default_id) == Some(name)).then_some(default_id)
}

pub(super) fn item_name(item: u16) -> Option<&'static str> {
    ITEM_NAMES
        .get(item as usize)
        .copied()
        .filter(|name| !name.is_empty())
}

fn block_drop(block: u16) -> Option<u16> {
    if !block_mining_spec(block).drops_without_silk_touch {
        return None;
    }
    crate::core::mutation::block_drop(block).standard_item()
}

use domain::mining::{
    block_mining_spec, is_crop, is_farmland, is_furnace, is_storage_container, is_torch,
};

pub(super) fn mine_description(block: u16) -> (String, Option<String>) {
    let semantics = if is_storage_container(block) || is_furnace(block) {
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

pub(super) fn mineable_block(block: u16) -> bool {
    crate::core::mutation::plan_mineable_block(block)
}

pub(super) fn place_entry(name: &str) -> Option<(u16, u16)> {
    crate::contracts::PlanBlock::from_name(name).map(|block| (block.block_id(), block.item_id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::blocks::{BLOCK_ID_MAX, BlockId};
    use domain::items::ITEM_ID_MAX;

    #[test]
    fn mcp_block_and_item_registries_cover_all_registered_ids() {
        for block in 0..BLOCK_ID_MAX {
            let name =
                block_name(block).unwrap_or_else(|| panic!("missing block_name for {block}"));
            assert!(!name.is_empty(), "empty block_name for {block}");
        }
        assert_eq!(block_name(BLOCK_ID_MAX), None);

        for id in BlockId::ALL {
            let default_id = id.default_state_id();
            if usize::from(default_id) >= BLOCK_NAMES.len() {
                assert_eq!(block_name(default_id), Some(id.name()), "{id:?}");
                assert_eq!(block_by_name(id.name()), Some(default_id), "{id:?}");
            }
        }
        assert_eq!(block_by_name("oak_sapling"), Some(domain::blocks::SAPLING));
        assert_eq!(block_by_name("sapling"), None);

        for item in 1..ITEM_ID_MAX {
            let name = item_name(item).unwrap_or_else(|| panic!("missing item_name for {item}"));
            assert!(!name.is_empty(), "empty item_name for {item}");
        }
        assert_eq!(item_name(0), None);
        assert_eq!(item_name(ITEM_ID_MAX), None);
    }
}
