//! Player survival authority: regen, starvation, oxygen, fall and legacy respawn.
//!
//! This provider owns three per-actor calls: `PlayerRegenStarvation` (pre-motion
//! regen and starvation), `PlayerPrePhysicsOxygen` (pre-physics eye-submersion
//! oxygen plus raw held-control staging), and `PlayerPostPhysics`
//! (post-step peak tracking, fall settlement and the confirmed-pose emission).
//! It consumes the accepted motion provider's post-movement state and settles
//! only survival state and damage. Eating settlement, inventory, mining and
//! sleep belong to their own nodes; this provider clears the eating progress
//! marker and bow progress that real damage interrupts and emits the damage
//! observation the sleep node consumes to wake sleepers.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/health_regen.go` (`advanceHealthRegen`,
//!   `regenHungerThreshold`, `restoreFullHunger`, `resetRegenTimer`): the
//!   since-damage counter, the hunger gate after the increment, the
//!   above-100 modulo-40 heal with its 6000 exhaustion charge, and the
//!   peaceful full-hunger restore after the shared charge.
//! - `packages/server/sim/entity/hunger.go` (`advanceStarvation`,
//!   `applyExhaustion`, `resetHunger`): the starvation timer with its peaceful
//!   skip and non-hard one-health floor, the wide-accumulation threshold loop,
//!   and the fixed respawn hunger values.
//! - `packages/server/sim/entity/oxygen.go` (`advanceOxygen`): immediate
//!   refill out of water, one-per-tick drain while submerged, and the
//!   20-tick damage interval at zero oxygen.
//! - `packages/server/sim/entity/player.go` (`advanceActivePlayers`,
//!   `applyFallDamage`, `applyDamage`, `beginReset`): the sprint gates, the
//!   fall curve through the shared damage entry, the damage side effects, and
//!   the transient half of the reset this provider replays.
//! - `packages/server/sim/entity/death.go` (`settleDeath`): legacy death restores
//!   full health and fixed hunger while keeping the unverified bed record.
//!   Actual source death belongs to the serial consumer after all damage.
//! - `packages/server/sim/entity/placement.go` (`validPlayerInput`,
//!   `validPlayerLook`): the held-input validity this provider reuses to pick
//!   the suppressed control.
//! - `packages/shared/physics/submersion.go`
//!   (`SubmersionFlagsWithTunables`): eye and body immersion derived from the
//!   staged blocks; unobserved cells read as non-fluid, so immersion is never
//!   invented from missing data.
//! - `packages/server/sim/contract/contract.go` (`PlayerUpdate`,
//!   `TickResult`): the confirmed pose carries the tick and the last input
//!   sequence. Environmental damage emits one victim-routed combat hit naming
//!   the existing tick, the applied damage and the player kind: the frozen
//!   `CombatHit` shape carries no target identity to invent, and the sleep
//!   node consumes these observations to wake sleepers (Go emits `CombatHit`
//!   only for melee and projectile hits; the victim-side observation is the
//!   new publication surface the sleep transition reads).
//!
//! Timing and hunger gates consume one immutable `RuleTunables` snapshot.
//! Zero intervals normalize to one at this consumer boundary, matching the
//! source tuning invariant without changing the checked snapshot shape.
//! Jump, swim and sprint charges read the pre-step
//! motion snapshot the context takes at construction (held controls plus
//! pre-step ground, fluid and displacement — no physics re-derivation);
//! waking sleepers is consumed by the sleep node via the damage events below,
//! and this provider never writes sleep state. Legacy death keeps the position
//! and unverified bed; the source consumer owns spatial reset and next-tick
//! captured-scan advancement. The mining lane has no read port, so the
//! emitted pose carries idle mining for the serial reducer to merge.

use domain::{
    BlockPos, CombatHit, CombatTarget, Command, Dimension, Event, EventRecipient, FiniteVec3,
    MiningState, MiningStateParts, MotionState, MotionStateParts, PlayerControl, PlayerState,
    PlayerStateParts, SurvivalState, SurvivalStateParts,
};

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BowProgress,
    EatingProgress, PhaseReport, RuleCall, RuleEffect, RulePhase, RuleTunables, ServerError,
    SessionKey,
};
use crate::core::state::{ActionKind, AuthorityReadView, TickContext};

