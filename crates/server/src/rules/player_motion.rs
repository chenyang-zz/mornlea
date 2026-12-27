//! Player motion authority: validated intake, kernel advance, held staging.

use domain::{
    Command, CommandEnvelope, LookAngles, MotionState, MotionStateParts, PlayerControl,
    PlayerControlParts, RejectReason,
};
use engine::native::contracts::physics::{PhysicsState, PhysicsTuning, PlayerMoveInput};

use crate::core::actor_motion::{locomotion_from_engine, locomotion_to_engine, step_player};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::state::TickContext;
use crate::rules::player_survival::{initial_runtime, merged_runtime};

const MAX_PITCH: f32 = (std::f64::consts::PI / 2.0 - 0.01) as f32;

/// Settles one `PlayerInput` envelope or advances one active player, exactly
/// one of which the call shape names.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => run_intake(ctx, &call),
        RulePhase::PlayerMotion => run_motion(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

pub(crate) fn admit_input(ctx: &mut TickContext<'_>, envelope: &CommandEnvelope) -> CommandResult {
    if !matches!(envelope.command(), Command::PlayerInput(_)) {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "input admission session",
    })?;
    if !ctx
        .read()
        .actor(ActorKey::Player(session))
        .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    let call = RuleCall {
        phase: RulePhase::PlayerCommand,
        actor: None,
        command: Some(envelope),
        internal: None,
    };
    match run_intake(ctx, &call) {
        Ok(report) => Ok(CommandDisposition::Settled(report)),
        Err(ServerError::InvalidInput { field: "control" }) => {
            Ok(CommandDisposition::Refused(RejectReason::InvalidInput))
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn admit_placement_look(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let Command::PlaceBlock(intent) = envelope.command() else {
        return Ok(CommandDisposition::Unowned);
    };
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "placement admission session",
    })?;
    let actor = ActorKey::Player(session);
    if !ctx
        .read()
        .actor(actor)
        .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    let look = intent.look();
    if !(-MAX_PITCH..=MAX_PITCH).contains(&look.pitch()) {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    let normalized =
        LookAngles::try_new(normalize_yaw(look.yaw()), look.pitch()).map_err(|_| {
            ServerError::Internal {
                invariant: "placement admission look",
            }
        })?;
    ctx.defer(*envelope, RulePhase::Interaction)?;
    ctx.update_player_look_and_runtime(
        session,
        normalized,
        |runtime| {
            runtime.controls = runtime.controls.map(|control| {
                PlayerControl::new(PlayerControlParts {
                    movement: control.movement(),
                    look: normalized,
                    actions: control.actions(),
                })
            });
        },
        initial_runtime,
    )?;
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }))
}

fn run_intake(ctx: &mut TickContext<'_>, call: &RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    let control = match envelope.command() {
        Command::PlayerInput(control) => control,
        _ => return Err(ServerError::InvalidInput { field: "command" }),
    };
    let session = SessionKey::from_raw(envelope.session())
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    let actor = ActorKey::Player(session);
    if !ctx
        .read()
        .actor(actor)
        .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
    {
        return Err(ServerError::InvalidInput { field: "session" });
    }
    if let Some(latest) = ctx.latest_deferred(RulePhase::PlayerMotion, session)
        && latest.sequence() >= envelope.sequence()
    {
        return Ok(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1,
        });
    }
    ctx.defer(*envelope, RulePhase::PlayerMotion)?;
    if !valid_control(control) {
        let record = ctx
            .read()
            .actor(actor)
            .cloned()
            .ok_or(ServerError::InvalidInput { field: "session" })?;
        let mut runtime = merged_runtime(&ctx.read(), &record)?;
        runtime.controls = None;
        runtime.eating = None;
        runtime.bow = None;
        ctx.stage(RuleEffect::Compound(vec![
            RuleEffect::Runtime(runtime),
            RuleEffect::Mining {
                actor,
                progress: None,
            },
        ]))
        .map_err(|_| ServerError::Internal {
            invariant: "player intake staging",
        })?;
        return Err(ServerError::InvalidInput { field: "control" });
    }
    let normalized =
        LookAngles::try_new(normalize_yaw(control.look().yaw()), control.look().pitch()).map_err(
            |_| ServerError::Internal {
                invariant: "player intake look",
            },
        )?;
    ctx.update_player_look_and_runtime(
        session,
        normalized,
        |runtime| {
            runtime.controls = Some(control);
        },
        initial_runtime,
    )?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

mod motion;
use self::motion::{normalize_yaw, run_motion, valid_control};
