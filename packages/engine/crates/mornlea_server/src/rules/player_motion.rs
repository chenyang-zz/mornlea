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

mod motion;
use self::motion::{latest_deferred, normalize_yaw, run_motion, valid_control};
