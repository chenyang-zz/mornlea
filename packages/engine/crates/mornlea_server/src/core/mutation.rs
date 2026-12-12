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

use domain::items::{HOTBAR_SLOTS, INVENTORY_SLOTS, ITEM_NONE, ITEM_TORCH};
use domain::mining::{BED_FOOT_SOUTH, DOOR_LOWER_FIRST, DOOR_UPPER, is_bed, is_door, is_sapling};
pub(crate) use domain::mining::{is_crop, is_farmland, is_snow_layer, is_wild_grass, mining_rule};
use domain::{
    BlockPos, ChunkPos, CompanionId, ContainerKind, Dimension, FiniteVec3, PlacementIntent,
    PlayerControl, RejectReason, registered_block,
};
use engine::native::contracts::raycast::{Ray, RayCursor, RayFace, RaycastOp};
use engine::native::raycast::NativeRaycast;
use storage::ItemStack;

use super::contracts::{
    ActorKey, ActorLifecycle, BlockObservation, BlockTxn, BlockWrite, CapturedContainer, ChunkKey,
    ContainerRecord, ContainerSlots, DropBatch, DropSource, EnvironmentState, InventoryPatch,
    InventoryRecord, MutationProducer, ResolvedMining, ResolvedPlacement, RuleReject,
};
use super::interaction::{look_direction, normalized_direction, target_block};
use super::state::{AuthorityReadView, ObservationTrace};
use crate::rules::harvest;
use std::cell::RefCell;

