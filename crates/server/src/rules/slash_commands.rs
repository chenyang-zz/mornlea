use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_ANVIL, ITEM_ARROW, ITEM_AZURE_BLUET, ITEM_BASALT, ITEM_BED, ITEM_BIRCH_LEAVES,
    ITEM_BIRCH_LOG, ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE, ITEM_BLUE_ORCHID,
    ITEM_BONE, ITEM_BONE_MEAL, ITEM_BOW, ITEM_BREAD, ITEM_BRICK, ITEM_BROWN_MUSHROOM, ITEM_CACTUS,
    ITEM_CARROT, ITEM_CHEST, ITEM_CHIPPED_ANVIL, ITEM_CLAY, ITEM_COAL, ITEM_COBBLED_DEEPSLATE,
    ITEM_COBBLESTONE, ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS, ITEM_COBBLESTONE_WALL,
    ITEM_COOKED_BEEF, ITEM_COPPER_INGOT, ITEM_CORNFLOWER, ITEM_DAMAGED_ANVIL, ITEM_DANDELION,
    ITEM_DEEPSLATE, ITEM_DIAMOND, ITEM_DIRT, ITEM_DOOR, ITEM_DRAGON_EGG, ITEM_EMPTY_BUCKET,
    ITEM_FEATHER, ITEM_FERN, ITEM_FLINT, ITEM_FURNACE, ITEM_GLASS, ITEM_GLASS_PANE,
    ITEM_GOLD_INGOT, ITEM_GRASS, ITEM_GRAVEL, ITEM_IRON_BARS, ITEM_IRON_BLOCK, ITEM_IRON_BOOTS,
    ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_HOE, ITEM_IRON_INGOT, ITEM_IRON_LEGGINGS,
    ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_JUNGLE_LEAVES, ITEM_JUNGLE_LOG,
    ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LADDER, ITEM_LAPIS_LAZULI, ITEM_LAVA_BUCKET,
    ITEM_LEAVES, ITEM_LIGHT_BLOCK, ITEM_LILY_OF_THE_VALLEY, ITEM_MELON, ITEM_MELON_SLICE,
    ITEM_MOSSY_COBBLESTONE, ITEM_OAK_FENCE, ITEM_OAK_FENCE_GATE, ITEM_OAK_LOG, ITEM_OAK_PLANKS,
    ITEM_OAK_SLAB, ITEM_OAK_STAIRS, ITEM_OAK_TRAPDOOR, ITEM_OBSIDIAN, ITEM_OXEYE_DAISY,
    ITEM_POINTED_DRIPSTONE, ITEM_POISONOUS_POTATO, ITEM_POPPY, ITEM_POTATO, ITEM_PUMPKIN,
    ITEM_RAW_BEEF, ITEM_RAW_COPPER, ITEM_RAW_GOLD, ITEM_RAW_IRON, ITEM_RED_MUSHROOM, ITEM_RED_SAND,
    ITEM_REDSTONE, ITEM_ROOF_TILE, ITEM_ROTTEN_FLESH, ITEM_SAND, ITEM_SAPLING, ITEM_SHEARS,
    ITEM_SMOOTH_STONE, ITEM_SNOW_BLOCK, ITEM_SOUL_SOIL, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG,
    ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING, ITEM_STICK, ITEM_STONE, ITEM_STONE_BRICK,
    ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_SUGAR_CANE,
    ITEM_TORCH, ITEM_WATER_BUCKET, ITEM_WHEAT, ITEM_WHEAT_SEEDS, ITEM_WHITE_CARPET,
    ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER, ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD,
    ITEM_WORKBENCH,
};
use domain::{
    CompanionId, CompanionName, CompanionSpeaker, Dimension, FiniteVec3, SpeechText, Weather,
};
use storage::ItemStack;

use crate::rules::player_survival::SurvivalDifficulty;

pub(crate) const DAY_TICKS: u64 = 24_000;
pub(crate) const WEATHER_COMMAND_DURATION_TICKS: u32 = 6_000;
const MAX_HORIZONTAL_COORD: f32 = 30_000_000.0;
const MIN_TELEPORT_Y: f32 = -64.0;
const MAX_TELEPORT_Y: f32 = 320.0;

pub(crate) const HELP_TEXT: &str = "Commands: /help | /time set <day|noon|night|midnight|ticks> | /time query | /weather <clear|rain|thunder> | /difficulty [peaceful|easy|normal|hard] | /dimension [overworld|depths] | /give <item> [count] | /tp [overworld|depths] <x> <y> <z>";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SlashCommand {
    Help,
    TimeSet(u64),
    TimeQuery,
    Weather(Weather),
    DifficultyQuery,
    Difficulty(SurvivalDifficulty),
    DimensionQuery,
    DimensionSwitch(Dimension),
    Give(ItemStack),
    Teleport {
        dimension: Option<Dimension>,
        position: FiniteVec3,
    },
}

