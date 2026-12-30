use domain::blocks::{
    ACACIA_LEAVES, ACACIA_LOG, ACACIA_PLANKS, ACACIA_SAPLING, AIR, ALLIUM, AZURE_BLUET, Axis,
    BASALT, BIRCH_LEAVES, BIRCH_LOG, BIRCH_PLANKS, BIRCH_SAPLING, BLUE_ICE, BLUE_ORCHID, BRICK,
    BROWN_MUSHROOM, BedPart, BlockId, BlockState, CACTUS, CARROT_FIRST, CARROT_MATURE,
    CHEST as CHEST_BLOCK, CLAY, COBBLED_DEEPSLATE, COBBLESTONE, COBBLESTONE_SLAB,
    COBBLESTONE_STAIRS, COBBLESTONE_WALL, CORNFLOWER, ChestType, DANDELION, DEEPSLATE, DIRT,
    DOOR_LOWER_FIRST, DoorHalf, DoorHinge, DyeColor, FERN, FURNACE as FURNACE_BLOCK, GLASS,
    GLASS_PANE, GRASS, GRAVEL, HorizontalFacing, IRON_BARS, IRON_BLOCK, JUNGLE_LEAVES, JUNGLE_LOG,
    JUNGLE_PLANKS, JUNGLE_SAPLING, LADDER, LEAVES, LIGHT_BLOCK, LILY_OF_THE_VALLEY, MELON,
    MOSSY_COBBLESTONE, NETHERRACK, OAK_FENCE, OAK_FENCE_GATE, OAK_LOG, OAK_PLANKS, OAK_SLAB,
    OAK_STAIRS, OAK_TRAPDOOR, OBSIDIAN, OXEYE_DAISY, POPPY, POTATO_FIRST, POTATO_MATURE, PUMPKIN,
    PlantHalf, RED_MUSHROOM, ROOF_TILE, SAND, SAPLING, SMOOTH_STONE, SNOW_BLOCK, SOUL_SOIL,
    SPRUCE_LEAVES, SPRUCE_LOG, SPRUCE_PLANKS, SPRUCE_SAPLING, STONE, STONE_BRICK, SUGAR_CANE,
    SlabType, TNT, TORCH_STANDING, TORCH_WALL_NEG_X, TORCH_WALL_NEG_Z, TORCH_WALL_POS_X,
    TORCH_WALL_POS_Z, WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE, WHITE_CARPET, WORKBENCH,
    WoodSpecies, block_id, state_of,
};
use domain::items::{
    INVENTORY_SLOTS, ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING,
    ITEM_ALLIUM, ITEM_AZURE_BLUET, ITEM_BASALT, ITEM_BIRCH_LEAVES, ITEM_BIRCH_LOG,
    ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE, ITEM_BLUE_ORCHID, ITEM_BOW, ITEM_BRICK,
    ITEM_BROKEN_BOW, ITEM_BROKEN_IRON_HOE, ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SHOVEL,
    ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_HOE, ITEM_BROKEN_STONE_PICKAXE,
    ITEM_BROKEN_STONE_SHOVEL, ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_SWORD,
    ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CARROT, ITEM_CHEST, ITEM_CLAY, ITEM_COAL,
    ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE, ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS,
    ITEM_COBBLESTONE_WALL, ITEM_CORNFLOWER, ITEM_DANDELION, ITEM_DEEPSLATE, ITEM_DIAMOND,
    ITEM_DIRT, ITEM_DOOR, ITEM_FERN, ITEM_FLINT, ITEM_FLINT_AND_STEEL, ITEM_FURNACE, ITEM_GLASS,
    ITEM_GLASS_PANE, ITEM_GRASS, ITEM_GRAVEL, ITEM_IRON_BARS, ITEM_IRON_BLOCK, ITEM_IRON_HOE,
    ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_JUNGLE_LEAVES, ITEM_JUNGLE_LOG,
    ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LADDER, ITEM_LAPIS_LAZULI, ITEM_LEAVES,
    ITEM_LIGHT_BLOCK, ITEM_LILY_OF_THE_VALLEY, ITEM_MELON, ITEM_MELON_SLICE,
    ITEM_MOSSY_COBBLESTONE, ITEM_NETHERRACK, ITEM_NONE, ITEM_OAK_FENCE, ITEM_OAK_FENCE_GATE,
    ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_OAK_SLAB, ITEM_OAK_STAIRS, ITEM_OAK_TRAPDOOR,
    ITEM_OBSIDIAN, ITEM_OXEYE_DAISY, ITEM_POISONOUS_POTATO, ITEM_POPPY, ITEM_POTATO, ITEM_PUMPKIN,
    ITEM_RAW_COPPER, ITEM_RAW_GOLD, ITEM_RAW_IRON, ITEM_RED_MUSHROOM, ITEM_REDSTONE,
    ITEM_ROOF_TILE, ITEM_SAND, ITEM_SAPLING, ITEM_SHEARS, ITEM_SMOOTH_STONE, ITEM_SNOW_BLOCK,
    ITEM_SOUL_SOIL, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING,
    ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL,
    ITEM_STONE_SWORD, ITEM_SUGAR_CANE, ITEM_TNT, ITEM_TORCH, ITEM_WHEAT, ITEM_WHEAT_SEEDS,
    ITEM_WHITE_CARPET, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};
