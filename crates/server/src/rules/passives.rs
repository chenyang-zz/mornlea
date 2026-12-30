use domain::items::{ITEM_FEATHER, ITEM_LEATHER, ITEM_RAW_BEEF};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    SurvivalState, SurvivalStateParts,
};
use engine::native::contracts::physics::{MobMoveInput, PhysicsState};
use storage::{ItemStack, PassiveMob};
use world::block_support::{SupportFace, SupportType, is_face_sturdy};
use world::mob_rules::{
    is_animal_spawn_surface, is_bright_for_animal, is_valid_mob_spawn_clearance,
};
use world::{is_empty_collision_block, is_water};

use crate::core::actor_motion::{checked_floor, step_mob, submersion_state};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey, DropBatch,
    DropSource, EnvironmentState, PassiveAux, PhaseReport, RuleCall, RuleEffect, RulePhase,
    ServerError, SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::mobs::light::{local_block_light, local_sky_light};
use crate::rules::mobs::loot::{death_block, death_origin, ring_order_key};
use crate::rules::mobs::{
    MobProfile, PassiveKind, distance_sq_3d, horizontal_distance_sq, normalize_yaw, roll_f32,
    spawn_category_cap, splitmix64,
};

const MAX_PASSIVES: usize = 32;
const CREATURE_CATEGORY_LIMIT: usize = 10;
const CREATURE_SPAWN_INTERVAL: u64 = 400;
const SPAWN_REHASH_BUDGET: u64 = 64;
const WORLD_MIN_Y: i32 = domain::MIN_Y;
const WORLD_MAX_Y: i32 = domain::MAX_Y;

/// Settles one [`RulePhase::PassiveStepDeaths`] batch without the retained Snow book.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    run_with_snow(ctx, None, call)
}

pub(crate) fn run_with_snow(
    ctx: &mut TickContext<'_>,
    mut snow: Option<&mut PassiveSnowBook>,
    call: RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::PassiveStepDeaths
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "passive lifecycle snapshot",
        })?;
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    let mut keys = resident_keys(ctx);
    let players = collect_passive_players(&ctx.read());
    admit_residents(ctx, &keys, &mut report, snow.as_deref_mut())?;
    advance_spawn(
        ctx,
        &environment,
        &players,
        &mut keys,
        &mut report,
        snow.as_deref_mut(),
    )?;
    if let Some(book) = snow.as_deref_mut() {
        register_snow_residents(ctx, book, &keys)?;
    }
    for &key in &keys {
        advance_movement(
            ctx,
            key,
            &environment,
            &players,
            &mut report,
            snow.as_deref_mut(),
        )?;
        report.examined += 1;
    }
    settle_deaths(ctx, &keys, &environment, &mut report, snow)?;
    Ok(report)
}

pub(crate) fn settle_deaths_only(
    ctx: &mut TickContext<'_>,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<PhaseReport, ServerError> {
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "passive lifecycle snapshot",
        })?;
    let keys = resident_keys(ctx);
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    settle_deaths(ctx, &keys, &environment, &mut report, snow)?;
    Ok(report)
}

fn block_pos_of(position: [f32; 3]) -> Result<BlockPos, ServerError> {
    Ok(BlockPos::new(
        checked_floor(position[0])?,
        checked_floor(position[1])?,
        checked_floor(position[2])?,
    ))
}

mod snow;
pub(crate) use self::snow::{PassiveSnowBook, settle_snow};
use self::snow::{capture_passive_snow, register_snow_residents};
mod spawning;
use self::spawning::{admit_residents, advance_spawn, resident_keys};
mod movement;
use self::movement::{PassivePlayerFact, Pose, advance_movement, collect_passive_players};
mod deaths;
use self::deaths::{
    settle_deaths, stage_dead, stage_newborn_runtime, stage_passive, stage_runtime,
};
