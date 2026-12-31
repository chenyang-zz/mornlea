use crate::blocks::{BlockId, DyeColor, WoodSpecies, block_id};
use crate::items::{
    ITEM_DIAMOND_AXE, ITEM_DIAMOND_HOE, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL,
    ITEM_DIAMOND_SWORD, ITEM_GOLDEN_AXE, ITEM_GOLDEN_HOE, ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL,
    ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL,
    ITEM_IRON_SWORD, ITEM_SHEARS, ITEM_STONE_AXE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE, ITEM_WOODEN_PICKAXE,
    ITEM_WOODEN_SHOVEL, ITEM_WOODEN_SWORD,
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
    Diamond = 3,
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

const fn build_table() -> [BlockMiningSpec; BlockId::COUNT] {
    let mut table = [BlockMiningSpec::UNBREAKABLE; BlockId::COUNT];
    table[BlockId::Stone.index()] =
        BlockMiningSpec::starter_hand_harvestable(1.5, ToolKind::Pickaxe);
    table[BlockId::Dirt.index()] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[BlockId::Grass.index()] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[BlockId::StoneBrick.index()] =
        BlockMiningSpec::required(1.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CoalOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::IronOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::Furnace.index()] =
        BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::IronBlock.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::Chest.index()] = BlockMiningSpec::basic(2.5, ToolKind::Axe);
    table[BlockId::LightBlock.index()] = BlockMiningSpec::basic(0.3, ToolKind::None);
    table[BlockId::Cobblestone.index()] =
        BlockMiningSpec::starter_hand_harvestable(2.0, ToolKind::Pickaxe);
    table[BlockId::SmoothStone.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Sand.index()] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[BlockId::Gravel.index()] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    let leaves_spec = BlockMiningSpec {
        hardness: 0.2,
        preferred_tool: ToolKind::Hoe,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: true,
        drops_without_silk_touch: false,
    };
    let mut s = 0usize;
    while s < WoodSpecies::ALL.len() {
        let species = WoodSpecies::ALL[s];
        table[species.log_block().index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
        table[species.planks_block().index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
        table[species.leaves_block().index()] = leaves_spec;
        table[species.sapling_block().index()] = BlockMiningSpec::instant();
        s += 1;
    }
    table[BlockId::Glass.index()] = BlockMiningSpec {
        hardness: 0.3,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[BlockId::Brick.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::WhiteWool.index()] = BlockMiningSpec::basic(0.8, ToolKind::Shears);
    table[BlockId::RoofTile.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Clay.index()] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[BlockId::SnowBlock.index()] =
        BlockMiningSpec::required(0.2, ToolKind::Shovel, ToolTier::Hand);
    table[BlockId::MossyCobblestone.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Farmland.index()] = BlockMiningSpec::basic(0.6, ToolKind::Shovel);
    table[BlockId::Wheat.index()] = BlockMiningSpec::instant();
    table[BlockId::Workbench.index()] = BlockMiningSpec::basic(2.5, ToolKind::Axe);
    table[BlockId::Potato.index()] = BlockMiningSpec::instant();
    table[BlockId::Carrot.index()] = BlockMiningSpec::instant();
    table[BlockId::Door.index()] = BlockMiningSpec::basic(3.0, ToolKind::Axe);
    table[BlockId::Torch.index()] = BlockMiningSpec::instant();
    table[BlockId::Bed.index()] = BlockMiningSpec::basic(0.2, ToolKind::None);
    table[BlockId::ShortGrass.index()] = BlockMiningSpec::instant();
    table[BlockId::SnowLayer.index()] =
        BlockMiningSpec::required(0.1, ToolKind::Shovel, ToolTier::Hand);
    table[BlockId::Deepslate.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CobbledDeepslate.index()] =
        BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CopperOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::GoldOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::RedstoneOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::LapisOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::DiamondOre.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::DeepslateCoalOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::DeepslateIronOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::DeepslateCopperOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::DeepslateGoldOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::DeepslateRedstoneOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::DeepslateLapisOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::DeepslateDiamondOre.index()] =
        BlockMiningSpec::required(4.5, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::Dandelion.index()] = BlockMiningSpec::instant();
    table[BlockId::Poppy.index()] = BlockMiningSpec::instant();
    table[BlockId::BlueOrchid.index()] = BlockMiningSpec::instant();
    table[BlockId::Allium.index()] = BlockMiningSpec::instant();
    table[BlockId::AzureBluet.index()] = BlockMiningSpec::instant();
    table[BlockId::OxeyeDaisy.index()] = BlockMiningSpec::instant();
    table[BlockId::Cornflower.index()] = BlockMiningSpec::instant();
    table[BlockId::LilyOfTheValley.index()] = BlockMiningSpec::instant();
    table[BlockId::Fern.index()] = BlockMiningSpec::instant();
    table[BlockId::TallGrass.index()] = BlockMiningSpec::instant();
    table[BlockId::LargeFern.index()] = BlockMiningSpec::instant();
    table[BlockId::SugarCane.index()] = BlockMiningSpec::instant();
    table[BlockId::Cactus.index()] = BlockMiningSpec::basic(0.4, ToolKind::None);
    table[BlockId::BrownMushroom.index()] = BlockMiningSpec::instant();
    table[BlockId::RedMushroom.index()] = BlockMiningSpec::instant();
    table[BlockId::Pumpkin.index()] = BlockMiningSpec::basic(1.0, ToolKind::Axe);
    table[BlockId::Melon.index()] = BlockMiningSpec::basic(1.0, ToolKind::Axe);
    table[BlockId::OakStairs.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[BlockId::CobblestoneStairs.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::OakSlab.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[BlockId::CobblestoneSlab.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::OakFence.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[BlockId::OakFenceGate.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[BlockId::OakTrapdoor.index()] = BlockMiningSpec::basic(3.0, ToolKind::Axe);
    table[BlockId::Ladder.index()] = BlockMiningSpec::basic(0.4, ToolKind::Axe);
    table[BlockId::CobblestoneWall.index()] =
        BlockMiningSpec::required(2.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::GlassPane.index()] = BlockMiningSpec {
        hardness: 0.3,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[BlockId::IronBars.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::WhiteCarpet.index()] = BlockMiningSpec::basic(0.1, ToolKind::None);
    table[BlockId::Obsidian.index()] =
        BlockMiningSpec::required(50.0, ToolKind::Pickaxe, ToolTier::Diamond);
    table[BlockId::Basalt.index()] =
        BlockMiningSpec::required(1.25, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::SoulSoil.index()] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[BlockId::BlueIce.index()] = BlockMiningSpec {
        hardness: 2.8,
        preferred_tool: ToolKind::Pickaxe,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[BlockId::Fire.index()] = BlockMiningSpec {
        hardness: 0.0,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[BlockId::Sandstone.index()] =
        BlockMiningSpec::required(0.8, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CoalBlock.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CopperBlock.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::GoldBlock.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::RedstoneBlock.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::LapisBlock.index()] =
        BlockMiningSpec::required(3.0, ToolKind::Pickaxe, ToolTier::Stone);
    table[BlockId::DiamondBlock.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Iron);
    table[BlockId::Glowstone.index()] = BlockMiningSpec::basic(0.3, ToolKind::None);
    table[BlockId::EnchantingTable.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Bookshelf.index()] = BlockMiningSpec::basic(1.5, ToolKind::Axe);
    table[BlockId::Lantern.index()] =
        BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Campfire.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    let mut c = 0usize;
    while c < DyeColor::NON_WHITE.len() {
        let color = DyeColor::NON_WHITE[c];
        table[color.wool_block().index()] = BlockMiningSpec::basic(0.8, ToolKind::Shears);
        table[color.bed_block().index()] = BlockMiningSpec::basic(0.2, ToolKind::None);
        c += 1;
    }
    table[BlockId::Anvil.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::ChippedAnvil.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::DamagedAnvil.index()] =
        BlockMiningSpec::required(5.0, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Barrel.index()] = BlockMiningSpec::basic(2.5, ToolKind::Axe);
    table[BlockId::Composter.index()] = BlockMiningSpec::basic(0.6, ToolKind::Axe);
    table[BlockId::OakSign.index()] = BlockMiningSpec::basic(1.0, ToolKind::Axe);
    table[BlockId::OakWallSign.index()] = BlockMiningSpec::basic(1.0, ToolKind::Axe);
    table[BlockId::RedSand.index()] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[BlockId::WhiteConcretePowder.index()] = BlockMiningSpec::basic(0.5, ToolKind::Shovel);
    table[BlockId::WhiteConcrete.index()] =
        BlockMiningSpec::required(1.8, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::DragonEgg.index()] = BlockMiningSpec::basic(3.0, ToolKind::None);
    table[BlockId::PointedDripstone.index()] =
        BlockMiningSpec::required(1.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::SoulFire.index()] = BlockMiningSpec {
        hardness: 0.0,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        drops_without_silk_touch: false,
    };
    table[BlockId::Netherrack.index()] =
        BlockMiningSpec::required(0.4, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::Tnt.index()] = BlockMiningSpec::instant();
    table[BlockId::RedstoneTorch.index()] = BlockMiningSpec::instant();
    table[BlockId::SeaLantern.index()] = BlockMiningSpec::basic(0.3, ToolKind::None);
    table[BlockId::JackOLantern.index()] = BlockMiningSpec::basic(1.0, ToolKind::Axe);
    table[BlockId::SoulTorch.index()] = BlockMiningSpec::instant();
    table[BlockId::SoulLantern.index()] =
        BlockMiningSpec::required(3.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::SoulCampfire.index()] = BlockMiningSpec::basic(2.0, ToolKind::Axe);
    table[BlockId::RedstoneLamp.index()] = BlockMiningSpec::basic(0.3, ToolKind::None);
    table[BlockId::Shroomlight.index()] = BlockMiningSpec::basic(1.0, ToolKind::Hoe);
    table[BlockId::MagmaBlock.index()] =
        BlockMiningSpec::required(0.5, ToolKind::Pickaxe, ToolTier::Hand);
    table[BlockId::CryingObsidian.index()] =
        BlockMiningSpec::required(50.0, ToolKind::Pickaxe, ToolTier::Diamond);
    table
}

const BLOCK_MINING_SPECS: [BlockMiningSpec; BlockId::COUNT] = build_table();

#[derive(Clone, Copy)]
struct ToolSpec {
    kind: ToolKind,
    tier: ToolTier,
    speed: f32,
    damage_per_block: u16,
    sword: bool,
}

const fn make_tool(kind: ToolKind, tier: ToolTier, speed: f32) -> ToolSpec {
    ToolSpec {
        kind,
        tier,
        speed,
        damage_per_block: 1,
        sword: false,
    }
}

const fn tool_spec(item: u16) -> ToolSpec {
    match item {
        ITEM_WOODEN_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Hand, 2.0),
        ITEM_STONE_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Stone, 4.0),
        ITEM_IRON_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Hand, 12.0),
        ITEM_DIAMOND_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_HOE => make_tool(ToolKind::Hoe, ToolTier::Hand, 2.0),
        ITEM_STONE_HOE => make_tool(ToolKind::Hoe, ToolTier::Stone, 4.0),
        ITEM_IRON_HOE => make_tool(ToolKind::Hoe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_HOE => make_tool(ToolKind::Hoe, ToolTier::Hand, 12.0),
        ITEM_DIAMOND_HOE => make_tool(ToolKind::Hoe, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Hand, 2.0),
        ITEM_STONE_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Stone, 4.0),
        ITEM_IRON_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Hand, 12.0),
        ITEM_DIAMOND_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_AXE => make_tool(ToolKind::Axe, ToolTier::Hand, 2.0),
        ITEM_STONE_AXE => make_tool(ToolKind::Axe, ToolTier::Stone, 4.0),
        ITEM_IRON_AXE => make_tool(ToolKind::Axe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_AXE => make_tool(ToolKind::Axe, ToolTier::Hand, 12.0),
        ITEM_DIAMOND_AXE => make_tool(ToolKind::Axe, ToolTier::Diamond, 8.0),
        ITEM_SHEARS => make_tool(ToolKind::Shears, ToolTier::Hand, 5.0),
        ITEM_WOODEN_SWORD | ITEM_STONE_SWORD | ITEM_IRON_SWORD | ITEM_GOLDEN_SWORD
        | ITEM_DIAMOND_SWORD => ToolSpec {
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
    match block_id(block) {
        Some(id) => BLOCK_MINING_SPECS[id.index()],
        None => BlockMiningSpec::UNBREAKABLE,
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