pub(crate) use domain::mining::{
    block_mining_spec, has_correct_tool_for_drops, is_crop, is_farmland, is_fluid, is_plant,
    is_snow_layer, is_torch, is_wild_grass,
};
use domain::mining::{
    is_bed, is_cactus, is_door, is_flower, is_furnace, is_mushroom, is_sapling,
    is_storage_container, is_sugar_cane,
};
use domain::{
    BlockPos, ChunkPos, CompanionId, ContainerKind, Dimension, FiniteVec3, PlacementIntent,
    PlayerControl, RejectReason,
};
use engine::native::contracts::raycast::RayFace;
use storage::ItemStack;

use super::contracts::{
    ActorKey, ActorLifecycle, BlockObservation, BlockTxn, BlockWrite, CapturedContainer, ChunkKey,
    ContainerRecord, ContainerSlots, DropBatch, DropSource, EnvironmentState, InventoryPatch,
    InventoryRecord, MutationProducer, PlanBlock, ResolvedMining, ResolvedPlacement, RuleReject,
};
use super::interaction::{TargetRayError, cast_target_ray, look_direction};
use super::state::{AuthorityReadView, ObservationTrace};
use crate::rules::harvest;
use std::cell::RefCell;

mod arch;
pub(crate) use arch::recompute_arch_state;
mod flint_and_steel;
mod gravity;
pub(crate) use gravity::falling_block_drop_item;
mod support;
mod survival;
use support::{
    placement_overlaps_body, require_air, require_bed_support, require_door_support,
    require_single_cell_support, shape_overlaps_body,
};
mod inventory;
use inventory::{consume_first_item, consume_hotbar_one, credit_batch, wear_selected_tool};
mod mining_writes;
use mining_writes::{
    capture_container, container_stacks, mining_writes, mining_writes_checked, output_stack,
};
mod placement;

pub use placement::resolve_place;
pub(crate) use placement::{PlacementResolveFailure, resolve_place_checked};
mod states;
pub(crate) use states::{chest_connected_direction, compute_leaf_distance, probe_leaf_distance};
use states::{log_axis_for_face, resolve_chest_writes, resolve_door_hinge};
mod mining;
pub use mining::resolve_mine;
pub(crate) use mining::{MiningResolveFailure, resolve_mine_checked, resolve_punch_fire_target};
mod companions;
pub(crate) use companions::{
    companion_mineable_block, companion_placeable_block, plan_mineable_block,
};
pub use companions::{resolve_companion_mine, resolve_companion_place};

