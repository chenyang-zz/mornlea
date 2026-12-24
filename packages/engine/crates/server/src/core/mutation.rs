//! Authority-resolved atomic world transactions.
//!
//! The resolvers turn human intent and companion proposals into complete,
//! fully prefetched transactions over the authority read view; the
//! `MutationTxn` entry points on `TickContext` then validate and commit them
//! atomically. Every target cell, generation, revision, footprint and
//! inventory debit is derived from authority state — neither a client intent
//! nor a companion proposal ever supplies a target or a revision. Later rule
//! providers consume exactly these entry points; they never construct
//! resolved values themselves.
//!
//! Block and item numbering, footprints, typed reject reasons, tool
//! durability and output capacities are mirrored from the frozen Go tables,
//! each cited at its table below. Where this module deliberately narrows a Go
//! behavior, the boundary comment names the provider that owns the rest.

use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BED_HEAD_EAST, BRICK, CARROT_FIRST, CARROT_MATURE, CHEST as CHEST_BLOCK,
    CLAY, COAL_ORE, COBBLESTONE, DIRT, DOOR_LOWER_FIRST, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET,
    FURNACE as FURNACE_BLOCK, GLASS, GRASS, GRAVEL, IRON_BLOCK, IRON_ORE, LEAVES, LIGHT_BLOCK,
    MOSSY_COBBLESTONE, OAK_LOG, OAK_PLANKS, POTATO_FIRST, POTATO_MATURE, ROOF_TILE, SAND, SAPLING,
    SMOOTH_STONE, SNOW_BLOCK, STONE, STONE_BRICK, TORCH_STANDING, TORCH_WALL_NEG_X,
    TORCH_WALL_NEG_Z, TORCH_WALL_POS_X, TORCH_WALL_POS_Z, WHEAT_FIRST, WHEAT_MATURE, WHITE_WOOL,
    WORKBENCH,
};
use domain::items::{
    INVENTORY_SLOTS, ITEM_BED, ITEM_BOW, ITEM_BRICK, ITEM_BROKEN_BOW, ITEM_BROKEN_IRON_HOE,
    ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_STONE_HOE,
    ITEM_BROKEN_STONE_PICKAXE, ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_SWORD, ITEM_CARROT,
    ITEM_CHEST, ITEM_CLAY, ITEM_COAL, ITEM_COBBLESTONE, ITEM_DIRT, ITEM_DOOR, ITEM_FURNACE,
    ITEM_GLASS, ITEM_GRASS, ITEM_GRAVEL, ITEM_IRON_BLOCK, ITEM_IRON_HOE, ITEM_IRON_PICKAXE,
    ITEM_IRON_SWORD, ITEM_LEAVES, ITEM_LIGHT_BLOCK, ITEM_MOSSY_COBBLESTONE, ITEM_NONE,
    ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_POTATO, ITEM_RAW_IRON, ITEM_ROOF_TILE, ITEM_SAND,
    ITEM_SAPLING, ITEM_SMOOTH_STONE, ITEM_SNOW_BLOCK, ITEM_STONE, ITEM_STONE_BRICK, ITEM_STONE_HOE,
    ITEM_STONE_PICKAXE, ITEM_STONE_SWORD, ITEM_TORCH, ITEM_WHEAT, ITEM_WHEAT_SEEDS,
    ITEM_WHITE_WOOL, ITEM_WOODEN_SWORD, ITEM_WORKBENCH,
};
pub(crate) use domain::mining::{
    block_mining_spec, has_correct_tool_for_drops, is_crop, is_farmland, is_fluid, is_plant,
    is_snow_layer, is_torch, is_wild_grass,
};
use domain::mining::{is_bed, is_door, is_sapling};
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
    placement_overlaps_body, require_air, require_door_support, require_single_cell_support,
    shape_overlaps_body,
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
mod mining;
pub use mining::resolve_mine;
pub(crate) use mining::{MiningResolveFailure, resolve_mine_checked};
mod companions;
pub(crate) use companions::{
    companion_mineable_block, companion_placeable_block, plan_mineable_block,
};
pub use companions::{resolve_companion_mine, resolve_companion_place};

const WHEAT_IMMATURE_LAST: u16 = WHEAT_MATURE - 1;

