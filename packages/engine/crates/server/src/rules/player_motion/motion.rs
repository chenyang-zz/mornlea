use super::*;

pub(super) fn run_motion(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let actor = call
        .actor
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    let ActorKey::Player(session) = actor else {
        return Err(ServerError::InvalidInput { field: "actor" });
    };
    let latest_input = ctx.latest_deferred(RulePhase::PlayerMotion, session);
    let owns_prefix = ctx.owns_command_prefix();
    let (
        dimension,
        position,
        velocity,
        on_ground,
        record_look,
        hunger,
        held,
        is_reset,
        locomotion,
        fall_distance,
        eating_or_bow,
        tunables,
    ) = {
        let view = ctx.read();
        let tunables = view
            .environment()
            .ok_or(ServerError::Internal {
                invariant: "player motion snapshot",
            })?
            .tunables;
        let record = view
            .actor(actor)
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        if record.lifecycle != ActorLifecycle::Active {
            return Err(ServerError::InvalidInput { field: "actor" });
        }
        let runtime = view.runtime(actor);
        let staged_controls = runtime.and_then(|r| r.controls);
        let held = match latest_input {
            Some(envelope) => match envelope.command() {
                Command::PlayerInput(control) if valid_control(control) => {
                    if owns_prefix {
                        staged_controls
                    } else {
                        Some(control)
                    }
                }
                _ => None,
            },
            None => staged_controls,
        };
        let pos = record.motion.position().get();
        let (is_reset, locomotion, fall_distance, eating_or_bow) = match runtime {
            Some(r) => (
                r.reset,
                r.locomotion,
                r.fall_distance,
                r.eating.is_some() || r.bow.is_some(),
            ),
            None => (false, domain::LocomotionState::default(), 0.0, false),
        };
        (
            record.dimension,
            pos,
            record.motion.velocity().get(),
            record.motion.on_ground(),
            record.look,
            record.survival.hunger(),
            held,
            is_reset,
            locomotion,
            fall_distance,
            eating_or_bow,
            tunables,
        )
    };
    if !position
        .iter()
        .chain(&velocity)
        .all(|component| component.is_finite())
    {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    if is_reset {
        ctx.update_player_runtime_in_place(
            session,
            |runtime| {
                runtime.controls = held;
            },
            initial_runtime,
        )?;
        return Ok(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        });
    }
    let (yaw, pitch, move_x, move_z, jump, sprint_key, sneak_key, eating_flag) = match held {
        Some(control) => {
            let movement = control.movement();
            let actions = control.actions();
            let (yaw, pitch) = if owns_prefix {
                (record_look.yaw(), record_look.pitch())
            } else {
                (normalize_yaw(control.look().yaw()), control.look().pitch())
            };
            (
                yaw,
                pitch,
                movement.move_x,
                movement.move_z,
                movement.jump,
                actions.sprinting,
                actions.sneaking,
                actions.eating,
            )
        }
        None => (
            record_look.yaw(),
            record_look.pitch(),
            0,
            0,
            false,
            false,
            false,
            false,
        ),
    };
    let tuning: PhysicsTuning = tunables.physics();
    let fall_distance = if on_ground {
        0.0
    } else {
        fall_distance.max(0.0)
    };
    let input = PlayerMoveInput {
        state: PhysicsState {
            position,
            velocity,
            on_ground,
        },
        locomotion: locomotion_to_engine(locomotion),
        move_x,
        move_z,
        jump,
        sprint_key,
        sneak_key,
        slow_item: eating_or_bow || eating_flag,
        yaw,
        pitch,
        hunger,
        standing_eye_height: tunables.eye_height(),
        fall_distance,
        tuning,
    };
    let stepped = {
        let view = ctx.read();
        step_player(&view, dimension, input)?
    };
    let motion = MotionState::new(MotionStateParts {
        position: domain::FiniteVec3::try_new(stepped.state.position).map_err(|_| {
            ServerError::Internal {
                invariant: "player motion step",
            }
        })?,
        velocity: domain::FiniteVec3::try_new(stepped.state.velocity).map_err(|_| {
            ServerError::Internal {
                invariant: "player motion step",
            }
        })?,
        on_ground: stepped.state.on_ground,
    });
    let next_look = LookAngles::try_new(yaw, pitch).map_err(|_| ServerError::Internal {
        invariant: "player motion step",
    })?;
    let next_locomotion = locomotion_from_engine(stepped.locomotion);
    let look_update = (next_look.yaw().to_bits() != record_look.yaw().to_bits()
        || next_look.pitch().to_bits() != record_look.pitch().to_bits())
    .then_some(next_look);
    ctx.update_player_motion_and_runtime(
        session,
        motion,
        look_update,
        |runtime| {
            runtime.controls = held;
            runtime.locomotion = next_locomotion;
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

pub(super) fn valid_control(control: PlayerControl) -> bool {
    let movement = control.movement();
    (-1..=1).contains(&movement.move_x)
        && (-1..=1).contains(&movement.move_z)
        && control.look().yaw().is_finite()
        && control.look().pitch().is_finite()
        && control.look().pitch() >= -MAX_PITCH
        && control.look().pitch() <= MAX_PITCH
}

/// Yaw normalization mirror (`normalizeYaw` in
/// `packages/server/sim/entity/placement.go`): float64 remainder, then into
/// [-pi, pi).
pub(super) fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
