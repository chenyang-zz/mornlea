use crate::blocks::{
    BLOCK_ID_MAX, COBBLED_DEEPSLATE, COBBLESTONE, COPPER_ORE, DEEPSLATE, DEEPSLATE_COAL_ORE,
    DEEPSLATE_COPPER_ORE, DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE,
    DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, GOLD_ORE, LAPIS_ORE, REDSTONE_ORE,
    STONE,
};
use crate::items::{
    ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_SHEARS,
    ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolKind {
    None,
    Pickaxe,
    Hoe,
    Shovel,
    Axe,
    Shears,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ToolTier {
    Hand = 0,
    Stone = 1,
    Iron = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockMiningSpec {
    pub hardness: f32,
    pub preferred_tool: ToolKind,
    pub requires_tool: bool,
    pub min_tier: ToolTier,
    pub sword_efficient: bool,
    pub drops_without_silk_touch: bool,
}

impl BlockMiningSpec {
    pub const UNBREAKABLE: Self = Self {
        hardness: -1.0,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };

    const fn instant() -> Self {
        Self {
            hardness: 0.0,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            min_tier: ToolTier::Hand,
            sword_efficient: false,
            drops_without_silk_touch: true,
        }
    }

    const fn basic(hardness: f32, preferred_tool: ToolKind) -> Self {
        Self {
            hardness,
            preferred_tool,
            requires_tool: false,
            min_tier: ToolTier::Hand,
            sword_efficient: false,
            drops_without_silk_touch: true,
        }
    }

    const fn starter_hand_harvestable(hardness: f32, preferred_tool: ToolKind) -> Self {
        Self::basic(hardness, preferred_tool)
    }

    const fn required(hardness: f32, preferred_tool: ToolKind, min_tier: ToolTier) -> Self {
        Self {
            hardness,
            preferred_tool,
            requires_tool: true,
            min_tier,
            sword_efficient: false,
            drops_without_silk_touch: true,
        }
    }
}

const fn build_table() -> [BlockMiningSpec; BLOCK_ID_MAX as usize] {
    let mut table = [BlockMiningSpec::UNBREAKABLE; BLOCK_ID_MAX as usize];
    table[STONE as usize] = BlockMiningSpec::starter_hand_harvestable(1.5, ToolKind::Pickaxe);
    table[3] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[4] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[6] = BlockMiningSpec::required(1.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[7] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[8] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[9] = BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[10] = BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[11] = BlockMiningSpec::basic(2.5, ToolKind::Axe);
    table[12] = BlockMiningSpec::basic(0.3, ToolKind::None);
    table[COBBLESTONE as usize] = BlockMiningSpec::starter_hand_harvestable(2.0, ToolKind::Pickaxe);
    table[14] = BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[15] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[16] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[17] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[18] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[19] = BlockMiningSpec {
        hardness: 0.2,
        preferred_tool: ToolKind::Hoe,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: true,
        drops_without_silk_touch: false,
    };
    table[20] = BlockMiningSpec {
        hardness: 0.3,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[21] = BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[22] = BlockMiningSpec::basic(0.8, ToolKind::Shears);
    table[23] = BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[24] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[25] = BlockMiningSpec::required(0.2, ToolKind::Shovel, ToolTier::Hand);
    table[26] = BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[35] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[36] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    let mut id = 37;
    while id <= 44 {
        table[id] = BlockMiningSpec::instant();
        id += 1;
    }
    table[45] = BlockMiningSpec::basic(2.5, ToolKind::Axe);
    let mut id = 46;
    while id <= 61 {
        table[id] = BlockMiningSpec::instant();
        id += 1;
    }
    let mut id = 62;
    while id <= 70 {
        table[id] = BlockMiningSpec::basic(3.0, ToolKind::Axe);
        id += 1;
    }
    let mut id = 71;
    while id <= 75 {
        table[id] = BlockMiningSpec::instant();
        id += 1;
    }
    let mut id = 76;
    while id <= 83 {
        table[id] = BlockMiningSpec::basic(0.2, ToolKind::None);
        id += 1;
    }
    table[84] = BlockMiningSpec::instant();
    let mut id = 85;
    while id <= 88 {
        table[id] = BlockMiningSpec::required(0.1, ToolKind::Shovel, ToolTier::Hand);
        id += 1;
    }
    table[89] = BlockMiningSpec::instant();
    table[DEEPSLATE as usize] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[COBBLED_DEEPSLATE as usize] =
        BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[COPPER_ORE as usize] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[GOLD_ORE as usize] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[REDSTONE_ORE as usize] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[LAPIS_ORE as usize] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[DIAMOND_ORE as usize] = BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[DEEPSLATE_COAL_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[DEEPSLATE_IRON_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[DEEPSLATE_COPPER_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[DEEPSLATE_GOLD_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table[DEEPSLATE_REDSTONE_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table[DEEPSLATE_LAPIS_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[DEEPSLATE_DIAMOND_ORE as usize] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table
}

const BLOCK_MINING_SPECS: [BlockMiningSpec; BLOCK_ID_MAX as usize] = build_table();

#[derive(Clone, Copy)]
struct ToolSpec {
    kind: ToolKind,
    tier: ToolTier,
    speed: f32,
    damage_per_block: u16,
    sword: bool,
}

const fn tool_spec(item: u16) -> ToolSpec {
    match item {
        ITEM_STONE_PICKAXE => ToolSpec {
            kind: ToolKind::Pickaxe,
            tier: ToolTier::Stone,
            speed: 4.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_IRON_PICKAXE => ToolSpec {
            kind: ToolKind::Pickaxe,
            tier: ToolTier::Iron,
            speed: 6.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_STONE_HOE => ToolSpec {
            kind: ToolKind::Hoe,
            tier: ToolTier::Stone,
            speed: 4.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_IRON_HOE => ToolSpec {
            kind: ToolKind::Hoe,
            tier: ToolTier::Iron,
            speed: 6.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_STONE_SHOVEL => ToolSpec {
            kind: ToolKind::Shovel,
            tier: ToolTier::Stone,
            speed: 4.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_IRON_SHOVEL => ToolSpec {
            kind: ToolKind::Shovel,
            tier: ToolTier::Iron,
            speed: 6.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_SHEARS => ToolSpec {
            kind: ToolKind::Shears,
            tier: ToolTier::Hand,
            speed: 5.0,
            damage_per_block: 1,
            sword: false,
        },
        ITEM_WOODEN_SWORD | ITEM_STONE_SWORD | ITEM_IRON_SWORD => ToolSpec {
            kind: ToolKind::None,
            tier: ToolTier::Hand,
            speed: 1.0,
            damage_per_block: 2,
            sword: true,
        },
        _ => ToolSpec {
            kind: ToolKind::None,
            tier: ToolTier::Hand,
            speed: 1.0,
            damage_per_block: 0,
            sword: false,
        },
    }
}

pub const fn block_mining_spec(block: u16) -> BlockMiningSpec {
    if (block as usize) < BLOCK_MINING_SPECS.len() {
        BLOCK_MINING_SPECS[block as usize]
    } else {
        BlockMiningSpec::UNBREAKABLE
    }
}

pub const fn tool_speed(block: u16, held: u16) -> f32 {
    let spec = block_mining_spec(block);
    let tool = tool_spec(held);
    if tool.sword && spec.sword_efficient {
        return 1.5;
    }
    if matches!(spec.preferred_tool, ToolKind::None) {
        return 1.0;
    }
    if tool.kind as u8 == spec.preferred_tool as u8 {
        tool.speed
    } else {
        1.0
    }
}

pub const fn has_correct_tool_for_drops(block: u16, held: u16) -> bool {
    let spec = block_mining_spec(block);
    if spec.hardness < 0.0 {
        return false;
    }
    if !spec.requires_tool {
        return true;
    }
    let tool = tool_spec(held);
    tool.kind as u8 == spec.preferred_tool as u8 && (tool.tier as u8) >= (spec.min_tier as u8)
}

pub const fn mining_tool_wear(block: u16, held: u16) -> u16 {
    let spec = block_mining_spec(block);
    if spec.hardness <= 0.0 {
        return 0;
    }
    tool_spec(held).damage_per_block
}

pub fn destroy_speed(tool_speed: f32, eye_in_water: bool, on_ground: bool) -> f32 {
    let mut speed = tool_speed;
    if eye_in_water {
        speed *= 0.2;
    }
    if !on_ground {
        speed /= 5.0;
    }
    speed
}

pub fn destroy_progress(hardness: f32, harvest: bool, destroy_speed: f32) -> f32 {
    if hardness < 0.0 {
        return 0.0;
    }
    if hardness == 0.0 {
        return if destroy_speed > 0.0 { 1.0 } else { 0.0 };
    }
    destroy_speed / hardness / if harvest { 30.0 } else { 100.0 }
}

pub fn crack_stage(progress: f32) -> u8 {
    ((progress * 10.0) as u8).min(9)
}