impl SlashCommand {
    pub(crate) fn requires_operator(self) -> bool {
        !matches!(
            self,
            Self::Help | Self::TimeQuery | Self::DifficultyQuery | Self::DimensionQuery
        )
    }

    pub(crate) fn requires_alive_actor(self) -> bool {
        matches!(
            self,
            Self::DimensionSwitch(_) | Self::Give(_) | Self::Teleport { .. }
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SlashOutcome {
    pub(crate) broadcast: bool,
    pub(crate) text: SpeechText,
}

impl SlashOutcome {
    pub(crate) fn broadcast(message: impl Into<String>) -> Self {
        Self {
            broadcast: true,
            text: bounded_speech(message.into()),
        }
    }

    pub(crate) fn reply(message: impl Into<String>) -> Self {
        Self {
            broadcast: false,
            text: bounded_speech(message.into()),
        }
    }
}

pub(crate) fn system_speaker() -> CompanionSpeaker {
    const SYSTEM_UUID: [u8; 16] = [
        0x53, 0x59, 0x53, 0x54, 0x45, 0x4d, 0x40, 0x01, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01,
    ];
    CompanionSpeaker::new(
        CompanionId::try_from_bytes(SYSTEM_UUID).expect("valid system v4 uuid"),
        CompanionName::try_from_canonical("Server".to_owned()).expect("valid server name"),
    )
}

pub(crate) fn day_phase_offset_for(world_time: u64, season_offset: u32, target_ticks: u64) -> u16 {
    use crate::rules::environment::{day_arc_ticks, year_phase_at};
    let day_len = DAY_TICKS as u32;
    let half_day = day_len / 2;
    let day_arc = u32::from(day_arc_ticks(year_phase_at(world_time, season_offset)));
    let target = (target_ticks % DAY_TICKS) as u32;
    let mut linear = if day_arc == 0 || day_arc >= day_len {
        target
    } else if target < half_day {
        (target * day_arc).div_ceil(half_day)
    } else {
        let night = day_len - day_arc;
        day_arc + ((target - half_day) * night).div_ceil(half_day)
    };
    if linear >= day_len {
        linear = day_len - 1;
    }
    ((linear + day_len - (world_time % DAY_TICKS) as u32) % day_len) as u16
}

pub(crate) fn display_time(world_time: u64, day_phase_offset: u16, season_offset: u32) -> u64 {
    u64::from(crate::rules::environment::effective_day_phase_at(
        world_time,
        day_phase_offset,
        season_offset,
    ))
}

pub(crate) fn parse_slash_command(raw: &str) -> Result<SlashCommand, &'static str> {
    let Some(body) = raw.strip_prefix('/') else {
        return Err("Not a slash command.");
    };
    let parts: Vec<&str> = body.split_whitespace().collect();
    let Some((&head, args)) = parts.split_first() else {
        return Err("Empty command. Type /help for available commands.");
    };
    match head.to_ascii_lowercase().as_str() {
        "help" => {
            if !args.is_empty() {
                return Err("Usage: /help");
            }
            Ok(SlashCommand::Help)
        }
        "time" => parse_time(args),
        "weather" => parse_weather(args),
        "difficulty" => parse_difficulty(args),
        "dimension" => parse_dimension_command(args),
        "give" => parse_give(args),
        "tp" => parse_tp(args),
        _ => Err("Unknown command. Type /help for available commands."),
    }
}

fn parse_time(args: &[&str]) -> Result<SlashCommand, &'static str> {
    match args {
        [sub] if sub.eq_ignore_ascii_case("query") => Ok(SlashCommand::TimeQuery),
        [sub, value] if sub.eq_ignore_ascii_case("set") => {
            let ticks = match value.to_ascii_lowercase().as_str() {
                "day" => 1_000,
                "noon" => 6_000,
                "night" => 13_000,
                "midnight" => 18_000,
                other => other
                    .parse::<u64>()
                    .map_err(|_| "Usage: /time set <day|noon|night|midnight|ticks>")?,
            };
            Ok(SlashCommand::TimeSet(ticks % DAY_TICKS))
        }
        _ => Err("Usage: /time set <day|noon|night|midnight|ticks> | /time query"),
    }
}

fn parse_weather(args: &[&str]) -> Result<SlashCommand, &'static str> {
    let [kind] = args else {
        return Err("Usage: /weather <clear|rain|thunder>");
    };
    match kind.to_ascii_lowercase().as_str() {
        "clear" => Ok(SlashCommand::Weather(Weather::Clear)),
        "rain" => Ok(SlashCommand::Weather(Weather::Rain)),
        "thunder" => Ok(SlashCommand::Weather(Weather::Thunder)),
        _ => Err("Usage: /weather <clear|rain|thunder>"),
    }
}

