//! Transient projectile flight and player bow draw.
//!
//! Go's `projectile.go` owns gravity, segment collision, lifetime and the
//! sorted bounded projectile set. `bow.go` owns draw interruption and the
//! debit-before-spawn order. Each hit settles before the next projectile;
//! later phases own death, drops and respawn.
//! Ready subscription squares and hostile ranged decisions come from the
//! serial reducer, never from a client or from this provider's own state.

use crate::core::interaction::target_block;
use domain::{
    BlockPos, ChunkPos, CombatHit, CombatTarget, Dimension, Event, EventRecipient, FiniteVec3,
    MotionState, MotionStateParts, ProjectileId, ProjectileKind, RejectReason, RoutedEvent,
    SurvivalState, SurvivalStateParts,
};
use engine::native::contracts::raycast::{Ray, RayCursor, RaycastOp};
use engine::native::raycast::NativeRaycast;
use storage::ItemStack;

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, BowProgress, DamageCause, InventoryPatch,
    MAX_PLAYERS, PhaseReport, ProjectileRecord, Resource, RuleCall, RuleEffect, RulePhase,
    RuleReject, ServerError, SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::inventory;

const MAX_PROJECTILES: usize = 128;
/// One flight scope per online player.
const MAX_SCOPES: usize = MAX_PLAYERS as usize;
const MAX_RAY_BATCHES: usize = 8;
const MAX_RAY_CELLS: usize = MAX_RAY_BATCHES * 64;
const GRAVITY_STEP: f32 = 18.0 * 0.05;
const DELTA_SECONDS: f32 = 0.05;
const MAX_AGE: u32 = 100;
const MIN_Y: f32 = -64.0;
const MAX_Y: f32 = 320.0;
const BOW: u16 = 62;
const ARROW: u16 = 63;
const BROKEN_BOW: u16 = 65;
const MIN_DRAW: u16 = 6;
const FULL_DRAW: u16 = 20;
const PROJECTILE_SALT: u64 = 0x5052_4f4a_4543_5449;

/// One reducer supplied Ready session subscription square. The reducer
/// preserves the session's actual dimension, center and effective radius;
/// an unloaded cell inside this square remains eligible for flight.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectileScope {
    pub dimension: Dimension,
    pub center: ChunkPos,
    pub radius: u64,
}

fn report(examined: usize, applied: usize) -> PhaseReport {
    PhaseReport {
        examined,
        applied,
        carried: 0,
        rejected: 0,
    }
}

struct FlightStep {
    effect: RuleEffect,
    event: Option<RoutedEvent>,
}

fn flight_step(effect: RuleEffect) -> Option<FlightStep> {
    Some(FlightStep {
        effect,
        event: None,
    })
}

/// The per-player draw entry and the empty batch shape of projectile flight.
/// The reducer calls [`advance`] with the Ready scope snapshot for the batch.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    match call.phase {
        RulePhase::BowDraw => {
            let Some(actor @ ActorKey::Player(_)) = call.actor else {
                return Err(ServerError::InvalidInput { field: "actor" });
            };
            bow_draw(ctx, actor)
        }
        RulePhase::ProjectileStep if call.actor.is_none() => Ok(report(0, 0)),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

/// One settled flight batch: the phase report plus the player sessions whose
/// health actually decreased during the advance. The victim list mirrors the
/// combat outcome shape beside it: the serial reducer unions both lists into
/// the explicit sleep input, so no wire-event inference is needed downstream.
/// Armor absorbs through the same reduction the impact path stages, so a hit
/// that deals no damage is not a victim; healing never happens mid-advance,
/// so every decrease is this batch's damage.
pub struct ProjectileOutcome {
    pub report: PhaseReport,
    pub damaged_players: Vec<SessionKey>,
}

