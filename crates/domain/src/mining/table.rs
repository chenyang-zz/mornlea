use crate::blocks::{BlockId, DyeColor, WoodSpecies, block_id};
use crate::items::{
    ITEM_DIAMOND_AXE, ITEM_DIAMOND_HOE, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL,
    ITEM_DIAMOND_SWORD, ITEM_GOLDEN_AXE, ITEM_GOLDEN_HOE, ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL,
    ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL,
    ITEM_IRON_SWORD, ITEM_SHEARS, ITEM_STONE_AXE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE,
    ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE, ITEM_WOODEN_PICKAXE,
    ITEM_WOODEN_SHOVEL, ITEM_WOODEN_SWORD,
};

use super::step::MiningMode;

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
    Wood = 1,
    Stone = 2,
    Iron = 3,
    Diamond = 4,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockMiningSpec {
    pub hardness: f32,
    pub preferred_tool: ToolKind,
    pub requires_tool: bool,
    pub min_tier: ToolTier,
    pub sword_efficient: bool,
    pub shears_speed: f32,
    pub drops_without_silk_touch: bool,
}

impl BlockMiningSpec {
    pub const UNBREAKABLE: Self = Self {
        hardness: -1.0,
        preferred_tool: ToolKind::None,
        requires_tool: false,
        min_tier: ToolTier::Hand,
        sword_efficient: false,
        shears_speed: 1.0,
        drops_without_silk_touch: false,
    };

    const fn instant() -> Self {
        Self {
            hardness: 0.0,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            min_tier: ToolTier::Hand,
            sword_efficient: false,
            shears_speed: 1.0,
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
            shears_speed: 1.0,
            drops_without_silk_touch: true,
        }
    }

    const fn required(hardness: f32, preferred_tool: ToolKind, min_tier: ToolTier) -> Self {
        Self {
            hardness,
            preferred_tool,
            requires_tool: true,
            min_tier,
            sword_efficient: false,
            shears_speed: 1.0,
            drops_without_silk_touch: true,
        }
    }

    const fn wool() -> Self {
        Self {
            shears_speed: 5.0,
            ..Self::basic(0.8, ToolKind::Shears)
        }
    }

    const fn axe_sword(hardness: f32) -> Self {
        Self {
            sword_efficient: true,
            ..Self::basic(hardness, ToolKind::Axe)
        }
    }

    const fn silk_only(mut self) -> Self {
        self.drops_without_silk_touch = false;
        self
    }
}