/// Authoritative health maximum (`core.MaxHealth`,
/// `packages/shared/core/health.go`).
const MAX_HEALTH: u8 = 20;
/// Authoritative hunger maximum (`core.MaxHunger`,
/// `packages/shared/core/hunger.go`).
const MAX_HUNGER: u8 = 20;
/// Authoritative oxygen maximum (`core.MaxOxygenTicks`,
/// `packages/shared/core/health.go`).
const MAX_OXYGEN: u16 = 300;
/// Fixed new/respawn saturation (`core.InitialSaturationMilli`,
/// `packages/shared/core/hunger.go`).
const INITIAL_SATURATION_MILLI: u16 = 5_000;
/// Peaceful post-heal saturation (`core.MaxHunger` times
/// `core.SaturationMilliPerPoint`).
const FULL_SATURATION_MILLI: u16 = 20_000;
/// One saturation point in milli units (`core.SaturationMilliPerPoint`).
const SATURATION_MILLI_PER_POINT: u16 = 1_000;
/// Exhaustion charged per healed health (`exhaustionRegenPerHealthMilli`).
const REGEN_EXHAUSTION_MILLI: u16 = 6_000;
/// Exhaustion charged per successful mining completion
/// (`exhaustionMiningMilli`).
const MINING_EXHAUSTION_MILLI: u16 = 5;
/// Exhaustion charged per successful till (`exhaustionTillMilli`).
const TILL_EXHAUSTION_MILLI: u16 = 5;
/// Exhaustion charged per successful melee hit (`exhaustionMeleeMilli`).
const MELEE_EXHAUSTION_MILLI: u16 = 100;
/// Exhaustion charged per real-ground jump (`exhaustionJumpMilli` in
/// `packages/server/sim/entity/hunger.go`).
const JUMP_EXHAUSTION_MILLI: u16 = 50;
/// Exhaustion charged per sprint tick at full acceleration
/// (`exhaustionSprintMilli`).
const SPRINT_EXHAUSTION_MILLI: u16 = 80;
/// Exhaustion per swum block (`exhaustionSwimMilliPerBlock`): the only float
/// in the hunger domain, confined to the displacement conversion below.
const SWIM_MILLI_PER_BLOCK: f64 = 10.0;
/// Hunger below which sprint never triggers, matching the reference behavior
/// (`advanceActivePlayers` in `packages/server/sim/entity/player.go`).
const SPRINT_HUNGER_GATE: u8 = 6;

/// Difficulty wire values (`core.Difficulty` in
/// `packages/shared/core/difficulty.go`): normal is the zero value, peaceful
/// skips starvation and lifts the regen gate, hard removes the one-health
/// floor.
const DIFFICULTY_NORMAL: u8 = 0;
const DIFFICULTY_PEACEFUL: u8 = 1;
const DIFFICULTY_HARD: u8 = 2;

/// Fluid range, zero collision (`WaterSourceID..=WaterLevel7ID`, `core.IsFluid`
/// in `packages/shared/core/fluid.go`).
const FLUID_FIRST: u16 = 27;
const FLUID_LAST: u16 = 34;
/// Player half width (`PlayerWidth / 2`, `packages/shared/physics/types.go`).
const HALF_WIDTH: f32 = 0.3;
/// Player height (`PlayerHeight`).
const PLAYER_HEIGHT: f32 = 1.8;

/// Pitch bound mirror of `validPlayerLook` in
/// `packages/server/sim/entity/placement.go`: `float32(math.Pi/2 - 0.01)`.
const MAX_PITCH: f32 = (std::f64::consts::PI / 2.0 - 0.01) as f32;

/// int32 span of the checked floor/ceil domain, mirroring the Go row
/// (`floored < -1<<31 || floored > 1<<31-1` in
/// `packages/shared/physics/collision.go`).
const COORD_MIN: f64 = i32::MIN as f64;
const COORD_MAX: f64 = i32::MAX as f64;

/// Difficulty the provider settles under, decoded from the staged snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Difficulty {
    Normal,
    Peaceful,
    Hard,
}

/// Mutable survival lanes one call settles: the wire scalars and the
/// reducer-owned transients. Narrowing the wide runtime lanes back to the
/// domain widths clamps rather than wraps, so a stale lane can never smuggle
/// an out-of-range scalar past the checked constructors below.
struct SurvivalWork {
    health: u8,
    hunger: u8,
    saturation_milli: u16,
    exhaustion_milli: u16,
    oxygen: u16,
    since_damage_ticks: u32,
    drown_ticks: u32,
    starvation_ticks: u32,
    eating: Option<EatingProgress>,
    bow: Option<BowProgress>,
}

