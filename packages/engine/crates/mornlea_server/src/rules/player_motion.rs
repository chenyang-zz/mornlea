//! Player motion authority: validated intake, kernel advance, held staging.
//!
//! This provider owns two calls: the `PlayerCommand`-phase control intake for
//! `PlayerInput` commands, and the per-actor `PlayerMotion`-phase advance. The
//! intake validates one envelope, commits held controls and look before action
//! advancement, and defers it to the motion phase through [`TickContext::defer`].
//! Initialized command-prefix advancement uses the canonical admitted runtime
//! controls, including a later placement look; raw direct calls resolve their
//! supplied deferred input. Both paths step the accepted F1 kernels, and an idle
//! tick retains held controls. Intake order
//! is arrival order, so the first envelope kept at a tied sequence is the
//! earliest arrival, matching the ordering layer's tie rule (`order_commands`
//! in `domain`).
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/placement.go` (`validPlayerInput`,
//!   `validPlayerLook`, `normalizeYaw`): authority input range -1..=1 per move
//!   axis, finite yaw, finite pitch inside +/-(pi/2 - 0.01).
//! - `packages/server/sim/entity/tick.go` (`ApplyPlayerCommands`): the intake
//!   admits only active players, records the sequence before validating, and an
//!   invalid input zeroes movement, keeps yaw, and clears held bits.
//! - `packages/server/sim/runtime/engine_step.go`: the ordering layer admits a
//!   command only above the session's last admitted sequence; the silent
//!   stale/duplicate skip surfaces here as the rejected report.
//! - `packages/shared/physics/step.go` (`StepWithTunables`, `stepSweepBounds`,
//!   `stepPrismFor`, `encodeStepInput`): the fixed-step snapshot discipline,
//!   sweep and collision prism now owned by the engine and actor motion.
//! - `packages/shared/physics/types.go` (`BlockCollisionBoxes`,
//!   `PlayerBounds`): the per-block collision shapes and the feet-centered
//!   player box used for the grid and the submersion scan.
//! - `packages/shared/physics/submersion.go`
//!   (`SubmersionFlagsWithTunables`): body immersion derived from the staged
//!   blocks; unobserved cells read as non-fluid, so immersion is never invented
//!   from missing data.
//!
//! The advance runs the accepted F1 kernels: `PreparedMotion` steps one fixed
//! step at the snapshot `fixed_delta_seconds` (0.05 at source defaults) while
//! `NativeCollision` resolves against the staged grid, where unobserved cells
//! stay unloaded so the kernel treats them as blocking. Tunables
//! ([`RuleTunables`]) are snapshotted from the staged environment once per
//! motion call and never reread mid-tick. Publication motion is the staged
//! kernel output itself, never a prediction, and this provider emits no events.
//!
//! Held controls live in
//! [`ActorRuntime::controls`](crate::core::contracts::ActorRuntime::controls) for the
//! Interaction-phase sneak gate: this provider is the single writer, staging
//! the resolved control (`Some` for the latest validated input, `None` once
//! cleared or never held) during intake and on every successful advance. Invalid
//! input also interrupts eating, bow and mining progress before action providers
//! run. The remaining runtime fields retain the current record unchanged
//! because the shared staging surface replaces the whole record. A first
//! control call uses the survival
//! initializer to preserve the saved hunger and respawn defaults.
//!
//! Oxygen, fall damage and exhaustion belong to the survival provider;
//! trample and snow-footprint collection belong to the crops provider.
//! Sneak-edge clamping and safe-location tracking still require separate
//! qualification at their motion and lifecycle boundaries.

use domain::{
    BlockPos, Command, CommandEnvelope, Dimension, FiniteVec3, LookAngles, MotionState,
    MotionStateParts, PlayerControl, PlayerControlParts, RejectReason,
};
use engine::native::contracts::physics::{PhysicsControls, PhysicsState, PhysicsTuning};

use crate::core::actor_motion::collision_cell;
use crate::core::actor_motion::{Body, checked_floor, submersion_flags};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, ActorRecord, PhaseReport, RuleCall, RuleEffect, RulePhase,
    ServerError, SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::player_survival::merged_runtime;

/// Pitch bound mirror of `validPlayerLook` in
/// `packages/server/sim/entity/placement.go`: `float32(math.Pi/2 - 0.01)`.
const MAX_PITCH: f32 = (std::f64::consts::PI / 2.0 - 0.01) as f32;

/// Player half width (`PlayerWidth / 2`, `packages/shared/physics/types.go`).
const HALF_WIDTH: f32 = 0.3;
/// Ground support probe (`GroundProbe`).
const GROUND_PROBE: f32 = 1e-4;

/// Settles one `PlayerInput` envelope or advances one active player, exactly
/// one of which the call shape names.
///
/// Intake (`RulePhase::PlayerCommand` with a command and no actor) admits the
/// envelope only above the session's last deferred sequence, then validates
/// the control: a valid envelope stages controls and look, then reports applied;
/// a stale or duplicate envelope reports rejected with nothing deferred, and an invalid
/// envelope defers its tombstone, clears controls and action progress, and
/// returns [`ServerError::InvalidInput`]. This admitted cleanup keeps pose and
/// look unchanged. Malformed shapes and missing sessions stage nothing.
///
/// Advance (`RulePhase::PlayerMotion` with a player actor and no command)
/// snapshots the tick-start tunables, resolves the latest deferred control for
/// the session (retaining held input when absent), steps the F1 kernels, and
/// stages the advanced actor plus the held-controls runtime record. Any other
/// shape refuses without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => run_intake(ctx, &call),
        RulePhase::PlayerMotion => run_motion(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

/// Consumes live input admission without routing a refused tombstone to other
/// providers. Only the intake's explicit control refusal is a wire outcome;
/// reservation, initialization and trusted staging errors remain hard failures.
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

/// Placement admission owns look before actor actions, independently of the
/// later physical placement outcome. It preserves held actions and their progress.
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
    let mut record = match ctx.read().actor(actor) {
        Some(record) if record.lifecycle == ActorLifecycle::Active => record.clone(),
        _ => return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady)),
    };
    let look = intent.look();
    if !(-MAX_PITCH..=MAX_PITCH).contains(&look.pitch()) {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    record.look = LookAngles::try_new(normalize_yaw(look.yaw()), look.pitch()).map_err(|_| {
        ServerError::Internal {
            invariant: "placement admission look",
        }
    })?;
    let mut runtime = merged_runtime(&ctx.read(), &record)?;
    runtime.controls = runtime.controls.map(|control| {
        PlayerControl::new(PlayerControlParts {
            movement: control.movement(),
            look: record.look,
            actions: control.actions(),
        })
    });
    // Reserve the bounded interaction before committing the control basis.
    ctx.defer(*envelope, RulePhase::Interaction)?;
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Actor(record),
        RuleEffect::Runtime(runtime),
    ]))
    .map_err(|_| ServerError::Internal {
        invariant: "placement admission staging",
    })?;
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }))
}

/// One intake: validate a `PlayerInput` envelope and commit controls and look
/// before action advancement, mirroring `ApplyPlayerCommands`
/// (`packages/server/sim/entity/tick.go`).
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
    let mut record = match ctx.read().actor(actor) {
        Some(record) if record.lifecycle == ActorLifecycle::Active => record.clone(),
        _ => return Err(ServerError::InvalidInput { field: "session" }),
    };
    if let Some(latest) = latest_deferred(ctx, session)
        && latest.sequence() >= envelope.sequence()
    {
        return Ok(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1,
        });
    }
    // Reserve the admitted sequence before changing state. An invalid latest
    // is a tombstone, not a release: clear draw progress before BowDraw can
    // interpret the cleared primary bit as firing an arrow.
    ctx.defer(*envelope, RulePhase::PlayerMotion)?;
    let mut runtime = merged_runtime(&ctx.read(), &record)?;
    if !valid_control(control) {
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
    runtime.controls = Some(control);
    record.look = LookAngles::try_new(normalize_yaw(control.look().yaw()), control.look().pitch())
        .map_err(|_| ServerError::Internal {
            invariant: "player intake look",
        })?;
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Actor(record),
        RuleEffect::Runtime(runtime),
    ]))
    .map_err(|_| ServerError::Internal {
        invariant: "player intake staging",
    })?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

/// One advance: step the latest held control through the F1 kernels and stage
/// the result, mirroring the player leg of the Go movement advance
/// (`packages/server/sim/entity/player.go`) minus the survival-adjacent
/// settlement the module docs assign to later nodes.
fn run_motion(ctx: &mut TickContext<'_>, call: &RuleCall<'_>) -> Result<PhaseReport, ServerError> {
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
fn latest_deferred(ctx: &TickContext<'_>, session: SessionKey) -> Option<domain::CommandEnvelope> {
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
fn valid_control(control: PlayerControl) -> bool {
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
fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}

/// Source `SneakEdgeHolds`: at most two forward foot queries. An unavailable
/// cell counts as support, so loading cannot invent an input clamp.
fn sneak_edge_holds(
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
        if collision_cell(observed.block)?.used() > 0 {
            return Ok(true);
        }
    }
    Ok(false)
}