const fn build_table() -> [BlockMiningSpec; BlockId::COUNT] {
    use BlockMiningSpec as Spec;
    use ToolKind as Tool;
    use ToolTier as Tier;

    let mut table = [Spec::UNBREAKABLE; BlockId::COUNT];
    table[BlockId::Stone.index()] = Spec::required(1.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Dirt.index()] = Spec::basic(0.5, Tool::Shovel);
    table[BlockId::Grass.index()] = Spec::basic(0.6, Tool::Shovel);
    table[BlockId::StoneBrick.index()] = Spec::required(1.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CoalOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::IronOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::Furnace.index()] = Spec::required(3.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::IronBlock.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::Chest.index()] = Spec::basic(2.5, Tool::Axe);
    table[BlockId::LightBlock.index()] = Spec::basic(0.3, Tool::None);
    table[BlockId::Cobblestone.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::SmoothStone.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Sand.index()] = Spec::basic(0.5, Tool::Shovel);
    table[BlockId::Gravel.index()] = Spec::basic(0.6, Tool::Shovel);
    let leaves_spec = Spec {
        hardness: 0.2,
        preferred_tool: Tool::Hoe,
        requires_tool: false,
        min_tier: Tier::Hand,
        sword_efficient: true,
        shears_speed: 15.0,
        drops_without_silk_touch: false,
    };
    let mut s = 0usize;
    while s < WoodSpecies::ALL.len() {
        let species = WoodSpecies::ALL[s];
        table[species.log_block().index()] = Spec::basic(2.0, Tool::Axe);
        table[species.planks_block().index()] = Spec::basic(2.0, Tool::Axe);
        table[species.leaves_block().index()] = leaves_spec;
        table[species.sapling_block().index()] = Spec::instant();
        s += 1;
    }
    table[BlockId::Glass.index()] = Spec::basic(0.3, Tool::None).silk_only();
    table[BlockId::Brick.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::WhiteWool.index()] = Spec::wool();
    table[BlockId::RoofTile.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Clay.index()] = Spec::basic(0.6, Tool::Shovel);
    table[BlockId::SnowBlock.index()] = Spec::required(0.2, Tool::Shovel, Tier::Wood);
    table[BlockId::MossyCobblestone.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Farmland.index()] = Spec::basic(0.6, Tool::Shovel);
    table[BlockId::Wheat.index()] = Spec::instant();
    table[BlockId::Workbench.index()] = Spec::basic(2.5, Tool::Axe);
    table[BlockId::Potato.index()] = Spec::instant();
    table[BlockId::Carrot.index()] = Spec::instant();
    table[BlockId::Door.index()] = Spec::basic(3.0, Tool::Axe);
    table[BlockId::Torch.index()] = Spec::instant();
    table[BlockId::Bed.index()] = Spec::basic(0.2, Tool::None);
    table[BlockId::ShortGrass.index()] = Spec::instant();
    table[BlockId::SnowLayer.index()] = Spec::required(0.1, Tool::Shovel, Tier::Wood);
    table[BlockId::Deepslate.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CobbledDeepslate.index()] = Spec::required(3.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CopperOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::GoldOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Iron);
    table[BlockId::RedstoneOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Iron);
    table[BlockId::LapisOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::DiamondOre.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Iron);
    table[BlockId::DeepslateCoalOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::DeepslateIronOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Stone);
    table[BlockId::DeepslateCopperOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Stone);
    table[BlockId::DeepslateGoldOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Iron);
    table[BlockId::DeepslateRedstoneOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Iron);
    table[BlockId::DeepslateLapisOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Stone);
    table[BlockId::DeepslateDiamondOre.index()] = Spec::required(4.5, Tool::Pickaxe, Tier::Iron);
    table[BlockId::Dandelion.index()] = Spec::instant();
    table[BlockId::Poppy.index()] = Spec::instant();
    table[BlockId::BlueOrchid.index()] = Spec::instant();
    table[BlockId::Allium.index()] = Spec::instant();
    table[BlockId::AzureBluet.index()] = Spec::instant();
    table[BlockId::OxeyeDaisy.index()] = Spec::instant();
    table[BlockId::Cornflower.index()] = Spec::instant();
    table[BlockId::LilyOfTheValley.index()] = Spec::instant();
    table[BlockId::Fern.index()] = Spec::instant();
    table[BlockId::TallGrass.index()] = Spec::instant();
    table[BlockId::LargeFern.index()] = Spec::instant();
    table[BlockId::SugarCane.index()] = Spec::instant();
    table[BlockId::Cactus.index()] = Spec::basic(0.4, Tool::None);
    table[BlockId::BrownMushroom.index()] = Spec::instant();
    table[BlockId::RedMushroom.index()] = Spec::instant();
    table[BlockId::Pumpkin.index()] = Spec::axe_sword(1.0);
    table[BlockId::Melon.index()] = Spec::axe_sword(1.0);
    table[BlockId::OakStairs.index()] = Spec::basic(2.0, Tool::Axe);
    table[BlockId::CobblestoneStairs.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::OakSlab.index()] = Spec::basic(2.0, Tool::Axe);
    table[BlockId::CobblestoneSlab.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::OakFence.index()] = Spec::basic(2.0, Tool::Axe);
    table[BlockId::OakFenceGate.index()] = Spec::basic(2.0, Tool::Axe);
    table[BlockId::OakTrapdoor.index()] = Spec::basic(3.0, Tool::Axe);
    table[BlockId::Ladder.index()] = Spec::basic(0.4, Tool::Axe);
    table[BlockId::CobblestoneWall.index()] = Spec::required(2.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::GlassPane.index()] = Spec::basic(0.3, Tool::None).silk_only();
    table[BlockId::IronBars.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::WhiteCarpet.index()] = Spec::basic(0.1, Tool::None);
    table[BlockId::Obsidian.index()] = Spec::required(50.0, Tool::Pickaxe, Tier::Diamond);
    table[BlockId::Basalt.index()] = Spec::required(1.25, Tool::Pickaxe, Tier::Wood);
    table[BlockId::SoulSoil.index()] = Spec::basic(0.5, Tool::Shovel);
    table[BlockId::BlueIce.index()] = Spec::basic(2.8, Tool::Pickaxe).silk_only();
    table[BlockId::Fire.index()] = Spec::instant().silk_only();
    table[BlockId::Sandstone.index()] = Spec::required(0.8, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CoalBlock.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CopperBlock.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::GoldBlock.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Iron);
    table[BlockId::RedstoneBlock.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::LapisBlock.index()] = Spec::required(3.0, Tool::Pickaxe, Tier::Stone);
    table[BlockId::DiamondBlock.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Iron);
    table[BlockId::Glowstone.index()] = Spec::basic(0.3, Tool::None);
    table[BlockId::EnchantingTable.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Bookshelf.index()] = Spec::basic(1.5, Tool::Axe);
    table[BlockId::Lantern.index()] = Spec::required(3.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Campfire.index()] = Spec::basic(2.0, Tool::Axe);
    let mut c = 0usize;
    while c < DyeColor::NON_WHITE.len() {
        let color = DyeColor::NON_WHITE[c];
        table[color.wool_block().index()] = Spec::wool();
        table[color.bed_block().index()] = Spec::basic(0.2, Tool::None);
        c += 1;
    }
    table[BlockId::Anvil.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::ChippedAnvil.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::DamagedAnvil.index()] = Spec::required(5.0, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Barrel.index()] = Spec::basic(2.5, Tool::Axe);
    table[BlockId::Composter.index()] = Spec::basic(0.6, Tool::Axe);
    table[BlockId::OakSign.index()] = Spec::basic(1.0, Tool::Axe);
    table[BlockId::OakWallSign.index()] = Spec::basic(1.0, Tool::Axe);
    table[BlockId::RedSand.index()] = Spec::basic(0.5, Tool::Shovel);
    table[BlockId::WhiteConcretePowder.index()] = Spec::basic(0.5, Tool::Shovel);
    table[BlockId::WhiteConcrete.index()] = Spec::required(1.8, Tool::Pickaxe, Tier::Wood);
    table[BlockId::DragonEgg.index()] = Spec::basic(3.0, Tool::None);
    table[BlockId::PointedDripstone.index()] = Spec::basic(1.5, Tool::Pickaxe);
    table[BlockId::SoulFire.index()] = Spec::instant().silk_only();
    table[BlockId::Netherrack.index()] = Spec::required(0.4, Tool::Pickaxe, Tier::Wood);
    table[BlockId::Tnt.index()] = Spec::instant();
    table[BlockId::RedstoneTorch.index()] = Spec::instant();
    table[BlockId::SeaLantern.index()] = Spec::basic(0.3, Tool::None);
    table[BlockId::JackOLantern.index()] = Spec::axe_sword(1.0);
    table[BlockId::SoulTorch.index()] = Spec::instant();
    table[BlockId::SoulLantern.index()] = Spec::required(3.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::SoulCampfire.index()] = Spec::basic(2.0, Tool::Axe);
    table[BlockId::RedstoneLamp.index()] = Spec::basic(0.3, Tool::None);
    table[BlockId::Shroomlight.index()] = Spec::basic(1.0, Tool::Hoe);
    table[BlockId::MagmaBlock.index()] = Spec::required(0.5, Tool::Pickaxe, Tier::Wood);
    table[BlockId::CryingObsidian.index()] = Spec::required(50.0, Tool::Pickaxe, Tier::Diamond);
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
    can_destroy_in_creative: bool,
}