fn parse_difficulty(args: &[&str]) -> Result<SlashCommand, &'static str> {
    const USAGE: &str = "Usage: /difficulty [peaceful|easy|normal|hard]";
    match args {
        [] => Ok(SlashCommand::DifficultyQuery),
        [level] => match level.to_ascii_lowercase().as_str() {
            "peaceful" => Ok(SlashCommand::Difficulty(SurvivalDifficulty::Peaceful)),
            "easy" => Ok(SlashCommand::Difficulty(SurvivalDifficulty::Easy)),
            "normal" => Ok(SlashCommand::Difficulty(SurvivalDifficulty::Normal)),
            "hard" => Ok(SlashCommand::Difficulty(SurvivalDifficulty::Hard)),
            _ => Err(USAGE),
        },
        _ => Err(USAGE),
    }
}

fn parse_dimension(raw: &str) -> Option<Dimension> {
    let normalized = raw.to_ascii_lowercase();
    let name = normalized
        .strip_prefix("mornlea:")
        .unwrap_or(normalized.as_str());
    match name {
        "overworld" => Some(Dimension::OVERWORLD),
        "depths" => Some(Dimension::DEPTHS),
        _ => None,
    }
}

pub(crate) fn dimension_label(dimension: Dimension) -> &'static str {
    if dimension == Dimension::DEPTHS {
        "depths"
    } else {
        "overworld"
    }
}

fn parse_dimension_command(args: &[&str]) -> Result<SlashCommand, &'static str> {
    const USAGE: &str = "Usage: /dimension [overworld|depths]";
    match args {
        [] => Ok(SlashCommand::DimensionQuery),
        [raw] => parse_dimension(raw)
            .map(SlashCommand::DimensionSwitch)
            .ok_or(USAGE),
        _ => Err(USAGE),
    }
}

fn parse_give(args: &[&str]) -> Result<SlashCommand, &'static str> {
    let (item_arg, count_arg) = match args {
        [item] => (*item, None),
        [item, count] => (*item, Some(*count)),
        _ => return Err("Usage: /give <item_id_or_name> [count]"),
    };
    let item = resolve_item(item_arg).ok_or("Unknown item ID or name.")?;
    let count = match count_arg {
        None => 1u8,
        Some(raw) => raw
            .parse::<u8>()
            .map_err(|_| "Item count must be between 1 and the stack limit.")?,
    };
    let durability = domain::durability_max(item).unwrap_or(0);
    let validated = domain::ItemStack::try_new(item, count, durability)
        .map_err(|_| "Item count exceeds the valid stack limit.")?;
    Ok(SlashCommand::Give(ItemStack {
        item: validated.item(),
        count: validated.count(),
        durability: validated.durability(),
    }))
}

fn parse_tp(args: &[&str]) -> Result<SlashCommand, &'static str> {
    const USAGE: &str = "Usage: /tp [overworld|depths] <x> <y> <z>";
    let (dimension, [x_raw, y_raw, z_raw]) = match args {
        [x, y, z] => (None, [*x, *y, *z]),
        [dim, x, y, z] => (Some(parse_dimension(dim).ok_or(USAGE)?), [*x, *y, *z]),
        _ => return Err(USAGE),
    };
    let x = x_raw.parse::<f32>().map_err(|_| USAGE)?;
    let y = y_raw.parse::<f32>().map_err(|_| USAGE)?;
    let z = z_raw.parse::<f32>().map_err(|_| USAGE)?;
    if !x.is_finite()
        || !y.is_finite()
        || !z.is_finite()
        || !(-MAX_HORIZONTAL_COORD..=MAX_HORIZONTAL_COORD).contains(&x)
        || !(MIN_TELEPORT_Y..=MAX_TELEPORT_Y).contains(&y)
        || !(-MAX_HORIZONTAL_COORD..=MAX_HORIZONTAL_COORD).contains(&z)
    {
        return Err("Teleport coordinates out of bounds.");
    }
    let position = FiniteVec3::try_new([x, y, z]).map_err(|_| "Invalid teleport coordinates.")?;
    Ok(SlashCommand::Teleport {
        dimension,
        position,
    })
}

