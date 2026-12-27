use domain::blocks::{
    AIR, Axis, BED_FOOT_SOUTH, BRICK, BedPart, BlockId, BlockState, CARROT_FIRST, CARROT_MATURE,
    CHEST as CHEST_BLOCK, CLAY, COBBLED_DEEPSLATE, COBBLESTONE, ChestType, DEEPSLATE, DIRT,
    DOOR_LOWER_FIRST, DoorHalf, DoorHinge, FURNACE as FURNACE_BLOCK, GLASS, GRASS, GRAVEL,
    HorizontalFacing, IRON_BLOCK, LEAVES, LIGHT_BLOCK, MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS,
    POTATO_FIRST, POTATO_MATURE, ROOF_TILE, SAND, SAPLING, SMOOTH_STONE, SNOW_BLOCK, STONE,
    STONE_BRICK, TORCH_STANDING, TORCH_WALL_NEG_X, TORCH_WALL_NEG_Z, TORCH_WALL_POS_X,
    TORCH_WALL_POS_Z, WHEAT_FIRST, WHEAT_MATURE, WHITE_WOOL, WORKBENCH, block_id, state_of,
};
use domain::items::{
    INVENTORY_SLOTS, ITEM_BED, ITEM_BOW, ITEM_BRICK, ITEM_BROKEN_BOW, ITEM_BROKEN_IRON_HOE,
    ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SHOVEL, ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_SHEARS,
    ITEM_BROKEN_STONE_HOE, ITEM_BROKEN_STONE_PICKAXE, ITEM_BROKEN_STONE_SHOVEL,
    ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_SWORD, ITEM_CARROT, ITEM_CHEST, ITEM_CLAY,
    ITEM_COAL, ITEM_COBBLED_DEEPSLATE, ITEM_COBBLESTONE, ITEM_DEEPSLATE, ITEM_DIAMOND, ITEM_DIRT,
    ITEM_DOOR, ITEM_FLINT, ITEM_FURNACE, ITEM_GLASS, ITEM_GRASS, ITEM_GRAVEL, ITEM_IRON_BLOCK,
    ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_LAPIS_LAZULI,
    ITEM_LEAVES, ITEM_LIGHT_BLOCK, ITEM_MOSSY_COBBLESTONE, ITEM_NONE, ITEM_OAK_LOG,
    ITEM_OAK_PLANKS, ITEM_POISONOUS_POTATO, ITEM_POTATO, ITEM_RAW_COPPER, ITEM_RAW_GOLD,
    ITEM_RAW_IRON, ITEM_REDSTONE, ITEM_ROOF_TILE, ITEM_SAND, ITEM_SAPLING, ITEM_SHEARS,
    ITEM_SMOOTH_STONE, ITEM_SNOW_BLOCK, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE,
    ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_TORCH, ITEM_WHEAT,
    ITEM_WHEAT_SEEDS, ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};
pub(crate) use domain::mining::{
    block_mining_spec, has_correct_tool_for_drops, is_crop, is_farmland, is_fluid, is_plant,
    is_snow_layer, is_torch, is_wild_grass,
};
use domain::mining::{is_bed, is_chest, is_door, is_furnace, is_sapling};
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

mod support;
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
pub(crate) use mining::{MiningResolveFailure, resolve_mine_checked};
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
        ITEM_WHITE_WOOL => Some(ItemPlacement::Fixed(WHITE_WOOL)),
        ITEM_ROOF_TILE => Some(ItemPlacement::Fixed(ROOF_TILE)),
        ITEM_CLAY => Some(ItemPlacement::Fixed(CLAY)),
        ITEM_SNOW_BLOCK => Some(ItemPlacement::Fixed(SNOW_BLOCK)),
        ITEM_MOSSY_COBBLESTONE => Some(ItemPlacement::Fixed(MOSSY_COBBLESTONE)),
        ITEM_WHEAT_SEEDS => Some(ItemPlacement::Fixed(WHEAT_FIRST)),
        ITEM_WORKBENCH => Some(ItemPlacement::Fixed(WORKBENCH)),
        ITEM_POTATO => Some(ItemPlacement::Fixed(POTATO_FIRST)),
        ITEM_CARROT => Some(ItemPlacement::Fixed(CARROT_FIRST)),
        ITEM_DOOR => Some(ItemPlacement::Fixed(DOOR_LOWER_FIRST)),
        ITEM_BED => Some(ItemPlacement::Fixed(BED_FOOT_SOUTH)),
        ITEM_SAPLING => Some(ItemPlacement::Fixed(SAPLING)),
        ITEM_TORCH => Some(ItemPlacement::TorchByFace),
        ITEM_DEEPSLATE => Some(ItemPlacement::Fixed(DEEPSLATE)),
        ITEM_COBBLED_DEEPSLATE => Some(ItemPlacement::Fixed(COBBLED_DEEPSLATE)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BlockDrop {
    Standard(u16),
    GravelOrFlint,
    ShortGrassSeeds,
    LeavesSapling,
    None,
}

impl BlockDrop {
    pub(crate) const fn standard_item(self) -> Option<u16> {
        match self {
            Self::Standard(item) => Some(item),
            Self::GravelOrFlint => Some(ITEM_GRAVEL),
            Self::ShortGrassSeeds | Self::LeavesSapling | Self::None => None,
        }
    }
}

pub(crate) fn block_drop(block: u16) -> BlockDrop {
    let Some(state) = state_of(block) else {
        return BlockDrop::None;
    };
    match state.block() {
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
        BlockId::OakLog => BlockDrop::Standard(ITEM_OAK_LOG),
        BlockId::OakPlanks => BlockDrop::Standard(ITEM_OAK_PLANKS),
        BlockId::Brick => BlockDrop::Standard(ITEM_BRICK),
        BlockId::WhiteWool => BlockDrop::Standard(ITEM_WHITE_WOOL),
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
        BlockId::Bed => BlockDrop::Standard(ITEM_BED),
        BlockId::Sapling => BlockDrop::Standard(ITEM_SAPLING),
        BlockId::ShortGrass => BlockDrop::ShortGrassSeeds,
        BlockId::Leaves => BlockDrop::LeavesSapling,
        _ => BlockDrop::None,
    }
}

pub(super) fn ore_or_single_drop_count(
    block: u16,
    seed: i64,
    tick: u64,
    dimension: u32,
    pos: BlockPos,
) -> u8 {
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

fn yaw_to_facing(yaw: f32) -> HorizontalFacing {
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
