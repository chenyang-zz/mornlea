//! Companion action execution: intent validation, shared-exit motion, atomic placement.
//!
//! This provider owns the three companion batch calls, each with
//! actor/command/internal all `None`; any other shape refuses with
//! [`ServerError::InvalidInput`] field `"companion_call"` before effects:
//!
//! - `RulePhase::CompanionIntent` validates every envelope on
//!   [`AuthorityReadView::companion_actions`] in arrival order and selects the
//!   first valid action per companion ID. Invalid payloads, unknown or
//!   inactive companions, and same-ID later duplicates are ignored with zero
//!   effects and zero staged state; they count `rejected`, never error.
//! - `RulePhase::CompanionMotion` steps every active companion through the
//!   accepted motion kernel path: a selected `Move` steers with its
//!   components, jump and normalized yaw, while any other selection or no
//!   selection steps neutral input retaining the current yaw.
//! - `RulePhase::CompanionPlacement` settles selected `Place` intents in
//!   companion-ID byte order through the shared transaction.
//!
//! Selection is recomputed from the view on every call and shared with mining.
//! Movement and placement last one tick; mining owns its separately retained
//! hold in companion runtime, so an interrupted progress record cannot release it.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/companion_action.go` (`validCompanionAction`,
//!   `applyCompanionActions`, `advanceActiveCompanions`): the payload defense
//!   (move components in [-1, 1] with finite yaw, mine/place target Y in
//!   [-64, 320), place block non-air and registered), first-valid-per-ID in
//!   arrival order, neutral input retaining yaw for non-`Move` companions with
//!   no persistence across ticks, and the shared player physics exit
//!   (`TestCompanionActionSharesPlayerPhysicsExit`).
//! - `packages/server/sim/entity/companion_placement.go`
//!   (`settleCompanionPlacements`, `completeCompanionPlacement`): ID byte-order
//!   settle, first-commit-wins on competing claims, and silent refusal with no
//!   staged failure entry.
//! - `packages/server/sim/entity/placement.go` (`normalizeYaw`): the yaw
//!   convention `atan2(-x, -z)` normalized into [-pi, pi).
//! - `packages/shared/physics/step.go`, `collision.go`, `submersion.go` and
//!   `types.go`: the kernel-facing sweep, prism, grid and submersion mirrors,
//!   identical in shape to the accepted player-motion plumbing because the Go
//!   companion advance runs the same `StepWithTunables`.
//!
//! Deliberate boundaries. Provenance (generation/attempt/digest/run/snapshot)
//! stays ingress-owned at admit time: no provider-visible gate accessor
//! exists, so the provider never re-reads gates. Placement reuses
//! [`resolve_companion_place`] plus [`MutationTxn::try_place`] as-is; every
//! refusal stages nothing and counts `rejected`. Placement-before-interaction
//! order is a reducer constraint, not provider code.

use domain::{
    BlockPos, CompanionId, FiniteVec3, LookAngles, MotionState, MotionStateParts, registered_block,
};
use engine::native::contracts::physics::{PhysicsControls, PhysicsState, PhysicsTuning};

use crate::core::actor_motion::{Body, submersion_flags};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, ActorRecord, CompanionAction, PhaseReport, RuleCall, RuleEffect,
    RulePhase, ServerError,
};
use crate::core::mutation::resolve_companion_place;
use crate::core::state::{AuthorityReadView, TickContext};

/// Lowest world Y, inclusive (`core.MinY`, `packages/shared/core/pos.go`).
const MIN_Y: i32 = -64;
/// Highest world Y, exclusive (`core.MaxY`).
const MAX_Y: i32 = 320;
/// Air (`core.AirID`, `packages/shared/core/block.go`).
const AIR: u16 = 0;

/// The three batch calls this provider owns: intent validation, motion
/// advance, and placement settle. Every call carries no actor, command or
/// internal handle; any other shape refuses with the frozen field before
/// staging anything.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::CompanionIntent | RulePhase::CompanionMotion | RulePhase::CompanionPlacement => {
        }
        _ => {
            return Err(ServerError::InvalidInput {
                field: "companion_call",
            });
        }
    }
    if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput {
            field: "companion_call",
        });
    }
    match call.phase {
        RulePhase::CompanionIntent => run_intent(ctx),
        RulePhase::CompanionMotion => run_motion(ctx),
        RulePhase::CompanionPlacement => run_placement(ctx),
        _ => Err(ServerError::InvalidInput {
            field: "companion_call",
        }),
    }
}

