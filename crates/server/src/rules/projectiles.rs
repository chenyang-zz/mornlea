//! Transient projectile flight and player bow draw.

use crate::core::actor_motion::actor_body_height;
use crate::core::interaction::{
    RayBlockMode, RayError, RayFluidMode, RayShape, RayTraversalError, RayWorld, clip_world,
    ray_distance_squared,
};
use domain::items::{ITEM_ARROW, ITEM_BOW, ITEM_BROKEN_BOW};
use domain::{
    BlockPos, ChunkPos, CombatHit, CombatTarget, Dimension, Event, EventRecipient, FiniteVec3,
    MotionState, MotionStateParts, ProjectileId, ProjectileKind, RejectReason, RoutedEvent,
    SurvivalState, SurvivalStateParts,
};
use storage::ItemStack;

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, BowProgress, DamageCause,
    InventoryPatch, MAX_PLAYERS, PhaseReport, ProjectileRecord, Resource, RuleCall, RuleEffect,
    RulePhase, RuleReject, ServerError, SessionKey, StuckProjectile,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView, TickContext};
use crate::rules::combat;
use crate::rules::crafting::{add_stack, can_repack};
use crate::rules::inventory;
use crate::rules::player_survival::SurvivalDifficulty;

const MAX_PROJECTILES: usize = domain::MAX_RESIDENT_PROJECTILES;
const MAX_SCOPES: usize = MAX_PLAYERS as usize;
const MAX_RAY_CELLS: usize = 512;
const MIN_Y: f32 = -64.0;
const MAX_Y: f32 = 320.0;
const PROJECTILE_SALT: u64 = 0x5052_4f4a_4543_5449;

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
    picked_up_by: Option<SessionKey>,
}

fn flight_step(effect: RuleEffect) -> Option<FlightStep> {
    Some(FlightStep {
        effect,
        event: None,
        picked_up_by: None,
    })
}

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

pub struct ProjectileOutcome {
    pub report: PhaseReport,
    pub damaged_players: Vec<SessionKey>,
}

pub fn advance(
    ctx: &mut TickContext<'_>,
    scopes: &[ProjectileScope],
) -> Result<ProjectileOutcome, ServerError> {
    if scopes.len() > MAX_SCOPES || scopes.iter().any(|scope| scope.radius > i64::MAX as u64) {
        return Err(ServerError::InvalidInput {
            field: "projectile_scopes",
        });
    }
    if ctx.read().projectiles().is_empty() {
        return Ok(ProjectileOutcome {
            report: report(0, 0),
            damaged_players: Vec::new(),
        });
    }
    let mut before_health: [Option<(SessionKey, f32)>; MAX_PLAYERS as usize] =
        [None; MAX_PLAYERS as usize];
    let mut player_count = 0usize;
    for actor in ctx.read().actors() {
        let ActorKey::Player(session) = actor.key else {
            continue;
        };
        if actor.lifecycle == ActorLifecycle::Active && player_count < before_health.len() {
            before_health[player_count] = Some((session, player_health(actor)));
            player_count += 1;
        }
    }
    before_health[..player_count]
        .sort_unstable_by_key(|entry| entry.expect("populated player entry").0);
    let mut records = ctx.read().projectiles().to_vec();
    records.sort_by_key(|record| record.id);
    let mut applied = 0;
    for before in &records {
        let step = flight_effect(&ctx.read(), before, scopes)?;
        if let Some(step) = step {
            ctx.stage(step.effect).map_err(|_| ServerError::Internal {
                invariant: "projectile flight stage",
            })?;
            if let Some(session) = step.picked_up_by {
                ctx.record_inventory_publication_dirty(session);
            }
            if let Some(event) = step.event {
                ctx.emit(event)?;
            }
            applied += 1;
        }
    }
    let mut damaged_players = Vec::new();
    for entry in before_health[..player_count].iter().flatten() {
        let (session, health) = *entry;
        let decreased = ctx
            .read()
            .actor(ActorKey::Player(session))
            .is_some_and(|actor| player_health(actor) < health);
        if decreased {
            damaged_players.push(session);
        }
    }
    Ok(ProjectileOutcome {
        report: report(records.len(), applied),
        damaged_players,
    })
}

fn player_health(actor: &ActorRecord) -> f32 {
    match &actor.body {
        ActorBody::Player(body) => {
            domain::survival::resolve_health(body.health, actor.survival.health())
        }
        _ => f32::from(actor.survival.health()),
    }
}

