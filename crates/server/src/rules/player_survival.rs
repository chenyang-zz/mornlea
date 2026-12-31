use domain::survival::{
    INITIAL_SATURATION, MAX_AIR_SUPPLY, MAX_HEALTH, MAX_HUNGER, advance_fall_distance,
    health_to_wire,
};
use domain::{
    BlockPos, CombatHit, CombatTarget, Command, Dimension, Event, EventRecipient, FiniteVec3,
    MiningState, MotionState, MotionStateParts, PlayerControl, PlayerState, PlayerStateParts,
    SurvivalState, SurvivalStateParts,
};

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BowProgress,
    EatingProgress, EnvironmentState, PhaseReport, RuleCall, RuleEffect, RulePhase, RuleTunables,
    ServerError, SessionKey,
};
use crate::core::state::{ActionKind, AuthorityReadView, TickContext};

const MAX_PITCH: f32 = (std::f64::consts::PI / 2.0 - 0.01) as f32;
const COORD_MIN: f64 = i32::MIN as f64;
const COORD_MAX: f64 = i32::MAX as f64;

struct SurvivalWork {
    health: f32,
    food: FoodData,
    air_supply: i16,
    hurt_cooldown: u32,
    last_hurt: f32,
    peaceful_tick: u8,
    freeze_ticks: u16,
    eating: Option<EatingProgress>,
    bow: Option<BowProgress>,
}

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
    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).ok_or(ServerError::InvalidInput {
            field: "difficulty",
        })?;
    let runtime = merged_runtime(&ctx.read(), &record)?;
    if record.survival.health() == 0 {
        return settle_death(ctx, &record, &runtime);
    }
    match call.phase {
        RulePhase::PlayerRegenStarvation => {
            regen_starvation(ctx, session, &record, &runtime, &environment, difficulty)
        }
        RulePhase::PlayerPrePhysicsOxygen => {
            oxygen(ctx, session, &record, &runtime, environment.tunables)
        }
        RulePhase::PlayerPostPhysics => post_physics(
            ctx,
            session,
            &record,
            &runtime,
            environment.tunables.eye_height(),
        ),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

pub(crate) fn merged_runtime(
    view: &AuthorityReadView<'_>,
    record: &ActorRecord,
) -> Result<ActorRuntime, ServerError> {
    if let Some(staged) = view.runtime(record.key) {
        return Ok(staged.clone());
    }
    initial_runtime(record)
}

pub(crate) fn initial_runtime(record: &ActorRecord) -> Result<ActorRuntime, ServerError> {
    let ActorBody::Player(save) = &record.body else {
        return Err(ServerError::Internal {
            invariant: "player survival body",
        });
    };
    Ok(ActorRuntime {
        key: record.key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: i16::try_from(record.survival.oxygen()).unwrap_or(MAX_AIR_SUPPLY),
        fall_distance: 0.0,
        exhaustion: save.exhaustion,
        saturation: save.saturation,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Player {
            respawn: bed_record(save),
            workbench: None,
        },
    })
}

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

fn clamp_block(value: f32) -> Option<i32> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(COORD_MIN..=COORD_MAX).contains(&floored) {
        return None;
    }
    Some(floored as i32)
}

fn load_work(record: &ActorRecord, runtime: &ActorRuntime) -> SurvivalWork {
    let health = match &record.body {
        ActorBody::Player(save) => {
            domain::survival::resolve_health(save.health, record.survival.health())
        }
        _ => f32::from(record.survival.health()),
    };
    SurvivalWork {
        health,
        food: FoodData {
            food: record.survival.hunger(),
            saturation: runtime.saturation,
            exhaustion: runtime.exhaustion,
            timer: runtime.food_timer,
        },
        air_supply: runtime.air_supply,
        hurt_cooldown: runtime.hurt_cooldown,
        last_hurt: runtime.combat.last_hurt,
        peaceful_tick: runtime.peaceful_tick,
        freeze_ticks: runtime.freeze_ticks,
        eating: runtime.eating,
        bow: runtime.bow,
    }
}

mod policy;
pub use self::policy::{
    AIR_REFILL_PER_TICK, ConsumeOutcome, ConsumeSpec, DROWN_AIR_THRESHOLD, DROWN_DAMAGE,
    EXHAUSTION_THRESHOLD, FoodData, FoodProperties, FoodStepOutcome, JUMP_EXHAUSTION,
    MELEE_EXHAUSTION, MINING_EXHAUSTION, MovementExhaustionInput, SAFE_FALL_DISTANCE,
    SPRINT_JUMP_EXHAUSTION, SurvivalDifficulty, TILL_EXHAUSTION, calculate_fall_damage,
    consume_spec, food_properties, movement_exhaustion, step_air_supply,
};
mod damage;
pub(crate) use self::damage::charge_amount;
use self::damage::{apply_damage, emit_damage, take_own_charges, write_back};
mod deaths;
use self::deaths::{oxygen, regen_starvation, settle_death};
mod post_physics;
use self::post_physics::{held_control, post_physics};
mod temperature;
pub use self::temperature::{
    ARMOR_INSULATION_PER_PIECE_C, FIRE_HEAT_BONUS_C, FREEZE_DAMAGE, FURNACE_HEAT_BONUS_C,
    HEAT_SOURCE_MAX_DY, HEAT_SOURCE_MIN_DY, HEAT_SOURCE_RADIUS, LAVA_HEAT_BONUS_C,
    LIGHT_BLOCK_HEAT_BONUS_C, THAW_TICKS_PER_TICK, TORCH_HEAT_BONUS_C, block_heat_bonus_c,
    effective_temperature_c, intact_armor_pieces, nearby_heat_bonus_c, step_freeze_ticks,
};