/// Payload defense mirror (`validCompanionAction` in
/// `packages/server/sim/entity/companion_action.go`): `Move` components in
/// [-1, 1] with finite yaw, mine/place targets inside the world vertical
/// range, and `Place` additionally non-air and registered. `MineRelease`
/// carries no payload constraint. The envelope constructor already enforces
/// the structural half; the provider re-checks because a raw literal can
/// bypass it.
fn valid_action(action: &CompanionAction) -> bool {
    match action {
        CompanionAction::Move {
            move_x,
            move_z,
            yaw,
            ..
        } => (-1..=1).contains(move_x) && (-1..=1).contains(move_z) && yaw.is_finite(),
        CompanionAction::MineHold { target } => valid_target(*target),
        CompanionAction::MineRelease => true,
        CompanionAction::Place { target, block } => {
            valid_target(*target) && *block != AIR && registered_block(*block)
        }
    }
}

/// Target vertical bound mirror (`validCompanionActionTarget`): X/Z name any
/// column while Y must land inside the world height range.
fn valid_target(target: BlockPos) -> bool {
    (MIN_Y..MAX_Y).contains(&target.y())
}

/// First valid action per companion ID in arrival order
/// (`applyCompanionActions`): an envelope already holding a selection for its
/// ID is a duplicate, an invalid payload is refused, and only `Active`
/// [`ActorKey::Companion`] records are selectable. Returns the selections
/// with the envelope count; the caller derives `rejected` as the ignored
/// remainder.
pub(crate) fn select(view: &AuthorityReadView<'_>) -> (Vec<(CompanionId, CompanionAction)>, usize) {
    let envelopes = view.companion_actions();
    let examined = envelopes.len();
    let mut selected = Vec::new();
    for envelope in envelopes {
        let id = envelope.companion_id;
        if selected.iter().any(|(known, _)| *known == id) {
            continue;
        }
        if !valid_action(&envelope.action) {
            continue;
        }
        match view.actor(ActorKey::Companion(id)) {
            Some(record) if record.lifecycle == ActorLifecycle::Active => {}
            _ => continue,
        }
        selected.push((id, envelope.action.clone()));
    }
    (selected, examined)
}

/// Intent validation: count the arrival-order selections without staging
/// anything, so ignored envelopes leave no effects and no staged state.
fn run_intent(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let view = ctx.read();
    let (selected, examined) = select(&view);
    let applied = selected.len();
    Ok(PhaseReport {
        examined,
        applied,
        carried: 0,
        rejected: examined - applied,
    })
}

/// Motion advance (`advanceActiveCompanions`): every active companion steps
/// once through the shared kernels in ID byte order. A selected `Move`
/// steers with its components, jump passthrough and normalized yaw; any
/// other selection or none steps neutral input retaining the current yaw,
/// following the player-motion neutral convention. Inputs never persist:
/// the selection is recomputed from the view and only stepped actor records
/// are staged.
fn run_motion(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let tunables = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "companion motion snapshot",
        })?
        .tunables;
    let tuning: PhysicsTuning = tunables.physics();
    let view = ctx.read();
    let (selected, _) = select(&view);
    let mut companions: Vec<(ActorKey, ActorRecord)> = view
        .actors()
        .iter()
        .filter(|record| {
            record.lifecycle == ActorLifecycle::Active
                && matches!(record.key, ActorKey::Companion(_))
        })
        .map(|record| (record.key, record.clone()))
        .collect();
    companions.sort_by_key(|(key, _)| match key {
        ActorKey::Companion(id) => id.bytes(),
        _ => [u8::MAX; 16],
    });
    let mut stepped = 0;
    for (key, record) in companions {
        let action = selected
            .iter()
            .find(|(id, _)| ActorKey::Companion(*id) == key)
            .map(|(_, action)| action);
        step_companion(ctx, key, &record, action, tunables.eye_height(), tuning)?;
        stepped += 1;
    }
    Ok(PhaseReport {
        examined: stepped,
        applied: stepped,
        carried: 0,
        rejected: 0,
    })
}

