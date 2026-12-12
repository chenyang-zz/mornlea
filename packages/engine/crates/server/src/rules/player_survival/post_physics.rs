use super::*;

/// Post-step settlement: motion charges, peak tracking with the landing fall
/// curve, then the confirmed-pose emission.
///
/// Jump, swim and sprint mirror the two motion charge sites in
/// `advanceActivePlayers` against the pre-step snapshot: a real-ground jump
/// (jump held, pre-step grounded and dry, post-step airborne) charges 50 once
/// per takeoff; body-submerged steps charge the exact fixed-point displacement
/// in thousandths, capped at 65535; held sprint with forward intent on dry
/// pre-step ground charges 80. The peak resets on ground or body water and
/// otherwise tracks the maximum, and the landing damage is
/// `max(0, floor(peak - land) - 3)` through the shared damage entry, so armor
/// never reduces it. The pre-step snapshot identifies the landing edge and
/// resets the peak for ground or newly arrived fluid before movement. Direct
/// provider harnesses without a snapshot retain the explicit landing fallback.
///
/// A call that kills stages the zero-health record silently: like
/// `settleDeaths` running before publication, no half-dead pose is emitted;
/// the later settling call stages the respawn. The damage observation still
/// fires on the killing blow. Otherwise, with a staged world record, the call
/// emits one confirmed pose carrying the existing tick and input sequence.
pub(super) fn post_physics(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    record: &ActorRecord,
    runtime: &ActorRuntime,
    exhaustion_threshold: u16,
) -> Result<PhaseReport, ServerError> {
    let position = record.motion.position().get();
    if !runtime.peak_y.is_finite() {
        return Err(ServerError::Internal {
            invariant: "player survival peak",
        });
    }
    let body_in_fluid = body_submerged(&ctx.read(), record.dimension, position)?;
    // Validate both prisms before draining receipts or staging effects: an
    // unrepresentable pre-step body must refuse with the same pending work.
    let pre_step = ctx
        .read()
        .pre_step_motion(record.key)
        .map(|pre| {
            let pre_position = pre.position().get();
            body_submerged(&ctx.read(), record.dimension, pre_position)
                .map(|pre_fluid| (pre, pre_position, pre_fluid))
        })
        .transpose()?;
    let mut peak_baseline = runtime.peak_y;
    if let Some((pre, pre_position, pre_fluid)) = pre_step
        && (pre.on_ground() || pre_fluid)
    {
        peak_baseline = pre_position[1];
    }
    if body_in_fluid {
        peak_baseline = position[1];
    }
    let mut work = load_work(record, runtime);
    let held = held_control(ctx, session, runtime.controls);
    // Sprint eligibility belongs to the motion input, before any exhaustion
    // debit can consume the hunger point that admitted this step's sprint.
    let sprinting = held.is_some_and(|control| {
        control.actions().sprinting
            && work.hunger >= SPRINT_HUNGER_GATE
            && !control.actions().sneaking
    });
    // Noted mining/till/melee charges settle before this tick's fall, closest
    // to the reference earn-time settlement a phased tick allows. Charge order
    // is immaterial: the loop result depends only on the summed charges, never
    // their sequence.
    for kind in take_own_charges(ctx, record.key)? {
        settle_exhaustion(&mut work, charge_milli(kind), exhaustion_threshold);
    }
    // Motion charges read the pre-step snapshot the context took at
    // construction: without it (a context built empty) no charge fires, so a
    // missing snapshot never invents exhaustion.
    if let Some((pre, pre_position, pre_fluid)) = pre_step {
        let movement = held.map(|control| control.movement());
        // Source settlement order is jump, swim, then sprint. Jump uses the
        // dry real-ground takeoff edge, not an airborne held jump.
        if movement.is_some_and(|movement| movement.jump)
            && pre.on_ground()
            && !pre_fluid
            && !record.motion.on_ground()
        {
            settle_exhaustion(&mut work, JUMP_EXHAUSTION_MILLI, exhaustion_threshold);
        }
        // Swimming: body-submerged pre-step steps charge the exact
        // fixed-point horizontal displacement, independent of held input;
        // still water naturally converts to zero with no extra branch.
        if pre_fluid {
            let post_position = record.motion.position().get();
            settle_exhaustion(
                &mut work,
                swim_exhaustion_milli(pre_position, post_position),
                exhaustion_threshold,
            );
        }
        if sprinting
            && movement.is_some_and(|movement| movement.move_z > 0)
            && pre.on_ground()
            && !pre_fluid
        {
            settle_exhaustion(&mut work, SPRINT_EXHAUSTION_MILLI, exhaustion_threshold);
        }
    }
    if record.motion.on_ground() && pre_step.is_none_or(|(pre, _, _)| !pre.on_ground()) {
        // The source subtracts float32 positions before flooring. Bound the
        // conversion and subtraction so extreme finite heights stay defined.
        let height = f64::from(peak_baseline - position[1]).floor().max(0.0) as i32;
        let fall = height.saturating_sub(3).max(0);
        let dealt = apply_damage(&mut work, fall);
        emit_damage(ctx, session, dealt)?;
    }
    let peak_y = if record.motion.on_ground() || body_in_fluid {
        position[1]
    } else {
        peak_baseline.max(position[1])
    };
    write_back(ctx, record, runtime, &work, held, peak_y)?;
    // A fresh kill stays silent for the later settling call, exactly like the
    // reference death settlement running before publication.
    if work.health == 0 {
        return Ok(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        });
    }
    if let Some(world) = ctx.read().world() {
        emit_pose(ctx, session, world)?;
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Initialized command dispatch retains its canonical controls, including a
/// later placement look, across oxygen and post-physics writeback. Raw direct
/// calls use the latest valid deferred input; an invalid latest clears to
/// neutral, and no incoming input retains the staged basis.
pub(super) fn held_control(
    ctx: &TickContext<'_>,
    session: SessionKey,
    staged: Option<PlayerControl>,
) -> Option<PlayerControl> {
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
    match latest {
        Some(envelope) => match envelope.command() {
            Command::PlayerInput(control) if valid_control(control) => {
                if ctx.owns_command_prefix() {
                    staged
                } else {
                    Some(control)
                }
            }
            _ => None,
        },
        None => staged,
    }
}
/// Swim displacement conversion mirror (`swimExhaustionMilli` in
/// `packages/server/sim/entity/hunger.go`): the only float in the hunger
/// domain. Horizontal distance only, truncated down to whole thousandths
/// (never rounded, so resting jitter accrues nothing), capped at the `uint16`
/// ceiling instead of wrapping. Zero and NaN both convert to zero: NaN needs
/// its own arm because every NaN comparison is false, exactly like the
/// reference guard the two arms spell out.
pub(super) fn swim_exhaustion_milli(before: [f32; 3], after: [f32; 3]) -> u16 {
    let dx = f64::from(after[0]) - f64::from(before[0]);
    let dz = f64::from(after[2]) - f64::from(before[2]);
    let distance = (dx * dx + dz * dz).sqrt();
    if distance.is_nan() || distance <= 0.0 {
        return 0;
    }
    let scaled = distance * 1000.0 * SWIM_MILLI_PER_BLOCK;
    if scaled >= f64::from(u16::MAX) * 1000.0 {
        return u16::MAX;
    }
    (scaled as i64 / 1000) as u16
}
/// Latest input sequence for pose attribution: the maximum deferred sequence
/// for the session, recorded before validation exactly like
/// `lastInputSequence` in `ApplyPlayerCommands`
/// (`packages/server/sim/entity/tick.go`).
pub(super) fn latest_sequence(ctx: &TickContext<'_>, session: SessionKey) -> u64 {
    let mut sequence = 0;
    for envelope in ctx.deferred(RulePhase::PlayerMotion) {
        if envelope.session() == session.get() {
            sequence = sequence.max(envelope.sequence());
        }
    }
    sequence
}
/// Confirmed-pose emission: one `PlayerState` routed to the session, carrying
/// the existing tick and input sequence over the just-staged actor. Mining
/// stays idle because the mining lane has no read port yet; the serial
/// reducer merges the real record.
pub(super) fn emit_pose(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    world: domain::WorldState,
) -> Result<(), ServerError> {
    let tick = ctx.read().tick();
    let sequence = latest_sequence(ctx, session);
    let record =
        ctx.read()
            .actor(ActorKey::Player(session))
            .cloned()
            .ok_or(ServerError::Internal {
                invariant: "player survival pose",
            })?;
    let mining = MiningState::try_new(MiningStateParts {
        active: false,
        target: BlockPos::ORIGIN,
        progress: 0,
        required: 0,
        harvestable: false,
    })
    .map_err(|_| ServerError::Internal {
        invariant: "player survival pose",
    })?;
    let pose = PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: sequence,
        dimension: record.dimension,
        motion: record.motion,
        look: record.look,
        ready: true,
        reset: ctx
            .read()
            .runtime(record.key)
            .map(|runtime| runtime.reset)
            .unwrap_or(false),
        mining,
        survival: record.survival,
        world,
    });
    ctx.emit(domain::RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::PlayerState(pose),
    ))
    .map_err(|_| ServerError::Internal {
        invariant: "player survival emission",
    })?;
    Ok(())
}
/// Authority input rule mirror (`validPlayerInput` and `validPlayerLook` in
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
/// Fluid view mirror (`IsFluidAt` on the authority dimension): staged and
/// fluid, never invented from an unobserved cell.
pub(super) fn is_fluid_at(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    view.observation(dimension, pos)
        .is_some_and(|observed| (FLUID_FIRST..=FLUID_LAST).contains(&observed.block))
}
/// Body immersion mirror (`SubmersionFlagsWithTunables` in
/// `packages/shared/physics/submersion.go`): the feet-centered box over staged
/// blocks. Unobserved cells read as non-fluid, matching the motion provider.
pub(super) fn body_submerged(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<bool, ServerError> {
    let minimum = [
        checked_floor(position[0] - HALF_WIDTH)?,
        checked_floor(position[1])?,
        checked_floor(position[2] - HALF_WIDTH)?,
    ];
    let maximum = [
        fluid_upper(position[0] + HALF_WIDTH, minimum[0])?,
        fluid_upper(position[1] + PLAYER_HEIGHT, minimum[1])?,
        fluid_upper(position[2] + HALF_WIDTH, minimum[2])?,
    ];
    for y in minimum[1]..=maximum[1] {
        for x in minimum[0]..=maximum[0] {
            for z in minimum[2]..=maximum[2] {
                if is_fluid_at(view, dimension, BlockPos::new(x, y, z)) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
/// AABB upper-cell mirror (`fluidCellUpperBound`): `ceil - 1` so a box merely
/// touching a cell boundary does not claim the neighbor, clamped to scan at
/// least one cell.
pub(super) fn fluid_upper(maximum: f32, lower: i32) -> Result<i32, ServerError> {
    Ok(checked_ceil(maximum)?
        .checked_sub(1)
        .ok_or(ServerError::InvalidInput { field: "actor" })?
        .max(lower))
}
/// Checked floor mirror (`collisionCheckedFloor` in
/// `packages/shared/physics/collision.go`): outside int32 the cell is
/// unrepresentable and the call refuses without effect.
pub(super) fn checked_floor(value: f32) -> Result<i32, ServerError> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(COORD_MIN..=COORD_MAX).contains(&floored) {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    Ok(floored as i32)
}
/// Checked ceil mirror (`collisionCheckedCeil`), same refusal policy.
pub(super) fn checked_ceil(value: f32) -> Result<i32, ServerError> {
    let ceiling = f64::from(value).ceil();
    if !ceiling.is_finite() || !(COORD_MIN..=COORD_MAX).contains(&ceiling) {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    Ok(ceiling as i32)
}