mod support;
use support::{
    placement_overlaps_player, placement_support_block, require_air, require_single_cell_support,
    require_support, shape_overlaps_player,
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
pub use companions::{resolve_companion_mine, resolve_companion_place};

// Stable block numbers, mirrored from the frozen const block in
// `packages/shared/core/block.go`. Only the numbers this module reads are
// named; predicates below own the ranges.
const AIR: u16 = 0; // `core.AirID`
const GLASS: u16 = 20; // `core.GlassID`
const LEAVES: u16 = 19; // `core.LeavesID`
const FURNACE_BLOCK: u16 = 9; // `core.FurnaceID`
const CHEST_BLOCK: u16 = 11; // `core.ChestID`
const TORCH_STANDING: u16 = 71; // `core.TorchStandingID`
const TORCH_WALL_POS_X: u16 = 72; // `core.TorchWallPosXID`
const TORCH_WALL_NEG_X: u16 = 73; // `core.TorchWallNegXID`
const TORCH_WALL_POS_Z: u16 = 74; // `core.TorchWallPosZID`
const TORCH_WALL_NEG_Z: u16 = 75; // `core.TorchWallNegZID`

/// Reports whether a block number is one of the eight fluid forms
/// (`core.IsFluid`, `packages/shared/core/fluid.go`).
pub(crate) fn is_fluid(block: u16) -> bool {
    (27..=34).contains(&block)
}

/// Reports whether a block number uses plant semantics (`core.IsPlant`).
fn is_plant(block: u16) -> bool {
    is_crop(block) || is_wild_grass(block) || is_sapling(block)
}

/// Reports whether a block number is a torch form (`core.IsTorch`,
/// `packages/shared/core/block_properties.go`).
pub(crate) fn is_torch(block: u16) -> bool {
    (TORCH_STANDING..=TORCH_WALL_NEG_Z).contains(&block)
}

/// Item-to-block placement mapping, the exact `core.ItemPlacement` table
/// (`packages/shared/core/item.go`): the block one placeable item writes.
/// The torch is absent on purpose — its form depends on the hit face and is
/// resolved by [`placeable_block_at_face`].
fn item_placement(item: u16) -> Option<u16> {
    match item {
        1 => Some(2),   // ItemStone -> StoneID
        2 => Some(3),   // ItemDirt -> DirtID
        3 => Some(4),   // ItemGrass -> GrassID
        4 => Some(6),   // ItemStoneBrick -> StoneBrickID
        8 => Some(9),   // ItemFurnace -> FurnaceID
        9 => Some(10),  // ItemIronBlock -> IronBlockID
        14 => Some(11), // ItemChest -> ChestID
        15 => Some(12), // ItemLightBlock -> LightBlockID
        16 => Some(13), // ItemCobblestone -> CobblestoneID
        17 => Some(14), // ItemSmoothStone -> SmoothStoneID
        18 => Some(15), // ItemSand -> SandID
        19 => Some(16), // ItemGravel -> GravelID
        20 => Some(17), // ItemOakLog -> OakLogID
        21 => Some(18), // ItemOakPlanks -> OakPlanksID
        22 => Some(19), // ItemLeaves -> LeavesID
        23 => Some(20), // ItemGlass -> GlassID
        24 => Some(21), // ItemBrick -> BrickID
        25 => Some(22), // ItemWhiteWool -> WhiteWoolID
        26 => Some(23), // ItemRoofTile -> RoofTileID
        27 => Some(24), // ItemClay -> ClayID
        28 => Some(25), // ItemSnowBlock -> SnowBlockID
        29 => Some(26), // ItemMossyCobblestone -> MossyCobblestoneID
        34 => Some(37), // ItemWheatSeeds -> WheatStage0ID
        38 => Some(45), // ItemWorkbench -> WorkbenchID
        40 => Some(46), // ItemPotato -> PotatoStage0ID
        41 => Some(54), // ItemCarrot -> CarrotStage0ID
        43 => Some(62), // ItemDoor -> DoorLowerSouthClosed
        46 => Some(76), // ItemBed -> BedFootSouthID
        57 => Some(89), // ItemSapling -> SaplingID
        _ => None,
    }
}

/// Block-to-item drop mapping, the exact `core.BlockDrop` table
/// (`packages/shared/core/item.go`). The mining-rule table owns mineability;
/// short grass and snow use special no-body output paths, while protected
/// blocks have no progression (`packages/server/sim/entity/mining.go`).
pub(crate) fn block_drop(block: u16) -> Option<u16> {
    match block {
        2 => Some(1),        // StoneID -> ItemStone
        3 => Some(2),        // DirtID -> ItemDirt
        4 => Some(3),        // GrassID -> ItemGrass
        6 => Some(4),        // StoneBrickID -> ItemStoneBrick
        7 => Some(5),        // CoalOreID -> ItemCoal
        8 => Some(6),        // IronOreID -> ItemRawIron
        9 => Some(8),        // FurnaceID -> ItemFurnace
        10 => Some(9),       // IronBlockID -> ItemIronBlock
        11 => Some(14),      // ChestID -> ItemChest
        12 => Some(15),      // LightBlockID -> ItemLightBlock
        13 => Some(16),      // CobblestoneID -> ItemCobblestone
        14 => Some(17),      // SmoothStoneID -> ItemSmoothStone
        15 => Some(18),      // SandID -> ItemSand
        16 => Some(19),      // GravelID -> ItemGravel
        17 => Some(20),      // OakLogID -> ItemOakLog
        18 => Some(21),      // OakPlanksID -> ItemOakPlanks
        19 => Some(22),      // LeavesID -> ItemLeaves
        20 => Some(23),      // GlassID -> ItemGlass
        21 => Some(24),      // BrickID -> ItemBrick
        22 => Some(25),      // WhiteWoolID -> ItemWhiteWool
        23 => Some(26),      // RoofTileID -> ItemRoofTile
        24 => Some(27),      // ClayID -> ItemClay
        25 => Some(28),      // SnowBlockID -> ItemSnowBlock
        26 => Some(29),      // MossyCobblestoneID -> ItemMossyCobblestone
        35 | 36 => Some(2),  // FarmlandDryID/FarmlandWetID -> ItemDirt
        37..=43 => Some(34), // WheatStage0ID..WheatStage6ID -> ItemWheatSeeds
        44 => Some(35),      // WheatStage7ID -> ItemWheat
        45 => Some(38),      // WorkbenchID -> ItemWorkbench
        46..=53 => Some(40), // PotatoStage0ID..PotatoStage7ID -> ItemPotato
        54..=61 => Some(41), // CarrotStage0ID..CarrotStage7ID -> ItemCarrot
        62..=70 => Some(43), // door forms -> ItemDoor
        71..=75 => Some(44), // torch forms -> ItemTorch
        76..=83 => Some(46), // bed forms -> ItemBed
        89 => Some(57),      // SaplingID -> ItemSapling
        _ => None,
    }
}

/// The spent form of one durable item, the exact `core.ItemBrokenForm` table
/// (`packages/shared/core/item.go`); armor has no broken form because its
/// durability is expressed in place.
fn item_broken_form(item: u16) -> Option<u16> {
    match item {
        10 => Some(12), // ItemStonePickaxe -> ItemBrokenStonePickaxe
        11 => Some(13), // ItemIronPickaxe -> ItemBrokenIronPickaxe
        30 => Some(32), // ItemStoneHoe -> ItemBrokenStoneHoe
        31 => Some(33), // ItemIronHoe -> ItemBrokenIronHoe
        47 => Some(50), // ItemWoodenSword -> ItemBrokenWoodenSword
        48 => Some(51), // ItemStoneSword -> ItemBrokenStoneSword
        49 => Some(52), // ItemIronSword -> ItemBrokenIronSword
        62 => Some(65), // ItemBow -> ItemBrokenBow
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

/// Horizontal facing from yaw, the exact `yawToDoorDir` sector rule
/// (`packages/server/sim/entity/door.go`): south 0, west 1, north 2, east 3
/// over the yaw normalized to `[-pi, pi)`.
fn yaw_to_facing(yaw: f32) -> u8 {
    let two_pi = 2.0 * std::f64::consts::PI;
    let mut normalized = f64::from(yaw) + std::f64::consts::PI;
    normalized %= two_pi;
    if normalized < 0.0 {
        normalized += two_pi;
    }
    let yaw_norm = (normalized - std::f64::consts::PI) as f32;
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

/// Solid-support predicate for door and bed placement (`isSolidSupport`,
/// `packages/server/sim/entity/door.go`): farmland, or any registered,
/// non-air, non-glass, non-leaves, non-fluid, non-plant, non-door block.
fn solid_support(block: u16) -> bool {
    is_farmland(block)
        || (registered_block(block)
            && block != AIR
            && block != GLASS
            && block != LEAVES
            && !is_fluid(block)
            && !is_plant(block)
            && !is_door(block))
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
}

/// Walks the F1 ray kernel (`NativeRaycast`) batch by batch and classifies
/// every traversed cell against the view: an unobserved cell reports
/// `unobserved` (the authority cannot certify geometry it has not observed),
/// cells the shared `target_block` classifier passes over continue the walk,
/// and the first target cell is the hit. The origin record is classified like
/// any other cell, so a ray starting inside a solid cell hits it with the
/// `Origin` face.
fn cast_interaction_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
    unobserved: RuleReject,
) -> Result<Option<RayHit>, RuleReject> {
    let normalized =
        normalized_direction(direction).ok_or(RuleReject::Wire(RejectReason::InvalidRay))?;
    let mut cursor = RayCursor::try_new(Ray {
        origin,
        direction: normalized,
        maximum: reach,
    })
    .map_err(|_| RuleReject::Wire(RejectReason::InvalidRay))?;
    loop {
        let batch = NativeRaycast
            .next_batch(&mut cursor)
            .map_err(|_| RuleReject::Wire(RejectReason::InvalidRay))?;
        for record in batch.records() {
            let cell = BlockPos::new(record.cell[0], record.cell[1], record.cell[2]);
            match view.observation(dimension, cell) {
                None => return Err(unobserved),
                Some(observed) if !target_block(view, dimension, cell, observed.block) => {}
                Some(observed) => {
                    return Ok(Some(RayHit {
                        observed,
                        face: record.face,
                    }));
                }
            }
        }
        if batch.is_done() {
            return Ok(None);
        }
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
        RayFace::Origin => (0, 0, 0),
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
        eye: [
            position[0],
            position[1] + tunables.eye_height(),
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