/// Item-to-block placement mapping. Torches depend on the hit face and are
/// resolved by [`placeable_block_at_face`].
fn item_placement(item: u16) -> Option<u16> {
    match item {
        ITEM_STONE => Some(STONE),
        ITEM_DIRT => Some(DIRT),
        ITEM_GRASS => Some(GRASS),
        ITEM_STONE_BRICK => Some(STONE_BRICK),
        ITEM_FURNACE => Some(FURNACE_BLOCK),
        ITEM_IRON_BLOCK => Some(IRON_BLOCK),
        ITEM_CHEST => Some(CHEST_BLOCK),
        ITEM_LIGHT_BLOCK => Some(LIGHT_BLOCK),
        ITEM_COBBLESTONE => Some(COBBLESTONE),
        ITEM_SMOOTH_STONE => Some(SMOOTH_STONE),
        ITEM_SAND => Some(SAND),
        ITEM_GRAVEL => Some(GRAVEL),
        ITEM_OAK_LOG => Some(OAK_LOG),
        ITEM_OAK_PLANKS => Some(OAK_PLANKS),
        ITEM_LEAVES => Some(LEAVES),
        ITEM_GLASS => Some(GLASS),
        ITEM_BRICK => Some(BRICK),
        ITEM_WHITE_WOOL => Some(WHITE_WOOL),
        ITEM_ROOF_TILE => Some(ROOF_TILE),
        ITEM_CLAY => Some(CLAY),
        ITEM_SNOW_BLOCK => Some(SNOW_BLOCK),
        ITEM_MOSSY_COBBLESTONE => Some(MOSSY_COBBLESTONE),
        ITEM_WHEAT_SEEDS => Some(WHEAT_FIRST),
        ITEM_WORKBENCH => Some(WORKBENCH),
        ITEM_POTATO => Some(POTATO_FIRST),
        ITEM_CARROT => Some(CARROT_FIRST),
        ITEM_DOOR => Some(DOOR_LOWER_FIRST),
        ITEM_BED => Some(BED_FOOT_SOUTH),
        ITEM_SAPLING => Some(SAPLING),
        _ => None,
    }
}

/// Block-to-item drop mapping. The mining-rule table owns mineability; short
/// grass and snow use special no-body output paths.
pub(crate) fn block_drop(block: u16) -> Option<u16> {
    match block {
        STONE => Some(ITEM_COBBLESTONE),
        DIRT | GRASS | FARMLAND_DRY | FARMLAND_WET => Some(ITEM_DIRT),
        STONE_BRICK => Some(ITEM_STONE_BRICK),
        COAL_ORE => Some(ITEM_COAL),
        IRON_ORE => Some(ITEM_RAW_IRON),
        FURNACE_BLOCK => Some(ITEM_FURNACE),
        IRON_BLOCK => Some(ITEM_IRON_BLOCK),
        CHEST_BLOCK => Some(ITEM_CHEST),
        LIGHT_BLOCK => Some(ITEM_LIGHT_BLOCK),
        COBBLESTONE => Some(ITEM_COBBLESTONE),
        SMOOTH_STONE => Some(ITEM_SMOOTH_STONE),
        SAND => Some(ITEM_SAND),
        GRAVEL => Some(ITEM_GRAVEL),
        OAK_LOG => Some(ITEM_OAK_LOG),
        OAK_PLANKS => Some(ITEM_OAK_PLANKS),
        BRICK => Some(ITEM_BRICK),
        WHITE_WOOL => Some(ITEM_WHITE_WOOL),
        ROOF_TILE => Some(ITEM_ROOF_TILE),
        CLAY => Some(ITEM_CLAY),
        SNOW_BLOCK => Some(ITEM_SNOW_BLOCK),
        MOSSY_COBBLESTONE => Some(ITEM_MOSSY_COBBLESTONE),
        WHEAT_FIRST..=WHEAT_IMMATURE_LAST => Some(ITEM_WHEAT_SEEDS),
        WHEAT_MATURE => Some(ITEM_WHEAT),
        WORKBENCH => Some(ITEM_WORKBENCH),
        POTATO_FIRST..=POTATO_MATURE => Some(ITEM_POTATO),
        CARROT_FIRST..=CARROT_MATURE => Some(ITEM_CARROT),
        DOOR_LOWER_FIRST..=DOOR_UPPER => Some(ITEM_DOOR),
        TORCH_STANDING..=TORCH_WALL_NEG_Z => Some(ITEM_TORCH),
        BED_FOOT_SOUTH..=BED_HEAD_EAST => Some(ITEM_BED),
        SAPLING => Some(ITEM_SAPLING),
        _ => None,
    }
}

/// The spent form of one durable item; armor expresses durability in place.
fn item_broken_form(item: u16) -> Option<u16> {
    match item {
        ITEM_STONE_PICKAXE => Some(ITEM_BROKEN_STONE_PICKAXE),
        ITEM_IRON_PICKAXE => Some(ITEM_BROKEN_IRON_PICKAXE),
        ITEM_STONE_HOE => Some(ITEM_BROKEN_STONE_HOE),
        ITEM_IRON_HOE => Some(ITEM_BROKEN_IRON_HOE),
        ITEM_WOODEN_SWORD => Some(ITEM_BROKEN_WOODEN_SWORD),
        ITEM_STONE_SWORD => Some(ITEM_BROKEN_STONE_SWORD),
        ITEM_IRON_SWORD => Some(ITEM_BROKEN_IRON_SWORD),
        ITEM_BOW => Some(ITEM_BROKEN_BOW),
        _ => None,
    }
}