/// Advances the bounded, ID-ordered flight set once. Scope validation is
/// complete before any projectile mutation; each flight record then settles
/// its own remove, update or hit as an exact-before staged effect.
pub fn advance(
    ctx: &mut TickContext<'_>,
    scopes: &[ProjectileScope],
) -> Result<ProjectileOutcome, ServerError> {
    if scopes.len() > MAX_SCOPES || scopes.iter().any(|scope| scope.radius > i64::MAX as u64) {
        return Err(ServerError::InvalidInput {
            field: "projectile_scopes",
        });
    }
    // At most one health lane per resident player: the ceiling is structural,
    // so the pre-step snapshot below always covers every player the advance
    // can damage.
    let mut before_health: Vec<(SessionKey, u8)> = Vec::new();
    for actor in ctx.read().actors() {
        let ActorKey::Player(session) = actor.key else {
            continue;
        };
        if actor.lifecycle == ActorLifecycle::Active {
            before_health.push((session, actor.survival.health()));
        }
    }
    before_health.sort_unstable();
    let mut records = ctx.read().projectiles().to_vec();
    records.sort_by_key(|record| record.id);
    let mut applied = 0;
    for before in &records {
        let step = flight_effect(&ctx.read(), before, scopes)?;
        if let Some(step) = step {
            ctx.stage(step.effect).map_err(|_| ServerError::Internal {
                invariant: "projectile flight stage",
            })?;
            if let Some(event) = step.event {
                ctx.emit(event)?;
            }
            applied += 1;
        }
    }
    let mut damaged_players = Vec::new();
    for (session, health) in before_health {
        let decreased = ctx
            .read()
            .actor(ActorKey::Player(session))
            .is_some_and(|actor| actor.survival.health() < health);
        if decreased {
            damaged_players.push(session);
        }
    }
    Ok(ProjectileOutcome {
        report: report(records.len(), applied),
        damaged_players,
    })
}

fn flight_effect(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
    scopes: &[ProjectileScope],
) -> Result<Option<FlightStep>, ServerError> {
    if before.age >= MAX_AGE {
        return Ok(flight_step(remove(before)));
    }
    let previous = before.position.get();
    let old_velocity = before.velocity.get();
    let velocity = [
        old_velocity[0],
        old_velocity[1] - GRAVITY_STEP,
        old_velocity[2],
    ];
    let delta = velocity.map(|component| component * DELTA_SECONDS);
    let next = [
        previous[0] + delta[0],
        previous[1] + delta[1],
        previous[2] + delta[2],
    ];
    if !velocity
        .iter()
        .chain(next.iter())
        .all(|part| part.is_finite())
    {
        return Ok(flight_step(remove(before)));
    }
    let block_t = block_hit_t(view, before.dimension, previous, delta)?;
    let entity = entity_hit(view, before, previous, delta);
    if let Some((target, entity_t)) = entity
        && block_t.is_none_or(|wall_t| entity_t < wall_t)
    {
        return Ok(Some(impact_effect(view, before, target, velocity)?));
    }
    if block_t.is_some() {
        return Ok(flight_step(remove(before)));
    }
    if !(MIN_Y..MAX_Y).contains(&next[1]) || !subscribed(before.dimension, next, scopes) {
        return Ok(flight_step(remove(before)));
    }
    let mut after = before.clone();
    after.velocity = FiniteVec3::try_new(velocity).map_err(|_| ServerError::Internal {
        invariant: "projectile finite velocity",
    })?;
    after.position = FiniteVec3::try_new(next).map_err(|_| ServerError::Internal {
        invariant: "projectile finite position",
    })?;
    after.age += 1;
    Ok(flight_step(RuleEffect::Projectile {
        before: Some(before.clone()),
        after: Some(after),
    }))
}

fn remove(before: &ProjectileRecord) -> RuleEffect {
    RuleEffect::Projectile {
        before: Some(before.clone()),
        after: None,
    }
}

fn target_error() -> ServerError {
    ServerError::InvalidInput {
        field: "projectile_target",
    }
}

mod impact;
use self::impact::{block_hit_t, entity_hit, impact_effect, subscribed};
mod bow;
use self::bow::bow_draw;
pub use self::bow::{derive_spawn_id, spawn};