#[derive(Clone, Copy)]
enum ItemPlacement {
    Fixed(u16),
    TorchByFace,
}

impl ItemPlacement {
    fn block_at_face(self, face: RayFace) -> Option<u16> {
        match self {
            Self::Fixed(block) => Some(block),
            Self::TorchByFace => match face {
                RayFace::PosY => Some(TORCH_STANDING),
                RayFace::PosX => Some(TORCH_WALL_POS_X),
                RayFace::NegX => Some(TORCH_WALL_NEG_X),
                RayFace::PosZ => Some(TORCH_WALL_POS_Z),
                RayFace::NegZ => Some(TORCH_WALL_NEG_Z),
                _ => None,
            },
        }
    }
}

fn item_placement(item: u16) -> Option<ItemPlacement> {
    if let Some(found) = survival::item_placement(item) {
        return Some(found);
    }
    match item {
        ITEM_STONE => Some(ItemPlacement::Fixed(STONE)),
        ITEM_DIRT => Some(ItemPlacement::Fixed(DIRT)),
        ITEM_GRASS => Some(ItemPlacement::Fixed(GRASS)),
        ITEM_STONE_BRICK => Some(ItemPlacement::Fixed(STONE_BRICK)),
        ITEM_FURNACE => Some(ItemPlacement::Fixed(FURNACE_BLOCK)),
        ITEM_IRON_BLOCK => Some(ItemPlacement::Fixed(IRON_BLOCK)),
        ITEM_CHEST => Some(ItemPlacement::Fixed(CHEST_BLOCK)),
        ITEM_LIGHT_BLOCK => Some(ItemPlacement::Fixed(LIGHT_BLOCK)),
        ITEM_COBBLESTONE => Some(ItemPlacement::Fixed(COBBLESTONE)),
        ITEM_SMOOTH_STONE => Some(ItemPlacement::Fixed(SMOOTH_STONE)),
        ITEM_SAND => Some(ItemPlacement::Fixed(SAND)),
        ITEM_GRAVEL => Some(ItemPlacement::Fixed(GRAVEL)),
        ITEM_OAK_LOG => Some(ItemPlacement::Fixed(OAK_LOG)),
        ITEM_OAK_PLANKS => Some(ItemPlacement::Fixed(OAK_PLANKS)),
        ITEM_LEAVES => Some(ItemPlacement::Fixed(LEAVES)),
        ITEM_GLASS => Some(ItemPlacement::Fixed(GLASS)),
        ITEM_BRICK => Some(ItemPlacement::Fixed(BRICK)),
        ITEM_ROOF_TILE => Some(ItemPlacement::Fixed(ROOF_TILE)),
        ITEM_CLAY => Some(ItemPlacement::Fixed(CLAY)),
        ITEM_SNOW_BLOCK => Some(ItemPlacement::Fixed(SNOW_BLOCK)),
        ITEM_MOSSY_COBBLESTONE => Some(ItemPlacement::Fixed(MOSSY_COBBLESTONE)),
        ITEM_WHEAT_SEEDS => Some(ItemPlacement::Fixed(WHEAT_FIRST)),
        ITEM_WORKBENCH => Some(ItemPlacement::Fixed(WORKBENCH)),
        ITEM_POTATO => Some(ItemPlacement::Fixed(POTATO_FIRST)),
        ITEM_CARROT => Some(ItemPlacement::Fixed(CARROT_FIRST)),
        ITEM_DOOR => Some(ItemPlacement::Fixed(DOOR_LOWER_FIRST)),
        ITEM_SAPLING => Some(ItemPlacement::Fixed(SAPLING)),
        ITEM_TORCH => Some(ItemPlacement::TorchByFace),
        ITEM_DEEPSLATE => Some(ItemPlacement::Fixed(DEEPSLATE)),
        ITEM_COBBLED_DEEPSLATE => Some(ItemPlacement::Fixed(COBBLED_DEEPSLATE)),
        ITEM_BIRCH_LOG => Some(ItemPlacement::Fixed(BIRCH_LOG)),
        ITEM_SPRUCE_LOG => Some(ItemPlacement::Fixed(SPRUCE_LOG)),
        ITEM_JUNGLE_LOG => Some(ItemPlacement::Fixed(JUNGLE_LOG)),
        ITEM_ACACIA_LOG => Some(ItemPlacement::Fixed(ACACIA_LOG)),
        ITEM_BIRCH_PLANKS => Some(ItemPlacement::Fixed(BIRCH_PLANKS)),
        ITEM_SPRUCE_PLANKS => Some(ItemPlacement::Fixed(SPRUCE_PLANKS)),
        ITEM_JUNGLE_PLANKS => Some(ItemPlacement::Fixed(JUNGLE_PLANKS)),
        ITEM_ACACIA_PLANKS => Some(ItemPlacement::Fixed(ACACIA_PLANKS)),
        ITEM_BIRCH_LEAVES => Some(ItemPlacement::Fixed(BIRCH_LEAVES)),
        ITEM_SPRUCE_LEAVES => Some(ItemPlacement::Fixed(SPRUCE_LEAVES)),
        ITEM_JUNGLE_LEAVES => Some(ItemPlacement::Fixed(JUNGLE_LEAVES)),
        ITEM_ACACIA_LEAVES => Some(ItemPlacement::Fixed(ACACIA_LEAVES)),
        ITEM_BIRCH_SAPLING => Some(ItemPlacement::Fixed(BIRCH_SAPLING)),
        ITEM_SPRUCE_SAPLING => Some(ItemPlacement::Fixed(SPRUCE_SAPLING)),
        ITEM_JUNGLE_SAPLING => Some(ItemPlacement::Fixed(JUNGLE_SAPLING)),
        ITEM_ACACIA_SAPLING => Some(ItemPlacement::Fixed(ACACIA_SAPLING)),
        ITEM_DANDELION => Some(ItemPlacement::Fixed(DANDELION)),
        ITEM_POPPY => Some(ItemPlacement::Fixed(POPPY)),
        ITEM_BLUE_ORCHID => Some(ItemPlacement::Fixed(BLUE_ORCHID)),
        ITEM_ALLIUM => Some(ItemPlacement::Fixed(ALLIUM)),
        ITEM_AZURE_BLUET => Some(ItemPlacement::Fixed(AZURE_BLUET)),
        ITEM_OXEYE_DAISY => Some(ItemPlacement::Fixed(OXEYE_DAISY)),
        ITEM_CORNFLOWER => Some(ItemPlacement::Fixed(CORNFLOWER)),
        ITEM_LILY_OF_THE_VALLEY => Some(ItemPlacement::Fixed(LILY_OF_THE_VALLEY)),
        ITEM_FERN => Some(ItemPlacement::Fixed(FERN)),
        ITEM_SUGAR_CANE => Some(ItemPlacement::Fixed(SUGAR_CANE)),
        ITEM_CACTUS => Some(ItemPlacement::Fixed(CACTUS)),
        ITEM_BROWN_MUSHROOM => Some(ItemPlacement::Fixed(BROWN_MUSHROOM)),
        ITEM_RED_MUSHROOM => Some(ItemPlacement::Fixed(RED_MUSHROOM)),
        ITEM_PUMPKIN => Some(ItemPlacement::Fixed(PUMPKIN)),
        ITEM_MELON => Some(ItemPlacement::Fixed(MELON)),
        ITEM_OAK_STAIRS => Some(ItemPlacement::Fixed(OAK_STAIRS)),
        ITEM_COBBLESTONE_STAIRS => Some(ItemPlacement::Fixed(COBBLESTONE_STAIRS)),
        ITEM_OAK_SLAB => Some(ItemPlacement::Fixed(OAK_SLAB)),
        ITEM_COBBLESTONE_SLAB => Some(ItemPlacement::Fixed(COBBLESTONE_SLAB)),
        ITEM_OAK_FENCE => Some(ItemPlacement::Fixed(OAK_FENCE)),
        ITEM_OAK_FENCE_GATE => Some(ItemPlacement::Fixed(OAK_FENCE_GATE)),
        ITEM_OAK_TRAPDOOR => Some(ItemPlacement::Fixed(OAK_TRAPDOOR)),
        ITEM_LADDER => Some(ItemPlacement::Fixed(LADDER)),
        ITEM_COBBLESTONE_WALL => Some(ItemPlacement::Fixed(COBBLESTONE_WALL)),
        ITEM_GLASS_PANE => Some(ItemPlacement::Fixed(GLASS_PANE)),
        ITEM_IRON_BARS => Some(ItemPlacement::Fixed(IRON_BARS)),
        ITEM_WHITE_CARPET => Some(ItemPlacement::Fixed(WHITE_CARPET)),
        ITEM_OBSIDIAN => Some(ItemPlacement::Fixed(OBSIDIAN)),
        ITEM_BASALT => Some(ItemPlacement::Fixed(BASALT)),
        ITEM_SOUL_SOIL => Some(ItemPlacement::Fixed(SOUL_SOIL)),
        ITEM_BLUE_ICE => Some(ItemPlacement::Fixed(BLUE_ICE)),
        ITEM_NETHERRACK => Some(ItemPlacement::Fixed(NETHERRACK)),
        ITEM_TNT => Some(ItemPlacement::Fixed(TNT)),
        other => gravity::gravity_item_placement(other).map(ItemPlacement::Fixed),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BlockDrop {
    Standard(u16),
    GravelOrFlint,
    ShortGrassSeeds,
    FernOrSeeds,
    Leaves(WoodSpecies),
    MelonSlices,
    None,
}

impl BlockDrop {
    pub(crate) const fn standard_item(self) -> Option<u16> {
        match self {
            Self::Standard(item) => Some(item),
            Self::GravelOrFlint => Some(ITEM_GRAVEL),
            Self::MelonSlices => Some(ITEM_MELON_SLICE),
            Self::ShortGrassSeeds | Self::FernOrSeeds | Self::Leaves(_) | Self::None => None,
        }
    }
}

pub(crate) fn block_drop(block: u16) -> BlockDrop {
    let Some(state) = state_of(block) else {
        return BlockDrop::None;
    };
    let id = state.block();
    if let Some(species) = id.wood_species() {
        return if id.is_log() {
            BlockDrop::Standard(species.log_item())
        } else if id.is_planks() {
            BlockDrop::Standard(species.planks_item())
        } else if id.is_leaves() {
            BlockDrop::Leaves(species)
        } else {
            BlockDrop::Standard(species.sapling_item())
        };
    }
    if let Some(found) = survival::block_drop(id) {
        return found;
    }
    if let Some(drop) = gravity::gravity_block_drop(id) {
        return drop;
    }
    match id {
        BlockId::Stone => BlockDrop::Standard(ITEM_COBBLESTONE),
        BlockId::Dirt | BlockId::Grass | BlockId::Farmland => BlockDrop::Standard(ITEM_DIRT),
        BlockId::StoneBrick => BlockDrop::Standard(ITEM_STONE_BRICK),
        BlockId::CoalOre | BlockId::DeepslateCoalOre => BlockDrop::Standard(ITEM_COAL),
        BlockId::IronOre | BlockId::DeepslateIronOre => BlockDrop::Standard(ITEM_RAW_IRON),
        BlockId::CopperOre | BlockId::DeepslateCopperOre => BlockDrop::Standard(ITEM_RAW_COPPER),
        BlockId::GoldOre | BlockId::DeepslateGoldOre => BlockDrop::Standard(ITEM_RAW_GOLD),
        BlockId::RedstoneOre | BlockId::DeepslateRedstoneOre => BlockDrop::Standard(ITEM_REDSTONE),
        BlockId::LapisOre | BlockId::DeepslateLapisOre => BlockDrop::Standard(ITEM_LAPIS_LAZULI),
        BlockId::DiamondOre | BlockId::DeepslateDiamondOre => BlockDrop::Standard(ITEM_DIAMOND),
        BlockId::Deepslate | BlockId::CobbledDeepslate => {
            BlockDrop::Standard(ITEM_COBBLED_DEEPSLATE)
        }
        BlockId::Furnace => BlockDrop::Standard(ITEM_FURNACE),
        BlockId::IronBlock => BlockDrop::Standard(ITEM_IRON_BLOCK),
        BlockId::Chest => BlockDrop::Standard(ITEM_CHEST),
        BlockId::LightBlock => BlockDrop::Standard(ITEM_LIGHT_BLOCK),
        BlockId::Cobblestone => BlockDrop::Standard(ITEM_COBBLESTONE),
        BlockId::SmoothStone => BlockDrop::Standard(ITEM_SMOOTH_STONE),
        BlockId::Sand => BlockDrop::Standard(ITEM_SAND),
        BlockId::Gravel => BlockDrop::GravelOrFlint,
        BlockId::Brick => BlockDrop::Standard(ITEM_BRICK),
        BlockId::RoofTile => BlockDrop::Standard(ITEM_ROOF_TILE),
        BlockId::Clay => BlockDrop::Standard(ITEM_CLAY),
        BlockId::SnowBlock => BlockDrop::Standard(ITEM_SNOW_BLOCK),
        BlockId::MossyCobblestone => BlockDrop::Standard(ITEM_MOSSY_COBBLESTONE),
        BlockId::Wheat => match state.age() {
            Some(7) => BlockDrop::Standard(ITEM_WHEAT),
            _ => BlockDrop::Standard(ITEM_WHEAT_SEEDS),
        },
        BlockId::Workbench => BlockDrop::Standard(ITEM_WORKBENCH),
        BlockId::Potato => BlockDrop::Standard(ITEM_POTATO),
        BlockId::Carrot => BlockDrop::Standard(ITEM_CARROT),
        BlockId::Door => BlockDrop::Standard(ITEM_DOOR),
        BlockId::Torch => BlockDrop::Standard(ITEM_TORCH),
        BlockId::Dandelion => BlockDrop::Standard(ITEM_DANDELION),
        BlockId::Poppy => BlockDrop::Standard(ITEM_POPPY),
        BlockId::BlueOrchid => BlockDrop::Standard(ITEM_BLUE_ORCHID),
        BlockId::Allium => BlockDrop::Standard(ITEM_ALLIUM),
        BlockId::AzureBluet => BlockDrop::Standard(ITEM_AZURE_BLUET),
        BlockId::OxeyeDaisy => BlockDrop::Standard(ITEM_OXEYE_DAISY),
        BlockId::Cornflower => BlockDrop::Standard(ITEM_CORNFLOWER),
        BlockId::LilyOfTheValley => BlockDrop::Standard(ITEM_LILY_OF_THE_VALLEY),
        BlockId::ShortGrass | BlockId::TallGrass => BlockDrop::ShortGrassSeeds,
        BlockId::Fern | BlockId::LargeFern => BlockDrop::FernOrSeeds,
        BlockId::SugarCane => BlockDrop::Standard(ITEM_SUGAR_CANE),
        BlockId::Cactus => BlockDrop::Standard(ITEM_CACTUS),
        BlockId::BrownMushroom => BlockDrop::Standard(ITEM_BROWN_MUSHROOM),
        BlockId::RedMushroom => BlockDrop::Standard(ITEM_RED_MUSHROOM),
        BlockId::Pumpkin => BlockDrop::Standard(ITEM_PUMPKIN),
        BlockId::Melon => BlockDrop::MelonSlices,
        BlockId::OakStairs => BlockDrop::Standard(ITEM_OAK_STAIRS),
        BlockId::CobblestoneStairs => BlockDrop::Standard(ITEM_COBBLESTONE_STAIRS),
        BlockId::OakSlab => BlockDrop::Standard(ITEM_OAK_SLAB),
        BlockId::CobblestoneSlab => BlockDrop::Standard(ITEM_COBBLESTONE_SLAB),
        BlockId::OakFence => BlockDrop::Standard(ITEM_OAK_FENCE),
        BlockId::OakFenceGate => BlockDrop::Standard(ITEM_OAK_FENCE_GATE),
        BlockId::OakTrapdoor => BlockDrop::Standard(ITEM_OAK_TRAPDOOR),
        BlockId::Ladder => BlockDrop::Standard(ITEM_LADDER),
        BlockId::CobblestoneWall => BlockDrop::Standard(ITEM_COBBLESTONE_WALL),
        BlockId::GlassPane => BlockDrop::None,
        BlockId::IronBars => BlockDrop::Standard(ITEM_IRON_BARS),
        BlockId::WhiteCarpet => BlockDrop::Standard(ITEM_WHITE_CARPET),
        BlockId::Obsidian => BlockDrop::Standard(ITEM_OBSIDIAN),
        BlockId::Basalt => BlockDrop::Standard(ITEM_BASALT),
        BlockId::SoulSoil => BlockDrop::Standard(ITEM_SOUL_SOIL),
        BlockId::Netherrack => BlockDrop::Standard(ITEM_NETHERRACK),
        BlockId::Tnt => BlockDrop::Standard(ITEM_TNT),
        BlockId::BlueIce | BlockId::Fire | BlockId::SoulFire => BlockDrop::None,
        _ => BlockDrop::None,
    }
}

pub(crate) fn ore_or_single_drop_count(
    block: u16,
    seed: i64,
    tick: u64,
    dimension: u32,
    pos: BlockPos,
) -> u8 {
    if let Some(id) = block_id(block)
        && let Some(count) = survival::drop_count(id, seed, tick, dimension, pos)
    {
        return count;
    }
    match block_id(block) {
        Some(BlockId::CopperOre | BlockId::DeepslateCopperOre) => {
            harvest::copper_ore(seed, tick, dimension, pos)
        }
        Some(BlockId::RedstoneOre | BlockId::DeepslateRedstoneOre) => {
            harvest::redstone_ore(seed, tick, dimension, pos)
        }
        Some(BlockId::LapisOre | BlockId::DeepslateLapisOre) => {
            harvest::lapis_ore(seed, tick, dimension, pos)
        }
        Some(BlockId::Melon) => harvest::melon_slices(seed, tick, dimension, pos),
        Some(BlockId::OakSlab | BlockId::CobblestoneSlab)
            if state_of(block).and_then(BlockState::slab_type) == Some(SlabType::Double) =>
        {
            2
        }
        _ => 1,
    }
}

fn item_broken_form(item: u16) -> Option<u16> {
    match item {
        ITEM_STONE_PICKAXE => Some(ITEM_BROKEN_STONE_PICKAXE),
        ITEM_IRON_PICKAXE => Some(ITEM_BROKEN_IRON_PICKAXE),
        ITEM_STONE_HOE => Some(ITEM_BROKEN_STONE_HOE),
        ITEM_IRON_HOE => Some(ITEM_BROKEN_IRON_HOE),
        ITEM_STONE_SHOVEL => Some(ITEM_BROKEN_STONE_SHOVEL),
        ITEM_IRON_SHOVEL => Some(ITEM_BROKEN_IRON_SHOVEL),
        ITEM_SHEARS => Some(ITEM_BROKEN_SHEARS),
        ITEM_WOODEN_SWORD => Some(ITEM_BROKEN_WOODEN_SWORD),
        ITEM_STONE_SWORD => Some(ITEM_BROKEN_STONE_SWORD),
        ITEM_IRON_SWORD => Some(ITEM_BROKEN_IRON_SWORD),
        ITEM_BOW => Some(ITEM_BROKEN_BOW),
        _ => None,
    }
}

pub(crate) fn yaw_to_facing(yaw: f32) -> HorizontalFacing {
    let yaw_norm = crate::core::actor_motion::normalize_yaw(yaw);
    let quarter = std::f32::consts::FRAC_PI_4;
    let three_quarters = 3.0 * quarter;
    if (-quarter..quarter).contains(&yaw_norm) {
        HorizontalFacing::South
    } else if (quarter..three_quarters).contains(&yaw_norm) {
        HorizontalFacing::West
    } else if yaw_norm >= three_quarters || yaw_norm < -three_quarters {
        HorizontalFacing::North
    } else {
        HorizontalFacing::East
    }
}

fn chunk_of(pos: BlockPos) -> ChunkPos {
    ChunkPos::new(pos.x() >> 4, pos.z() >> 4)
}

fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: chunk_of(pos),
    }
}

