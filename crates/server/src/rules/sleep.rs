use domain::blocks::AIR;
use domain::{BedRuleTest, BlockPos, Dimension, WorldState, WorldStateParts};

use crate::core::contracts::{
    ActorAux, ActorKey, ActorLifecycle, AuthorityInteraction, BlockObservation, BlockWrite,
    InteractionKind, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError, SessionKey,
    SleepState, SystemRule,
};
use crate::core::interaction::{cast_target_ray, look_direction};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::environment::{
    day_arc_ticks, effective_day_phase_at, season_at, season_progress_at, year_phase_at,
};

const DAY_LENGTH_TICKS: u32 = 24_000;
const HALF_DAY_TICKS: u32 = DAY_LENGTH_TICKS / 2;
const DISPLAY_NIGHT_BEGIN: u16 = 13_000;
const DISPLAY_NIGHT_END: u16 = 23_000;
const MORNING_PHASE: u16 = 0;

/// One settled batch's outcome: the phase report, the record the reducer
/// carries into the next tick, and the sessions still asleep after wake
/// processing.
pub struct SettledSleep {
    pub report: PhaseReport,
    pub record: SleepState,
    pub sleeping: Vec<SessionKey>,
}

/// Player-facing reason a bed interaction could not enter sleep.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SleepRefusal {
    Daytime,
    Sneaking,
    Occupied,
    TooFar,
    UnsafeDimension,
}

impl SleepRefusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Daytime => "You may only sleep at night.",
            Self::Sneaking => "You cannot sleep while sneaking.",
            Self::Occupied => "This bed is occupied.",
            Self::TooFar => "Bed is too far away.",
            Self::UnsafeDimension => "You cannot sleep in this dimension.",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SleepEnterOutcome {
    Settled(PhaseReport, SleepState),
    Exploded(PhaseReport, Vec<SessionKey>),
    Refused(SleepRefusal),
}

pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::SleepSettlement
        || call.actor.is_some()
        || call.command.is_some()
        || call
            .internal
            .is_some_and(|interaction| interaction.kind != InteractionKind::Bed)
    {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

/// Settles one authority bed interaction and records the bed foot cell as the
/// session's respawn anchor when night and non-sneaking checks pass.
pub fn enter(
    ctx: &mut TickContext<'_>,
    record: &SleepState,
    interaction: &AuthorityInteraction,
) -> Result<(PhaseReport, SleepState), ServerError> {
    match enter_classified(ctx, record, interaction)? {
        SleepEnterOutcome::Settled(report, updated) => Ok((report, updated)),
        SleepEnterOutcome::Exploded(report, _) => Ok((report, record.clone())),
        SleepEnterOutcome::Refused(_) => Err(ServerError::InvalidInput { field: "sleep" }),
    }
}

/// Settles one authority bed interaction and classifies player-facing refusals
/// separately from internal or malformed-input errors.
pub fn enter_classified(
    ctx: &mut TickContext<'_>,
    record: &SleepState,
    interaction: &AuthorityInteraction,
) -> Result<SleepEnterOutcome, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "sleep" };
    let actor = ActorKey::Player(interaction.session);
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "sleep settlement snapshot",
        })?;
    let view_record = ctx
        .read()
        .actor(actor)
        .cloned()
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    if view_record.lifecycle != ActorLifecycle::Active {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    let dimension = view_record.dimension;
    let position = view_record.motion.position().get();
    let eye = [
        position[0],
        position[1] + environment.tunables.eye_height(),
        position[2],
    ];
    let direction = look_direction(interaction.look.yaw(), interaction.look.pitch());
    let Some(hit) = cast_ray(
        &ctx.read(),
        dimension,
        eye,
        direction,
        environment.tunables.interaction_reach(),
    )?
    else {
        return Ok(SleepEnterOutcome::Refused(SleepRefusal::TooFar));
    };
    if !is_bed(hit.block) {
        return Ok(SleepEnterOutcome::Settled(
            PhaseReport {
                examined: 1,
                applied: 0,
                carried: 0,
                rejected: 0,
            },
            record.clone(),
        ));
    }
    if ctx
        .read()
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking)
    {
        return Ok(SleepEnterOutcome::Refused(SleepRefusal::Sneaking));
    }
    let bed_rule = dimension.facts().bed_rule();
    if bed_rule.destroy_on_use() {
        let Some((foot, head)) = bed_half_positions(hit.pos, hit.block) else {
            return Err(REFUSAL);
        };
        let mut writes = Vec::with_capacity(2);
        if let Some(head_obs) = ctx.read().observation(dimension, head)
            && is_bed(head_obs.block)
        {
            writes.push(BlockWrite::try_new(head_obs, AIR).map_err(|_| REFUSAL)?);
        }
        if foot != head
            && let Some(foot_obs) = ctx.read().observation(dimension, foot)
            && is_bed(foot_obs.block)
        {
            writes.push(BlockWrite::try_new(foot_obs, AIR).map_err(|_| REFUSAL)?);
        }
        if !writes.is_empty() {
            ctx.transaction()
                .try_system(SystemRule::Explosion, writes)
                .map_err(|_| REFUSAL)?;
        }
        let outcome = crate::rules::explosions::explode(
            ctx,
            crate::rules::explosions::ExplosionSpec {
                dimension,
                center: [
                    f64::from(head.x()) + 0.5,
                    f64::from(head.y()) + 0.5,
                    f64::from(head.z()) + 0.5,
                ],
                radius: 5.0,
                interaction: world::BlockInteraction::DestroyWithDecay,
                fire: true,
                source: crate::rules::explosions::ExplosionSource::Bed,
            },
        )?;
        return Ok(SleepEnterOutcome::Exploded(
            PhaseReport {
                examined: 1,
                applied: 1,
                carried: 0,
                rejected: 0,
            },
            outcome.damaged_players,
        ));
    }
    let dark_outside = is_display_night_phase(effective_day_phase_at(
        environment.world_time,
        environment.day_phase_offset,
        environment.season_offset,
    ));
    if !bed_rule.can_sleep().allows(dark_outside) {
        let refusal = if bed_rule.can_sleep() == BedRuleTest::Never {
            SleepRefusal::UnsafeDimension
        } else {
            SleepRefusal::Daytime
        };
        return Ok(SleepEnterOutcome::Refused(refusal));
    }
    let Some((foot, _head)) = bed_half_positions(hit.pos, hit.block) else {
        return Err(REFUSAL);
    };
    if is_bed_occupied_by_other(ctx, record, interaction.session, dimension, foot) {
        return Ok(SleepEnterOutcome::Refused(SleepRefusal::Occupied));
    }
    let respawn_runtime = if bed_rule.can_set_spawn().allows(dark_outside) {
        let mut runtime = crate::rules::player_survival::merged_runtime(&ctx.read(), &view_record)?;
        let bench = match runtime.aux {
            ActorAux::Player { workbench, .. } => workbench,
            _ => None,
        };
        runtime.aux = ActorAux::Player {
            respawn: Some((dimension, foot)),
            workbench: bench,
        };
        Some(runtime)
    } else {
        None
    };
    let mut beds = record.beds.clone();
    match beds
        .iter()
        .position(|(listed, _, _)| *listed == interaction.session)
    {
        Some(index) => beds[index] = (interaction.session, dimension, foot),
        None => beds.push((interaction.session, dimension, foot)),
    }
    let updated = SleepState::try_new(beds, record.day_phase_offset, record.pending_offset)
        .map_err(|_| REFUSAL)?;
    if let Some(runtime) = respawn_runtime {
        ctx.stage(RuleEffect::Runtime(runtime))
            .map_err(|_| ServerError::Internal {
                invariant: "sleep respawn staging",
            })?;
    }
    Ok(SleepEnterOutcome::Settled(
        PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        },
        updated,
    ))
}