/// Item-times-hit-face placement form, the exact
/// `core.PlaceableBlockAtFace` window (`packages/shared/core/block_properties.go`):
/// the torch is the only face-dependent item — top face stands, each horizontal
/// face takes the same-named wall form, the bottom face has no form. Every
/// other placeable item keeps its face-independent [`item_placement`] block.
fn placeable_block_at_face(item: u16, face: RayFace) -> Option<u16> {
    if item == ITEM_TORCH {
        return match face {
            RayFace::PosY => Some(TORCH_STANDING),
            RayFace::PosX => Some(TORCH_WALL_POS_X),
            RayFace::NegX => Some(TORCH_WALL_NEG_X),
            RayFace::PosZ => Some(TORCH_WALL_POS_Z),
            RayFace::NegZ => Some(TORCH_WALL_NEG_Z),
            _ => None,
        };
    }
    item_placement(item)
}

fn yaw_to_facing(yaw: f32) -> u8 {
    let yaw_norm = crate::core::actor_motion::normalize_yaw(yaw);
    let quarter = std::f32::consts::FRAC_PI_4;
    let three_quarters = 3.0 * quarter;
    if (-quarter..quarter).contains(&yaw_norm) {
        0
    } else if (quarter..three_quarters).contains(&yaw_norm) {
        1
    } else if yaw_norm >= three_quarters || yaw_norm < -three_quarters {
        2
    } else {
        3
    }
}

/// Closed door-lower form of one facing (`doorLowerID`,
/// `packages/server/sim/entity/door.go`; the frozen order in
/// `packages/shared/core/block.go` runs south/west/north/east, closed before
/// open).
fn door_lower_closed(facing: u8) -> u16 {
    DOOR_LOWER_FIRST + u16::from(facing) * 2
}

/// Bed foot form of one facing (`core.BedFootID` over `bedFootIDs`,
/// `packages/shared/core/bed.go`).
fn bed_foot_id(facing: u8) -> u16 {
    BED_FOOT_SOUTH + u16::from(facing)
}

/// Bed head form of one facing (`core.BedHeadID`): the head block is the
/// same-facing foot form shifted by four (`bedHeadIDs`, `core/bed.go`).
fn bed_head_id(facing: u8) -> u16 {
    BED_FOOT_SOUTH + u16::from(facing) + 4
}

/// Head-cell offset from the foot cell of one facing (`bedHeadOffsets`,
/// `packages/shared/core/bed.go`): south `+Z`, west `-X`, north `-Z`,
/// east `+X`.
fn bed_head_offset(facing: u8) -> (i32, i32) {
    match facing {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        _ => (1, 0),
    }
}

/// Chunk column of a world position (`core.BlockPos.Chunk`,
/// `packages/shared/core/pos.go`; the domain keeps its copy private to the
/// section codec). The shift is arithmetic so negative coordinates floor
/// toward negative infinity.
fn chunk_of(pos: BlockPos) -> ChunkPos {
    ChunkPos::new(pos.x() >> 4, pos.z() >> 4)
}

/// Chunk key of a cell in one dimension.
fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: chunk_of(pos),
    }
}

/// World center of one block cell, the anchor a mined batch drops at.
fn block_center(pos: BlockPos) -> FiniteVec3 {
    FiniteVec3::try_new([
        pos.x() as f32 + 0.5,
        pos.y() as f32 + 0.5,
        pos.z() as f32 + 0.5,
    ])
    .expect("block centers are finite")
}

/// One classified ray hit: the full observation of the first target cell and
/// the face the ray entered it through.
struct RayHit {
    observed: BlockObservation,
    face: RayFace,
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
            inside: hit.inside,
        })),
        Err(TargetRayError::InvalidRay | TargetRayError::VisitLimit) => {
            Err(RuleReject::Wire(RejectReason::InvalidRay))
        }
        Err(TargetRayError::Unobserved) => Err(unobserved),
    }
}

/// The neighbor cell across one entry face, the `adjacentBlock` translation
/// (`packages/server/sim/entity/placement.go`).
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

/// The observation basis every resolver must be able to certify: an active
/// actor record with its current pose and dimension, plus the environment
/// tunables. A missing actor or environment is `StaleObservation` rather
/// than a wire reject because it is the authority's own basis that is
/// unavailable, not the client payload that is invalid.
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
