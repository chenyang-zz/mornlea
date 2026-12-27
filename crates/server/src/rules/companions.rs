//! Companion action execution: intent validation, shared-exit motion, atomic placement.

use domain::{
    BlockPos, CompanionId, FiniteVec3, LookAngles, MotionState, MotionStateParts, registered_block,
};
use engine::native::contracts::physics::{MobMoveInput, PhysicsState, PhysicsTuning};

use crate::core::actor_motion::{DEFAULT_BODY_HEIGHT, normalize_yaw, step_mob};
use crate::core::companion_chat::MAX_CONFIGURED_COMPANIONS;
use crate::core::contracts::{
    ActorKey, ActorLifecycle, ActorRecord, CompanionAction, PhaseReport, RuleCall, RuleEffect,
    RulePhase, ServerError,
};
use crate::core::mutation::resolve_companion_place;
use crate::core::state::{AuthorityReadView, TickContext};

const MIN_Y: i32 = -64;
const MAX_Y: i32 = 320;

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
            valid_target(*target) && *block != domain::blocks::AIR && registered_block(*block)
        }
    }
}

fn valid_target(target: BlockPos) -> bool {
    (MIN_Y..MAX_Y).contains(&target.y())
}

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

pub(crate) fn select_for(
    view: &AuthorityReadView<'_>,
    target_id: CompanionId,
) -> Option<CompanionAction> {
    match view.actor(ActorKey::Companion(target_id)) {
        Some(record) if record.lifecycle == ActorLifecycle::Active => {}
        _ => return None,
    }
    view.companion_actions()
        .iter()
        .find(|envelope| envelope.companion_id == target_id && valid_action(&envelope.action))
        .map(|envelope| envelope.action.clone())
}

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

fn run_motion(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let tunables = ctx
        .read()
        .environment()
        .ok_or(ServerError::Internal {
            invariant: "companion motion snapshot",
        })?
        .tunables;
    let tuning: PhysicsTuning = tunables.physics();
    let mut stack: [Option<CompanionId>; MAX_CONFIGURED_COMPANIONS] =
        [None; MAX_CONFIGURED_COMPANIONS];
    let mut stack_len = 0usize;
    let mut overflow: Vec<CompanionId> = Vec::new();
    {
        let view = ctx.read();
        for record in view.actors() {
            let ActorKey::Companion(id) = record.key else {
                continue;
            };
            if record.lifecycle != ActorLifecycle::Active {
                continue;
            }
            if overflow.is_empty() && stack_len < stack.len() {
                stack[stack_len] = Some(id);
                stack_len += 1;
            } else {
                if overflow.is_empty() {
                    overflow.extend(stack[..stack_len].iter().flatten().copied());
                }
                overflow.push(id);
            }
        }
    }
    let mut stepped = 0;
    if overflow.is_empty() {
        stack[..stack_len].sort_by_key(|id| id.expect("active companion id").bytes());
        for id in stack[..stack_len].iter().flatten().copied() {
            step_companion(ctx, id, tunables.eye_height(), tuning)?;
            stepped += 1;
        }
    } else {
        overflow.sort_by_key(|id| id.bytes());
        for id in overflow {
            step_companion(ctx, id, tunables.eye_height(), tuning)?;
            stepped += 1;
        }
    }
    Ok(PhaseReport {
        examined: stepped,
        applied: stepped,
        carried: 0,
        rejected: 0,
    })
}

fn step_companion(
    ctx: &mut TickContext<'_>,
    id: CompanionId,
    eye_height: f32,
    tuning: PhysicsTuning,
) -> Result<(), ServerError> {
    let actor = ActorKey::Companion(id);
    let advanced = {
        let view = ctx.read();
        let record = view.actor(actor).ok_or(ServerError::Internal {
            invariant: "companion motion snapshot",
        })?;
        let action = select_for(&view, id);
        let (move_x, move_z, jump, yaw) = match action {
            Some(CompanionAction::Move {
                move_x,
                move_z,
                jump,
                yaw,
            }) => (move_x, move_z, jump, normalize_yaw(yaw)),
            _ => (0, 0, false, record.look.yaw()),
        };
        let position = record.motion.position().get();
        let velocity = record.motion.velocity().get();
        let on_ground = record.motion.on_ground();
        let dimension = record.dimension;
        let stepped = step_mob(
            &view,
            dimension,
            MobMoveInput {
                state: PhysicsState {
                    position,
                    velocity,
                    on_ground,
                },
                move_x,
                move_z,
                jump,
                yaw,
                tuning,
                eye_height,
                height: DEFAULT_BODY_HEIGHT,
            },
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
        ActorRecord::try_new(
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
        })?
    };
    ctx.stage(RuleEffect::Actor(advanced))
        .map_err(|_| ServerError::Internal {
            invariant: "companion motion staging",
        })
}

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