const fn make_tool(kind: ToolKind, tier: ToolTier, speed: f32) -> ToolSpec {
    ToolSpec {
        kind,
        tier,
        speed,
        damage_per_block: 1,
        sword: false,
        can_destroy_in_creative: true,
    }
}

const fn tool_spec(item: u16) -> ToolSpec {
    match item {
        ITEM_WOODEN_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Wood, 2.0),
        ITEM_STONE_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Stone, 4.0),
        ITEM_IRON_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Wood, 12.0),
        ITEM_DIAMOND_PICKAXE => make_tool(ToolKind::Pickaxe, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_HOE => make_tool(ToolKind::Hoe, ToolTier::Wood, 2.0),
        ITEM_STONE_HOE => make_tool(ToolKind::Hoe, ToolTier::Stone, 4.0),
        ITEM_IRON_HOE => make_tool(ToolKind::Hoe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_HOE => make_tool(ToolKind::Hoe, ToolTier::Wood, 12.0),
        ITEM_DIAMOND_HOE => make_tool(ToolKind::Hoe, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Wood, 2.0),
        ITEM_STONE_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Stone, 4.0),
        ITEM_IRON_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Wood, 12.0),
        ITEM_DIAMOND_SHOVEL => make_tool(ToolKind::Shovel, ToolTier::Diamond, 8.0),
        ITEM_WOODEN_AXE => make_tool(ToolKind::Axe, ToolTier::Wood, 2.0),
        ITEM_STONE_AXE => make_tool(ToolKind::Axe, ToolTier::Stone, 4.0),
        ITEM_IRON_AXE => make_tool(ToolKind::Axe, ToolTier::Iron, 6.0),
        ITEM_GOLDEN_AXE => make_tool(ToolKind::Axe, ToolTier::Wood, 12.0),
        ITEM_DIAMOND_AXE => make_tool(ToolKind::Axe, ToolTier::Diamond, 8.0),
        ITEM_SHEARS => make_tool(ToolKind::Shears, ToolTier::Wood, 5.0),
        ITEM_WOODEN_SWORD | ITEM_STONE_SWORD | ITEM_IRON_SWORD | ITEM_GOLDEN_SWORD
        | ITEM_DIAMOND_SWORD => ToolSpec {
            kind: ToolKind::None,
            tier: ToolTier::Hand,
            speed: 1.0,
            damage_per_block: 2,
            sword: true,
            can_destroy_in_creative: false,
        },
        _ => ToolSpec {
            kind: ToolKind::None,
            tier: ToolTier::Hand,
            speed: 1.0,
            damage_per_block: 0,
            sword: false,
            can_destroy_in_creative: true,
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
    if matches!(tool.kind, ToolKind::Shears) {
        return spec.shears_speed;
    }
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
    let tool = tool_spec(held);
    if matches!(tool.kind, ToolKind::Shears) {
        return if spec.hardness < 0.0 || super::is_fire(block) {
            0
        } else {
            tool.damage_per_block
        };
    }
    if spec.hardness <= 0.0 {
        return 0;
    }
    tool.damage_per_block
}

pub const fn can_destroy_block_in_creative(held: u16) -> bool {
    tool_spec(held).can_destroy_in_creative
}

pub const fn can_destroy_block(held: u16, mode: MiningMode) -> bool {
    !mode.is_creative() || can_destroy_block_in_creative(held)
}

pub const fn is_creative_breakable(block: u16) -> bool {
    matches!(
        block_id(block),
        Some(id) if !matches!(id, BlockId::Air | BlockId::Water | BlockId::Lava)
    )
}

pub const fn can_mine_block(block: u16, held: u16, mode: MiningMode) -> bool {
    can_destroy_block(held, mode)
        && if mode.is_creative() {
            is_creative_breakable(block)
        } else {
            block_mining_spec(block).hardness >= 0.0
        }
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