fn resolve_item(raw: &str) -> Option<u16> {
    if let Ok(id) = raw.parse::<u16>() {
        return domain::item_stack_limit(id).map(|_| id);
    }
    let normalized = raw
        .strip_prefix("mornlea:")
        .or_else(|| raw.strip_prefix("minecraft:"))
        .unwrap_or(raw)
        .to_ascii_lowercase();
    ITEM_NAMES
        .iter()
        .find(|(_, name)| *name == normalized)
        .map(|(id, _)| *id)
}

pub(crate) fn item_label(item: u16) -> &'static str {
    ITEM_NAMES
        .iter()
        .find(|(id, _)| *id == item)
        .map_or("item", |(_, name)| *name)
}

fn bounded_speech(mut text: String) -> SpeechText {
    text = text.trim().replace(['\r', '\n', '\t'], " ");
    if text.len() > 256 {
        let mut end = 256;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text = text.trim_end().to_owned();
    }
    SpeechText::try_from_canonical(text).unwrap_or_else(|_| {
        SpeechText::try_from_canonical("Command executed.".to_owned()).expect("valid fallback")
    })
}

const ITEM_NAMES: &[(u16, &str)] = &[
    (ITEM_STONE, "stone"),
    (ITEM_DIRT, "dirt"),
    (ITEM_GRASS, "grass"),
    (ITEM_STONE_BRICK, "stone_brick"),
    (ITEM_COAL, "coal"),
    (ITEM_RAW_IRON, "raw_iron"),
    (ITEM_IRON_INGOT, "iron_ingot"),
    (ITEM_FURNACE, "furnace"),
    (ITEM_IRON_BLOCK, "iron_block"),
    (ITEM_STONE_PICKAXE, "stone_pickaxe"),
    (ITEM_IRON_PICKAXE, "iron_pickaxe"),
    (ITEM_CHEST, "chest"),
    (ITEM_LIGHT_BLOCK, "light_block"),
    (ITEM_COBBLESTONE, "cobblestone"),
    (ITEM_SMOOTH_STONE, "smooth_stone"),
    (ITEM_SAND, "sand"),
    (ITEM_GRAVEL, "gravel"),
    (ITEM_OAK_LOG, "oak_log"),
    (ITEM_OAK_PLANKS, "oak_planks"),
    (ITEM_LEAVES, "leaves"),
    (ITEM_GLASS, "glass"),
    (ITEM_BRICK, "brick"),
    (ITEM_WHITE_WOOL, "white_wool"),
    (ITEM_ROOF_TILE, "roof_tile"),
    (ITEM_CLAY, "clay"),
    (ITEM_SNOW_BLOCK, "snow_block"),
    (ITEM_MOSSY_COBBLESTONE, "mossy_cobblestone"),
    (ITEM_STONE_HOE, "stone_hoe"),
    (ITEM_IRON_HOE, "iron_hoe"),
    (ITEM_WHEAT_SEEDS, "wheat_seeds"),
    (ITEM_WHEAT, "wheat"),
    (ITEM_BREAD, "bread"),
    (ITEM_STICK, "stick"),
    (ITEM_WORKBENCH, "workbench"),
    (ITEM_BONE_MEAL, "bone_meal"),
    (ITEM_POTATO, "potato"),
    (ITEM_CARROT, "carrot"),
    (ITEM_POISONOUS_POTATO, "poisonous_potato"),
    (ITEM_DOOR, "door"),
    (ITEM_TORCH, "torch"),
    (ITEM_ROTTEN_FLESH, "rotten_flesh"),
    (ITEM_BED, "bed"),
    (ITEM_WOODEN_SWORD, "wooden_sword"),
    (ITEM_STONE_SWORD, "stone_sword"),
    (ITEM_IRON_SWORD, "iron_sword"),
    (ITEM_RAW_BEEF, "raw_beef"),
    (ITEM_COOKED_BEEF, "cooked_beef"),
    (ITEM_EMPTY_BUCKET, "empty_bucket"),
    (ITEM_WATER_BUCKET, "water_bucket"),
    (ITEM_SAPLING, "sapling"),
    (ITEM_IRON_HELMET, "iron_helmet"),
    (ITEM_IRON_CHESTPLATE, "iron_chestplate"),
    (ITEM_IRON_LEGGINGS, "iron_leggings"),
    (ITEM_IRON_BOOTS, "iron_boots"),
    (ITEM_BOW, "bow"),
    (ITEM_ARROW, "arrow"),
    (ITEM_BONE, "bone"),
    (ITEM_STONE_SHOVEL, "stone_shovel"),
    (ITEM_IRON_SHOVEL, "iron_shovel"),
    (ITEM_SHEARS, "shears"),
    (ITEM_FLINT, "flint"),
    (ITEM_FEATHER, "feather"),
    (ITEM_DEEPSLATE, "deepslate"),
    (ITEM_COBBLED_DEEPSLATE, "cobbled_deepslate"),
    (ITEM_RAW_COPPER, "raw_copper"),
    (ITEM_COPPER_INGOT, "copper_ingot"),
    (ITEM_RAW_GOLD, "raw_gold"),
    (ITEM_GOLD_INGOT, "gold_ingot"),
    (ITEM_REDSTONE, "redstone"),
    (ITEM_LAPIS_LAZULI, "lapis_lazuli"),
    (ITEM_DIAMOND, "diamond"),
    (ITEM_BIRCH_LOG, "birch_log"),
    (ITEM_SPRUCE_LOG, "spruce_log"),
    (ITEM_JUNGLE_LOG, "jungle_log"),
    (ITEM_ACACIA_LOG, "acacia_log"),
    (ITEM_BIRCH_PLANKS, "birch_planks"),
    (ITEM_SPRUCE_PLANKS, "spruce_planks"),
    (ITEM_JUNGLE_PLANKS, "jungle_planks"),
    (ITEM_ACACIA_PLANKS, "acacia_planks"),
    (ITEM_BIRCH_LEAVES, "birch_leaves"),
    (ITEM_SPRUCE_LEAVES, "spruce_leaves"),
    (ITEM_JUNGLE_LEAVES, "jungle_leaves"),
    (ITEM_ACACIA_LEAVES, "acacia_leaves"),
    (ITEM_BIRCH_SAPLING, "birch_sapling"),
    (ITEM_SPRUCE_SAPLING, "spruce_sapling"),
    (ITEM_JUNGLE_SAPLING, "jungle_sapling"),
    (ITEM_ACACIA_SAPLING, "acacia_sapling"),
    (ITEM_DANDELION, "dandelion"),
    (ITEM_POPPY, "poppy"),
    (ITEM_BLUE_ORCHID, "blue_orchid"),
    (ITEM_ALLIUM, "allium"),
    (ITEM_AZURE_BLUET, "azure_bluet"),
    (ITEM_OXEYE_DAISY, "oxeye_daisy"),
    (ITEM_CORNFLOWER, "cornflower"),
    (ITEM_LILY_OF_THE_VALLEY, "lily_of_the_valley"),
    (ITEM_FERN, "fern"),
    (ITEM_SUGAR_CANE, "sugar_cane"),
    (ITEM_CACTUS, "cactus"),
    (ITEM_BROWN_MUSHROOM, "brown_mushroom"),
    (ITEM_RED_MUSHROOM, "red_mushroom"),
    (ITEM_PUMPKIN, "pumpkin"),
    (ITEM_MELON, "melon"),
    (ITEM_MELON_SLICE, "melon_slice"),
    (ITEM_OAK_STAIRS, "oak_stairs"),
    (ITEM_COBBLESTONE_STAIRS, "cobblestone_stairs"),
    (ITEM_OAK_SLAB, "oak_slab"),
    (ITEM_COBBLESTONE_SLAB, "cobblestone_slab"),
    (ITEM_OAK_FENCE, "oak_fence"),
    (ITEM_OAK_FENCE_GATE, "oak_fence_gate"),
    (ITEM_OAK_TRAPDOOR, "oak_trapdoor"),
    (ITEM_LADDER, "ladder"),
    (ITEM_COBBLESTONE_WALL, "cobblestone_wall"),
    (ITEM_GLASS_PANE, "glass_pane"),
    (ITEM_IRON_BARS, "iron_bars"),
    (ITEM_WHITE_CARPET, "white_carpet"),
    (ITEM_LAVA_BUCKET, "lava_bucket"),
    (ITEM_OBSIDIAN, "obsidian"),
    (ITEM_BASALT, "basalt"),
    (ITEM_SOUL_SOIL, "soul_soil"),
    (ITEM_BLUE_ICE, "blue_ice"),
    (ITEM_RED_SAND, "red_sand"),
    (ITEM_WHITE_CONCRETE_POWDER, "white_concrete_powder"),
    (ITEM_WHITE_CONCRETE, "white_concrete"),
    (ITEM_ANVIL, "anvil"),
    (ITEM_CHIPPED_ANVIL, "chipped_anvil"),
    (ITEM_DAMAGED_ANVIL, "damaged_anvil"),
    (ITEM_DRAGON_EGG, "dragon_egg"),
    (ITEM_POINTED_DRIPSTONE, "pointed_dripstone"),
];

#[cfg(test)]
mod tests;
