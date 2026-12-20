use super::*;

/// One advance: step the latest held control through the F1 kernels and stage
/// the result, mirroring the player leg of the Go movement advance
/// (`packages/server/sim/entity/player.go`) minus the survival-adjacent
/// settlement the module docs assign to later nodes.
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
    // The tick-start snapshot names every tunable this step consumes; a
    // missing environment is a reducer sequencing bug, refused before any
    // staging so a failed advance leaves staged state untouched.
    let tunables = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "player motion snapshot",
        })?
        .tunables;
    let record = ctx
        .read()
        .actor(actor)
        .cloned()
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    if record.lifecycle != ActorLifecycle::Active {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    let dimension = record.dimension;
    let position = record.motion.position().get();
    let velocity = record.motion.velocity().get();
    let on_ground = record.motion.on_ground();
    // Explicit pose rule mirror (`ValidState` in
    // `packages/shared/physics/types.go`): a non-finite position or velocity
    // refuses as invalid input with nothing staged. The domain rotation and
    // vector gates (`LookAngles`, `FiniteVec3`) already enforce finiteness at
    // construction and stay as defense-in-depth; this gate keeps a future
    // relaxation from reaching the kernel path, where it would surface as
    // Internal instead of the provider-level refusal the hash rule requires.
    if !position
        .iter()
        .chain(&velocity)
        .all(|component| component.is_finite())
    {
        return Err(ServerError::InvalidInput { field: "actor" });
    }

    let mut runtime = merged_runtime(&ctx.read(), &record)?;
    // Only a new envelope changes held intent: absence retains it, while an
    // invalid latest explicitly clears it (`ApplyPlayerCommands` in tick.go).
    let held = match latest_deferred(ctx, session) {
        Some(envelope) => match envelope.command() {
            Command::PlayerInput(control) if valid_control(control) => {
                // The real prefix already staged its canonical controls, including
                // a later placement look. Raw direct-defer callers supply the basis.
                if ctx.owns_command_prefix() {
                    runtime.controls
                } else {
                    Some(control)
                }
            }
            _ => None,
        },
        None => runtime.controls,
    };
    if runtime.reset {
        // Reset actors still accept raw controls, but their pose and look must
        // not enter geometry or integration until the reset tick ends.
        runtime.controls = held;
        ctx.stage(RuleEffect::Runtime(runtime))
            .map_err(|_| ServerError::Internal {
                invariant: "player motion staging",
            })?;
        return Ok(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        });
    }
    let (yaw, pitch, move_x, move_z, jump, sprinting, sneaking) = match held {
        Some(control) => {
            let movement = control.movement();
            let actions = control.actions();
            // Real admission already normalized actor look. Normalizing its f32
            // boundary again can flip the sign near pi; raw fixtures normalize once.
            let (yaw, pitch) = if ctx.owns_command_prefix() {
                (record.look.yaw(), record.look.pitch())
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
            )
        }
        None => (
            record.look.yaw(),
            record.look.pitch(),
            0,
            0,
            false,
            false,
            false,
        ),
    };

    // Source gates change the local physics input, never the held record: a
    // packet-free tick can resume sprint after hunger recovers.
    let sprinting = sprinting && record.survival.hunger() >= 6 && !sneaking;
    let tuning: PhysicsTuning = tunables.physics();
    let view = ctx.read();
    let (body_in_fluid, _) = submersion_flags(&view, dimension, position, tunables.eye_height())?;
    let mut step = PhysicsControls {
        move_x,
        move_z,
        jump,
        sprinting,
        sneaking,
        yaw_sin: f64::from(yaw).sin() as f32,
        yaw_cos: f64::from(yaw).cos() as f32,
        body_in_fluid,
    };
    if on_ground
        && !body_in_fluid
        && step.sneaking
        && !step.jump
        && (step.move_x != 0 || step.move_z != 0)
        && !sneak_edge_holds(&view, dimension, position, step)?
    {
        // Only intent is clamped; the native step still settles external
        // velocity and retains the raw held input for the next tick.
        step.move_x = 0;
        step.move_z = 0;
    }
    let stepped = Body::Player.advance(
        &view,
        dimension,
        PhysicsState {
            position,
            velocity,
            on_ground,
        },
        step,
        tuning,
    )?;

    let motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new(stepped.state.position).map_err(|_| {
            ServerError::Internal {
                invariant: "player motion step",
            }
        })?,
        velocity: FiniteVec3::try_new(stepped.state.velocity).map_err(|_| {
            ServerError::Internal {
                invariant: "player motion step",
            }
        })?,
        on_ground: stepped.state.on_ground,
    });
    let look = LookAngles::try_new(yaw, pitch).map_err(|_| ServerError::Internal {
        invariant: "player motion step",
    })?;
    let advanced = ActorRecord::try_new(
        actor,
        record.lifecycle,
        dimension,
        motion,
        look,
        record.survival,
        record.body,
    )
    .map_err(|_| ServerError::Internal {
        invariant: "player motion staging",
    })?;
    ctx.stage(RuleEffect::Actor(advanced))
        .map_err(|_| ServerError::Internal {
            invariant: "player motion staging",
        })?;
    // Movement owns only controls; whole-record replacement must preserve
    // every sibling provider's lanes, including actions staged earlier.
    runtime.controls = held;
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "player motion staging",
        })?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Latest deferred envelope for a session, first-kept on a sequence tie so
/// the earliest arrival wins, mirroring the ordering layer's tie rule.
pub(super) fn latest_deferred(
    ctx: &TickContext<'_>,
    session: SessionKey,
) -> Option<domain::CommandEnvelope> {
    let mut latest: Option<domain::CommandEnvelope> = None;
    for envelope in ctx.deferred(RulePhase::PlayerMotion) {
        if envelope.session() != session.get() {
            continue;
        }
        match latest {
            Some(current) if current.sequence() >= envelope.sequence() => {}
            _ => latest = Some(envelope),
        }
    }
    latest
}
/// Authority input rule mirror (`validPlayerInput` in
/// `packages/server/sim/entity/placement.go`): move axes in -1..=1 with a
/// finite yaw and a pitch inside +/-(pi/2 - 0.01). Yaw needs no range gate:
/// any finite rotation normalizes into [-pi, pi).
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
/// Source `SneakEdgeHolds`: at most two forward foot queries. An unavailable
/// cell counts as support, so loading cannot invent an input clamp.
pub(super) fn sneak_edge_holds(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
    step: PhysicsControls,
) -> Result<bool, ServerError> {
    let direction = engine::native::physics::movement_target(
        step.move_x,
        step.move_z,
        1.0,
        step.yaw_sin,
        step.yaw_cos,
    );
    if direction == [0.0; 3] {
        return Ok(true);
    }
    let probe: [f32; 3] =
        std::array::from_fn(|axis| position[axis] + direction[axis] * (HALF_WIDTH + 0.05));
    let side = [-direction[2] * HALF_WIDTH, 0.0, direction[0] * HALF_WIDTH];
    let foot_y = checked_floor(position[1] - GROUND_PROBE)?;
    for foot in [
        [probe[0] + side[0], probe[2] + side[2]],
        [probe[0] - side[0], probe[2] - side[2]],
    ] {
        let pos = BlockPos::new(checked_floor(foot[0])?, foot_y, checked_floor(foot[1])?);
        let Some(observed) = view.observation(dimension, pos) else {
            return Ok(true);
        };
        if world::block_collision_box(observed.block, || {
            let below_y = pos.y().checked_sub(1)?;
            view.observation(dimension, BlockPos::new(pos.x(), below_y, pos.z()))
                .map(|below| below.block)
        })
        .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}