/// Settles one per-actor survival call on exactly one of the three owned
/// phases.
///
/// Shape refusals (wrong phase, missing or non-player actor, any command or
/// internal payload, non-active lifecycle) return
/// [`ServerError::InvalidInput`] with nothing staged. A missing environment
/// snapshot or a non-finite peak is a reducer sequencing bug and returns
/// [`ServerError::Internal`], also with nothing staged. An active actor at
/// zero health settles death exactly once before any phase work, so damage
/// observed this tick is never settled twice.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerRegenStarvation
        | RulePhase::PlayerPrePhysicsOxygen
        | RulePhase::PlayerPostPhysics => {}
        _ => return Err(ServerError::InvalidInput { field: "phase" }),
    }
    if call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let actor = call
        .actor
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    let ActorKey::Player(session) = actor else {
        return Err(ServerError::InvalidInput { field: "actor" });
    };
    let record = {
        let view = ctx.read();
        let record = view
            .actor(actor)
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        if record.lifecycle != ActorLifecycle::Active {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        // Source deaths retain the borrowed pair until the sole late consumer runs.
        if record.survival.health() == 0 && ctx.source_player_death_deferred(session) {
            return Ok(PhaseReport {
                examined: 1,
                applied: 0,
                carried: 0,
                rejected: 0,
            });
        }
        record.clone()
    };
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "player survival snapshot",
        })?;
    let difficulty = match environment.difficulty {
        DIFFICULTY_NORMAL => Difficulty::Normal,
        DIFFICULTY_PEACEFUL => Difficulty::Peaceful,
        DIFFICULTY_HARD => Difficulty::Hard,
        _ => {
            return Err(ServerError::InvalidInput {
                field: "difficulty",
            });
        }
    };
    let runtime = merged_runtime(&ctx.read(), &record)?;
    // Legacy death settles before phase work and its lifecycle flip prevents
    // repetition. Actual source death waits for the serial late consumer.
    if record.survival.health() == 0 {
        return settle_death(ctx, &record, &runtime);
    }
    match call.phase {
        RulePhase::PlayerRegenStarvation => regen_starvation(
            ctx,
            session,
            &record,
            &runtime,
            difficulty,
            environment.tunables,
        ),
        RulePhase::PlayerPrePhysicsOxygen => {
            oxygen(ctx, session, &record, &runtime, environment.tunables)
        }
        RulePhase::PlayerPostPhysics => post_physics(
            ctx,
            session,
            &record,
            &runtime,
            environment.tunables.exhaustion_threshold_milli(),
        ),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

/// Runtime lanes with the staged record winning: on the first tick no runtime
/// exists yet, so the transients default from the actor itself instead of
/// refusing a normal sequencing.
pub(crate) fn merged_runtime(
    view: &AuthorityReadView<'_>,
    record: &ActorRecord,
) -> Result<ActorRuntime, ServerError> {
    if let Some(staged) = view.runtime(record.key) {
        return Ok(staged.clone());
    }
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    Ok(ActorRuntime {
        key: record.key,
        controls: None,
        has_view: false,
        reset: false,
        attack_cooldown: 0,
        hurt_cooldown: 0,
        burn_cooldown: 0,
        oxygen: record.survival.oxygen(),
        peak_y: record.motion.position().get()[1],
        exhaustion_milli: u32::from(save.exhaustion_milli),
        saturation_milli: u32::from(save.saturation_milli),
        since_damage_ticks: 0,
        drown_ticks: 0,
        starvation_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: bed_record(save),
            workbench: None,
        },
    })
}

/// Unverified bed record carried from the save body: the death settlement
/// keeps it without validating the bed, exactly like `beginReset` leaving the
/// respawn fields alone (`packages/server/sim/entity/player.go`).
/// Clamp-or-drop is explicit: a non-finite or out-of-int32 component drops the
/// record instead of saturating silently through a narrowing cast.
fn bed_record(save: &storage::PlayerSave) -> Option<(Dimension, BlockPos)> {
    if !save.respawn_present {
        return None;
    }
    let dimension = Dimension::new(u8::try_from(save.respawn_dimension).ok()?).ok()?;
    let [x, y, z] = save.respawn_position;
    Some((
        dimension,
        BlockPos::new(clamp_block(x)?, clamp_block(y)?, clamp_block(z)?),
    ))
}

/// Explicit block-coordinate clamp-or-drop: the floor must be finite and inside
/// the int32 span before narrowing, so the cast below is exact and never a
/// silent saturation.
fn clamp_block(value: f32) -> Option<i32> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(COORD_MIN..=COORD_MAX).contains(&floored) {
        return None;
    }
    Some(floored as i32)
}

/// Loads the mutable lanes from the staged wire record and the runtime lanes.
/// The runtime owns the transients; the wire record owns health and hunger.
fn load_work(record: &ActorRecord, runtime: &ActorRuntime) -> SurvivalWork {
    SurvivalWork {
        health: record.survival.health(),
        hunger: record.survival.hunger(),
        saturation_milli: runtime.saturation_milli.min(u32::from(u16::MAX)) as u16,
        exhaustion_milli: runtime.exhaustion_milli.min(u32::from(u16::MAX)) as u16,
        oxygen: runtime.oxygen,
        since_damage_ticks: runtime.since_damage_ticks,
        drown_ticks: runtime.drown_ticks,
        starvation_ticks: runtime.starvation_ticks,
        eating: runtime.eating,
        bow: runtime.bow,
    }
}

mod damage;
use self::damage::{apply_damage, emit_damage, settle_exhaustion, take_own_charges, write_back};
pub(crate) use self::damage::{charge_milli, exhausted_state};
mod deaths;
use self::deaths::{oxygen, regen_starvation, settle_death};
mod post_physics;
use self::post_physics::{checked_floor, held_control, is_fluid_at, post_physics};