fn block_center(pos: BlockPos) -> FiniteVec3 {
    FiniteVec3::try_new([
        pos.x() as f32 + 0.5,
        pos.y() as f32 + 0.5,
        pos.z() as f32 + 0.5,
    ])
    .expect("block centers are finite")
}

struct RayHit {
    observed: BlockObservation,
    face: RayFace,
    location: [f64; 3],
    inside: bool,
}

fn cast_interaction_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
    unobserved: RuleReject,
) -> Result<Option<RayHit>, RuleReject> {
    match cast_target_ray(view, dimension, origin, direction, reach) {
        Ok(hit) => Ok(hit.map(|hit| RayHit {
            observed: hit.observed,
            face: hit.face,
            location: hit.location,
            inside: hit.inside,
        })),
        Err(TargetRayError::InvalidRay | TargetRayError::VisitLimit) => {
            Err(RuleReject::Wire(RejectReason::InvalidRay))
        }
        Err(TargetRayError::Unobserved) => Err(unobserved),
    }
}

fn adjacent(cell: BlockPos, face: RayFace) -> BlockPos {
    let (dx, dy, dz) = match face {
        RayFace::NegX => (-1, 0, 0),
        RayFace::PosX => (1, 0, 0),
        RayFace::NegY => (0, -1, 0),
        RayFace::PosY => (0, 1, 0),
        RayFace::NegZ => (0, 0, -1),
        RayFace::PosZ => (0, 0, 1),
    };
    BlockPos::new(cell.x() + dx, cell.y() + dy, cell.z() + dz)
}

