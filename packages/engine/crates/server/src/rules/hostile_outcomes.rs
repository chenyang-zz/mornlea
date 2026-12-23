//! Bounded melee freeze and settlement over the authoritative tick overlay.
//!
//! Hostile choices are supplied by the pre-physics producer. This provider
//! freezes post-motion geometry, builds all intents before any cooldown write,
//! then validates live identity and stages each successful hit atomically.

use domain::items::{
    ITEM_ARROW, ITEM_BONE, ITEM_BOW, ITEM_BROKEN_BOW, ITEM_NONE, ITEM_ROTTEN_FLESH,
};
use domain::{
    BlockPos, ChunkPos, CombatHit, CombatTarget, Dimension, Event, EventRecipient, FiniteVec3,
    MotionState, MotionStateParts, RoutedEvent, SurvivalState, SurvivalStateParts,
};
use storage::{ItemStack, PlayerLocation};

use crate::core::actor_motion::{actor_body_height, actor_eye_height};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ChunkKey, CombatRuntime,
    DamageCause, DropBatch, DropSource, EnvironmentState, HostileMeleeBatch, InventoryPatch,
    MAX_PLAYERS, PhaseReport, Resource, RuleCall, RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::interaction::{
    RayBlockMode, RayError, RayFluidMode, RayShape, RayTraversalError, RayWorld, clip_world,
    look_direction, ray_distance_squared, ray_segment,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView, DropRehearsal, TickContext};
use crate::rules::player_survival::SurvivalDifficulty;
use crate::rules::{combat, inventory};

const MAX_ACTORS: usize = 104;
const MAX_INTENTS: usize = 72;
const REACH: f32 = 3.0;
#[cfg(test)]
const WALKER_KIND: u8 = 0;

#[derive(Clone)]
struct FrozenActor {
    key: ActorKey,
    body_identity: BodyIdentity,
    dimension: Dimension,
    position: [f32; 3],
    body_height: f32,
    on_ground: bool,
    in_water: bool,
    sprinting: bool,
    fall_distance: f32,
    yaw: f32,
    pitch: f32,
    health: u8,
    hostile_attack_cooldown: u32,
    prev_hostile_attack_cooldown: u32,
    hurt_cooldown: u32,
    prev_hurt_cooldown: u32,
    combat: CombatRuntime,
    prev_combat: CombatRuntime,
    primary: bool,
    hostile_kind: u8,
    selected_slot: usize,
    selected: ItemStack,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BodyIdentity {
    Player(storage::PlayerId),
    Mob(u64),
}

struct Intent {
    attacker: usize,
    victim: usize,
    damage: f32,
    strength: f32,
    player_attack: bool,
}

pub struct CombatFrame {
    tick: u64,
    difficulty: SurvivalDifficulty,
    actors: Vec<FrozenActor>,
    intents: Vec<Intent>,
}

pub struct CombatOutcome {
    pub report: PhaseReport,
    pub damaged_players: Vec<SessionKey>,
}

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::Combat => {
            if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
                return Err(ServerError::InvalidInput {
                    field: "combat_call",
                });
            }
            let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[])?;
            Ok(advance(ctx, &empty)?.report)
        }
        RulePhase::HostilePlayerDeaths => {
            if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
                return Err(ServerError::InvalidInput {
                    field: "combat_call",
                });
            }
            settle_deaths(ctx)
        }
        _ => Err(ServerError::InvalidInput {
            field: "combat_call",
        }),
    }
}

pub fn advance(
    ctx: &mut TickContext<'_>,
    attacks: &HostileMeleeBatch,
) -> Result<CombatOutcome, ServerError> {
    let frame = freeze(ctx, attacks)?;
    settle_frame(ctx, frame)
}

pub fn freeze(
    ctx: &TickContext<'_>,
    attacks: &HostileMeleeBatch,
) -> Result<CombatFrame, ServerError> {
    freeze_with_limits(ctx, attacks, MAX_ACTORS, MAX_INTENTS)
}

// ---------------------------------------------------------------------
// Hostile and player death outputs and reset (`settleHostileDeaths`,
// `settleDeaths`, `beginReset`).
// ---------------------------------------------------------------------

/// Teleport target (`beginReset` with the bed-respawn preference): the live
/// body respawn position wins when present and well-formed, else the world
/// spawn anchor column at `MaxY + 1` with zeroed velocity. `None` only on
/// corrupt metadata, which refuses the teleport lane alone.
fn teleport_target(
    view: &AuthorityReadView<'_>,
    save: &storage::PlayerSave,
) -> Option<(Dimension, [f32; 3])> {
    if save.respawn_present
        && let (Ok(dimension), Ok(position)) = (
            Dimension::new(u8::try_from(save.respawn_dimension).ok()?),
            FiniteVec3::try_new(save.respawn_position),
        )
    {
        return Some((dimension, position.get()));
    }
    let (dimension, anchor) = view.spawn_anchor()?;
    Some((
        dimension,
        [
            anchor.x() as f32 * 16.0 + 0.5,
            ANCHOR_RESPAWN_Y,
            anchor.z() as f32 * 16.0 + 0.5,
        ],
    ))
}

mod freeze;
#[cfg(test)]
use self::freeze::aabb_distance;
use self::freeze::freeze_with_limits;
mod settlement;
pub use self::settlement::settle_frame;
mod deaths;
pub(crate) use self::deaths::death_candidates;
use self::deaths::{ANCHOR_RESPAWN_Y, settle_deaths};
mod loot;
#[cfg(test)]
use self::loot::{bone_thrower_rolls, clamp_block_to_chunk, nightwalker_rotten_flesh_count};
pub(crate) use self::loot::{death_block, drop_player_stack};
use self::loot::{death_origin, hostile_loot_batch, ring_order_key};
#[cfg(test)]
mod tests;