/// Wakes moving or damaged sleepers and advances the display day offset to
/// morning when every active player is asleep.
pub fn settle(
    ctx: &mut TickContext<'_>,
    record: &SleepState,
    sleeping: &[SessionKey],
    active: &[SessionKey],
    damaged: &[SessionKey],
) -> Result<SettledSleep, ServerError> {
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "sleep settlement snapshot",
        })?;
    let mut remaining = Vec::with_capacity(sleeping.len());
    for session in sleeping {
        let actor = ActorKey::Player(*session);
        let moves = ctx
            .read()
            .runtime(actor)
            .and_then(|runtime| runtime.controls)
            .is_some_and(|control| {
                let movement = control.movement();
                movement.move_x != 0 || movement.move_z != 0 || movement.jump
            });
        if moves || damaged.contains(session) {
            continue;
        }
        remaining.push(*session);
    }
    let all_asleep = !active.is_empty() && active.iter().all(|session| remaining.contains(session));
    let report = PhaseReport {
        examined: sleeping.len() + active.len(),
        applied: usize::from(all_asleep),
        carried: 0,
        rejected: 0,
    };
    if !all_asleep {
        return Ok(SettledSleep {
            report,
            record: record.clone(),
            sleeping: remaining,
        });
    }
    let completed = environment.world_time.saturating_add(1);
    let day_arc = day_arc_ticks(year_phase_at(completed, environment.season_offset));
    let offset = effective_morning_offset(completed, day_arc, MORNING_PHASE);
    let updated = SleepState::try_new(
        record.beds.clone(),
        u64::from(offset),
        Some(u64::from(offset)),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "sleep record staging",
    })?;
    let temperature = ctx
        .read()
        .world()
        .map(|world| world.temperature())
        .unwrap_or(0);
    let published = WorldState::try_new(WorldStateParts {
        day_phase_offset: offset,
        world_time_ticks: environment.world_time,
        weather: environment.weather,
        season: season_at(environment.world_time, environment.season_offset),
        season_progress: season_progress_at(environment.world_time, environment.season_offset),
        temperature,
    })
    .map_err(|_| ServerError::InvalidInput {
        field: "day_phase_offset",
    })?;
    ctx.stage(RuleEffect::Sleep(updated.clone()))
        .map_err(|_| ServerError::Internal {
            invariant: "sleep record staging",
        })?;
    ctx.stage(RuleEffect::World(published))
        .map_err(|_| ServerError::Internal {
            invariant: "sleep publication staging",
        })?;
    Ok(SettledSleep {
        report,
        record: updated,
        sleeping: Vec::new(),
    })
}

fn is_display_night_phase(phase: u16) -> bool {
    (DISPLAY_NIGHT_BEGIN..=DISPLAY_NIGHT_END).contains(&phase)
}

fn effective_morning_offset(world_time: u64, day_arc: u16, morning_phase: u16) -> u16 {
    let arc_valid = day_arc != 0 && day_arc <= DAY_LENGTH_TICKS as u16 && day_arc.is_multiple_of(2);
    if !arc_valid || u32::from(morning_phase) >= DAY_LENGTH_TICKS {
        return 0;
    }
    let arc = u32::from(day_arc);
    let target = u32::from(morning_phase);
    let mut linear = if target < HALF_DAY_TICKS {
        (target * arc).div_ceil(HALF_DAY_TICKS)
    } else {
        let night = DAY_LENGTH_TICKS - arc;
        arc + ((target - HALF_DAY_TICKS) * night).div_ceil(HALF_DAY_TICKS)
    };
    if linear >= DAY_LENGTH_TICKS {
        linear = DAY_LENGTH_TICKS - 1;
    }
    ((linear + DAY_LENGTH_TICKS - (world_time % u64::from(DAY_LENGTH_TICKS)) as u32)
        % DAY_LENGTH_TICKS) as u16
}

mod beds;
pub(crate) use self::beds::{bed_dir, bed_head_neighbor, is_bed_foot};
use self::beds::{bed_half_positions, cast_ray, is_bed, is_bed_occupied_by_other};