/// One authoritative physics step for a companion, mirroring the player
/// advance shape: finite-pose gate, tick-start tunables, the kernel call
/// over the staged grid, and the advanced actor record. A `Move` selection
/// also turns the staged facing to the normalized action yaw; a neutral
/// step keeps the current look.
fn step_companion(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    record: &ActorRecord,
    action: Option<&CompanionAction>,
    eye_height: f32,
    tuning: PhysicsTuning,
) -> Result<(), ServerError> {
    let (move_x, move_z, jump, yaw) = match action {
        Some(CompanionAction::Move {
            move_x,
            move_z,
            jump,
            yaw,
        }) => (*move_x, *move_z, *jump, normalize_yaw(*yaw)),
        _ => (0, 0, false, record.look.yaw()),
    };
    let position = record.motion.position().get();
    let velocity = record.motion.velocity().get();
    let on_ground = record.motion.on_ground();
    // Explicit pose rule mirror (`ValidState` in
    // `packages/shared/physics/types.go`): a non-finite position or velocity
    // refuses as invalid input with nothing staged, keeping a future
    // relaxation from reaching the kernel path.
    if !position
        .iter()
        .chain(&velocity)
        .all(|component| component.is_finite())
    {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    let dimension = record.dimension;
    let view = ctx.read();
    let (body_in_fluid, _) = submersion_flags(&view, dimension, position, eye_height)?;
    let step = PhysicsControls {
        move_x,
        move_z,
        jump,
        sprinting: false,
        sneaking: false,
        yaw_sin: f64::from(yaw).sin() as f32,
        yaw_cos: f64::from(yaw).cos() as f32,
        body_in_fluid,
    };
    let stepped = Body::Companion.advance(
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
                invariant: "companion motion step",
            }
        })?,
        velocity: FiniteVec3::try_new(stepped.state.velocity).map_err(|_| {
            ServerError::Internal {
                invariant: "companion motion step",
            }
        })?,
        on_ground: stepped.state.on_ground,
    });
    let look =
        LookAngles::try_new(yaw, record.look.pitch()).map_err(|_| ServerError::Internal {
            invariant: "companion motion staging",
        })?;
    let advanced = ActorRecord::try_new(
        actor,
        record.lifecycle,
        dimension,
        motion,
        look,
        record.survival,
        record.body.clone(),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "companion motion staging",
    })?;
    ctx.stage(RuleEffect::Actor(advanced))
        .map_err(|_| ServerError::Internal {
            invariant: "companion motion staging",
        })
}

/// Placement settle (`settleCompanionPlacements`): selected `Place` intents
/// commit in companion-ID byte order through the shared transaction, so
/// competing claims resolve first-commit-wins through the ordinary revision
/// advance. Every refusal (stale, unobserved, consumed, missing item,
/// competing write) stages nothing and counts `rejected`; no failure entry
/// is staged anywhere.
fn run_placement(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let view = ctx.read();
    let (selected, _) = select(&view);
    let mut proposals: Vec<(CompanionId, BlockPos, u16)> = selected
        .iter()
        .filter_map(|(id, action)| match action {
            CompanionAction::Place { target, block } => Some((*id, *target, *block)),
            _ => None,
        })
        .collect();
    proposals.sort_by_key(|(id, _, _)| id.bytes());
    let mut applied = 0;
    let mut rejected = 0;
    for (id, target, block) in proposals {
        let resolved = match resolve_companion_place(id, target, block, &ctx.read()) {
            Ok(resolved) => resolved,
            Err(_) => {
                rejected += 1;
                continue;
            }
        };
        match ctx.transaction().try_place(resolved) {
            Ok(_) => applied += 1,
            Err(_) => rejected += 1,
        }
    }
    Ok(PhaseReport {
        examined: applied + rejected,
        applied,
        carried: 0,
        rejected,
    })
}

/// Yaw normalization mirror (`normalizeYaw` in
/// `packages/server/sim/entity/placement.go`): float64 remainder into
/// [-pi, pi), the shared `atan2(-x, -z)` facing convention.
fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}