fn flight_effect(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
    scopes: &[ProjectileScope],
) -> Result<Option<FlightStep>, ServerError> {
    if let Some(stuck) = before.stuck.as_deref() {
        return step_in_ground(view, before, *stuck, scopes);
    }
    if before.age >= combat::PROJECTILE_MAX_AGE {
        return Ok(flight_step(remove(before)));
    }
    let previous = before.position.get();
    let old_velocity = before.velocity.get();
    let delta = old_velocity;
    let next = [
        previous[0] + delta[0],
        previous[1] + delta[1],
        previous[2] + delta[2],
    ];
    if !old_velocity
        .iter()
        .chain(next.iter())
        .all(|part| part.is_finite())
    {
        return Ok(flight_step(remove(before)));
    }
    let block = block_hit(view, before.dimension, previous, delta)?;
    let entity = entity_hit(view, before, previous, delta);
    if let Some((target, entity_t)) = entity
        && block.is_none_or(|wall| entity_t < wall.t)
    {
        return Ok(Some(impact_effect(view, before, target, old_velocity)?));
    }
    if let Some(wall) = block {
        if before.kind == ProjectileKind::Arrow {
            if !(MIN_Y..MAX_Y).contains(&wall.point[1])
                || !subscribed(before.dimension, wall.point, scopes)
            {
                return Ok(flight_step(remove(before)));
            }
            let Ok(position) = FiniteVec3::try_new(wall.point) else {
                return Ok(flight_step(remove(before)));
            };
            let mut after = before.clone();
            after.position = position;
            after.velocity = FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
                invariant: "projectile stick velocity",
            })?;
            after.critical = false;
            after.stuck = Some(Box::new(StuckProjectile {
                block: wall.block,
                cell: wall.pos,
                ticks: 0,
            }));
            after.age = before.age.saturating_add(1);
            return Ok(flight_step(RuleEffect::Projectile {
                before: Some(before.clone()),
                after: Some(after),
            }));
        }
        return Ok(flight_step(remove(before)));
    }
    if !(MIN_Y..MAX_Y).contains(&next[1]) || !subscribed(before.dimension, next, scopes) {
        return Ok(flight_step(remove(before)));
    }
    let drag = if in_water(view, before.dimension, next) {
        combat::ARROW_WATER_DRAG
    } else {
        combat::ARROW_AIR_DRAG
    };
    let next_velocity = [
        old_velocity[0] * drag,
        old_velocity[1] * drag - combat::ARROW_GRAVITY,
        old_velocity[2] * drag,
    ];
    if !next_velocity.iter().all(|part| part.is_finite()) {
        return Ok(flight_step(remove(before)));
    }
    let mut after = before.clone();
    after.velocity = FiniteVec3::try_new(next_velocity).map_err(|_| ServerError::Internal {
        invariant: "projectile finite velocity",
    })?;
    after.position = FiniteVec3::try_new(next).map_err(|_| ServerError::Internal {
        invariant: "projectile finite position",
    })?;
    after.age = before.age.saturating_add(1);
    Ok(flight_step(RuleEffect::Projectile {
        before: Some(before.clone()),
        after: Some(after),
    }))
}

fn step_in_ground(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
    stuck: StuckProjectile,
    scopes: &[ProjectileScope],
) -> Result<Option<FlightStep>, ServerError> {
    let position = before.position.get();
    if !(MIN_Y..MAX_Y).contains(&position[1]) || !subscribed(before.dimension, position, scopes) {
        return Ok(flight_step(remove(before)));
    }
    if view
        .block(before.dimension, stuck.cell)
        .is_some_and(|actual| actual != stuck.block)
    {
        let mut after = before.clone();
        after.stuck = None;
        after.critical = false;
        after.velocity = FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
            invariant: "projectile unstick velocity",
        })?;
        after.age = before.age.saturating_add(1);
        return Ok(flight_step(RuleEffect::Projectile {
            before: Some(before.clone()),
            after: Some(after),
        }));
    }
    if before.kind == ProjectileKind::Arrow
        && let Some(step) = try_pickup_arrow(view, before)?
    {
        return Ok(Some(step));
    }
    let next_ground_ticks = stuck.ticks.saturating_add(1);
    if next_ground_ticks >= combat::ARROW_IN_GROUND_DESPAWN_TICKS {
        return Ok(flight_step(remove(before)));
    }
    let mut after = before.clone();
    after.stuck = Some(Box::new(StuckProjectile {
        ticks: next_ground_ticks,
        ..stuck
    }));
    after.age = before.age.saturating_add(1);
    Ok(flight_step(RuleEffect::Projectile {
        before: Some(before.clone()),
        after: Some(after),
    }))
}

fn try_pickup_arrow(
    view: &AuthorityReadView<'_>,
    before: &ProjectileRecord,
) -> Result<Option<FlightStep>, ServerError> {
    let mut candidates: Vec<(SessionKey, [f32; 3], f32)> = view
        .online_players()
        .filter(|actor| actor.dimension == before.dimension && actor.survival.health() > 0)
        .filter_map(|actor| match actor.key {
            ActorKey::Player(session) => Some((
                session,
                actor.motion.position().get(),
                actor_body_height(view, actor.key),
            )),
            _ => None,
        })
        .collect();
    candidates.sort_unstable_by_key(|(session, _, _)| *session);
    let arrow_pos = before.position.get();
    let stack = ItemStack {
        item: ITEM_ARROW,
        count: 1,
        durability: 0,
    };
    for (session, feet, height) in candidates {
        if !combat::drop_in_pickup_area(arrow_pos, feet, height) {
            continue;
        }
        let actor = ActorKey::Player(session);
        let Some(inventory) = view.inventory(actor).copied() else {
            continue;
        };
        let (slots, remainder) = add_stack(&inventory.slots, stack);
        if remainder.count != 0 || !can_repack(&slots, &inventory.crafting) {
            continue;
        }
        let mut after = inventory;
        after.slots = slots;
        let patch = InventoryPatch::try_new(actor, inventory, after).map_err(|_| {
            ServerError::Internal {
                invariant: "arrow pickup inventory",
            }
        })?;
        return Ok(Some(FlightStep {
            effect: RuleEffect::Compound(vec![remove(before), RuleEffect::Inventory(patch)]),
            event: None,
            picked_up_by: Some(session),
        }));
    }
    Ok(None)
}

fn in_water(view: &AuthorityReadView<'_>, dimension: Dimension, position: [f32; 3]) -> bool {
    let cell = position.map(|v| f64::from(v).floor());
    if cell
        .iter()
        .any(|&v| !v.is_finite() || v < f64::from(i32::MIN) || v > f64::from(i32::MAX))
    {
        return false;
    }
    let pos = BlockPos::new(cell[0] as i32, cell[1] as i32, cell[2] as i32);
    view.block(dimension, pos).is_some_and(world::is_water)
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
use self::impact::{block_hit, entity_hit, impact_effect, subscribed};
mod bow;
use self::bow::bow_draw;
pub use self::bow::{derive_spawn_id, spawn};