struct ActorBasis {
    dimension: Dimension,
    position: [f32; 3],
    body_height: f32,
    eye: [f32; 3],
    reach: f32,
    drop_pickup_delay: u8,
}

fn actor_basis(view: &AuthorityReadView<'_>, actor: ActorKey) -> Result<ActorBasis, RuleReject> {
    let record = view.actor(actor).ok_or(RuleReject::StaleObservation)?;
    if record.lifecycle != ActorLifecycle::Active {
        return Err(RuleReject::StaleObservation);
    }
    let environment: &EnvironmentState = view.environment().ok_or(RuleReject::StaleObservation)?;
    let tunables = environment.tunables;
    let position = record.motion.position().get();
    Ok(ActorBasis {
        dimension: record.dimension,
        position,
        body_height: crate::core::actor_motion::actor_body_height(view, actor),
        eye: [
            position[0],
            position[1]
                + crate::core::actor_motion::actor_eye_height(view, actor, tunables.eye_height()),
            position[2],
        ],
        reach: tunables.interaction_reach(),
        drop_pickup_delay: tunables.drop_pickup_delay_ticks(),
    })
}

#[cfg(test)]
mod placement_support_tests;

#[cfg(test)]
mod placement_body_tests;

#[cfg(test)]
mod placement_checked_contract_tests;

#[cfg(test)]
mod held_mining_contract_tests;
