use domain::blocks::{BlockId, BlockState, DoorHalf, state_of};
use domain::mining::is_door;
use domain::{
    BlockPos, Command, CommandEnvelope, Dimension, Event, EventRecipient, PlacementSuccess,
    RejectReason, RoutedEvent,
};

use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::RuleReject;
use crate::core::contracts::{
    ActorKey, ActorLifecycle, AuthorityInteraction, BlockObservation, BlockWrite, InteractionKind,
    PhaseReport, RuleCall, RulePhase, ServerError, SessionKey, SystemRule,
};
use crate::core::interaction::{cast_target_ray, look_direction};
use crate::core::mutation::{PlacementResolveFailure, resolve_place, resolve_place_checked};
use crate::core::state::{AuthorityReadView, TickContext};

mod survival;
pub(crate) use self::survival::{
    COMPOSTER_READY_TICKS, advance_composter_ready, record_composter_ready,
};

struct ActorBasis {
    dimension: Dimension,
    eye: [f32; 3],
    reach: f32,
}

fn actor_basis(view: &AuthorityReadView<'_>, actor: ActorKey) -> Result<ActorBasis, ServerError> {
    let record = view
        .actor(actor)
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    if record.lifecycle != ActorLifecycle::Active {
        return Err(ServerError::InvalidInput { field: "actor" });
    }
    let environment = view
        .environment()
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    let position = record.motion.position().get();
    Ok(ActorBasis {
        dimension: record.dimension,
        eye: [
            position[0],
            position[1]
                + crate::core::actor_motion::actor_eye_height(
                    view,
                    actor,
                    environment.tunables.eye_height(),
                ),
            position[2],
        ],
        reach: environment.tunables.interaction_reach(),
    })
}

struct RayHit {
    observed: BlockObservation,
}

fn cast_ray(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> Result<Option<RayHit>, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput {
        field: "interaction",
    };
    cast_target_ray(view, dimension, origin, direction, reach)
        .map(|hit| {
            hit.map(|hit| RayHit {
                observed: hit.observed,
            })
        })
        .map_err(|_| REFUSAL)
}

fn toggle_writes(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    look: domain::LookAngles,
) -> Result<Option<Vec<BlockWrite>>, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput {
        field: "interaction",
    };
    let basis = actor_basis(view, actor)?;
    let direction = look_direction(look.yaw(), look.pitch());
    let Some(hit) = cast_ray(view, basis.dimension, basis.eye, direction, basis.reach)? else {
        return Err(REFUSAL);
    };
    let hit_state = state_of(hit.observed.block);
    let hit_block = hit_state.map(BlockState::block);
    if !is_door(hit.observed.block)
        && !matches!(
            hit_block,
            Some(BlockId::OakFenceGate | BlockId::OakTrapdoor)
        )
    {
        return Ok(None);
    }
    if view
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking)
    {
        return Err(REFUSAL);
    }
    if let Some(state) = hit_state {
        match state.block() {
            BlockId::OakFenceGate => {
                let open = state.open().ok_or(REFUSAL)?;
                let in_wall = state.in_wall().ok_or(REFUSAL)?;
                let mut facing = state.facing().ok_or(REFUSAL)?;
                if !open {
                    let player_facing = crate::core::mutation::yaw_to_facing(look.yaw());
                    if facing == player_facing.opposite() {
                        facing = player_facing;
                    }
                }
                let next = BlockState::fence_gate(facing, !open, in_wall).id();
                return Ok(Some(vec![
                    BlockWrite::try_new(hit.observed, next).map_err(|_| REFUSAL)?,
                ]));
            }
            BlockId::OakTrapdoor => {
                let open = state.open().ok_or(REFUSAL)?;
                let next = state.with_open(!open).ok_or(REFUSAL)?.id();
                return Ok(Some(vec![
                    BlockWrite::try_new(hit.observed, next).map_err(|_| REFUSAL)?,
                ]));
            }
            _ => {}
        }
    }
    let hit_upper =
        state_of(hit.observed.block).and_then(BlockState::door_half) == Some(DoorHalf::Upper);
    let (lower_pos, upper_pos) = if hit_upper {
        (
            BlockPos::new(
                hit.observed.pos.x(),
                hit.observed.pos.y().checked_sub(1).ok_or(REFUSAL)?,
                hit.observed.pos.z(),
            ),
            hit.observed.pos,
        )
    } else {
        (
            hit.observed.pos,
            BlockPos::new(
                hit.observed.pos.x(),
                hit.observed.pos.y().checked_add(1).ok_or(REFUSAL)?,
                hit.observed.pos.z(),
            ),
        )
    };
    let lower = view
        .observation(basis.dimension, lower_pos)
        .ok_or(REFUSAL)?;
    let upper = view
        .observation(basis.dimension, upper_pos)
        .ok_or(REFUSAL)?;
    let Some(lower_state) = state_of(lower.block) else {
        return Err(REFUSAL);
    };
    let upper_ok = state_of(upper.block)
        .is_some_and(|s| s.block() == BlockId::Door && s.door_half() == Some(DoorHalf::Upper));
    if lower_state.block() != BlockId::Door
        || lower_state.door_half() != Some(DoorHalf::Lower)
        || !upper_ok
    {
        return Err(REFUSAL);
    }
    let next_open = !lower_state.open().ok_or(REFUSAL)?;
    let facing = lower_state.facing().ok_or(REFUSAL)?;
    let hinge = lower_state.door_hinge().ok_or(REFUSAL)?;
    let next_lower = lower_state.with_open(next_open).ok_or(REFUSAL)?.id();
    let next_upper = BlockState::door(facing, DoorHalf::Upper, hinge, next_open).id();
    Ok(Some(vec![
        BlockWrite::try_new(lower, next_lower).map_err(|_| REFUSAL)?,
        BlockWrite::try_new(upper, next_upper).map_err(|_| REFUSAL)?,
    ]))
}

fn placement_commit_failure(error: RuleReject) -> CommandResult {
    match error {
        RuleReject::Wire(RejectReason::ContainerCapacity) => {
            Ok(CommandDisposition::Refused(RejectReason::ContainerCapacity))
        }
        _ => Err(ServerError::Internal {
            invariant: "placement staging",
        }),
    }
}

pub(crate) fn settle_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let Command::PlaceBlock(intent) = envelope.command() else {
        return Ok(CommandDisposition::Unowned);
    };
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "placement session",
    })?;
    let actor = ActorKey::Player(session);
    if ctx
        .read()
        .actor(actor)
        .is_none_or(|record| record.lifecycle != ActorLifecycle::Active)
    {
        return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
    }
    let owner = ServerError::Internal {
        invariant: "placement owner",
    };
    let used_stack =
        ctx.read().inventory(actor).ok_or(owner)?.slots[usize::from(intent.slot().get())].clone();
    ctx.read().environment().ok_or(owner)?;
    if ctx.source_placement_view_ready(session)? == Some(false) {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidRay));
    }
    let resolved = match resolve_place_checked(actor, &intent, &ctx.read()) {
        Ok(resolved) => resolved,
        Err(PlacementResolveFailure::Refused(reason)) => {
            return Ok(CommandDisposition::Refused(reason));
        }
        Err(PlacementResolveFailure::Trusted(_)) => {
            return Err(ServerError::Internal {
                invariant: "placement resolution",
            });
        }
    };
    let primed_tnt = resolved.primed_tnt;
    if let Err(error) = ctx.transaction().try_place(resolved) {
        return placement_commit_failure(error);
    }
    crate::rules::cooldowns::start_storage_stack_cooldown(ctx, session, &used_stack)?;
    if let Some((dimension, pos, owner)) = primed_tnt {
        crate::rules::explosions::prime_tnt(ctx, dimension, pos, false, Some(owner))?;
    }
    ctx.record_inventory_publication_dirty(session);
    ctx.emit(RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::PlaceBlockSucceeded(PlacementSuccess::new(envelope.sequence())),
    ))?;
    Ok(CommandDisposition::Settled(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }))
}

fn settle_place(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    const REFUSAL: ServerError = ServerError::InvalidInput { field: "placement" };
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    let Command::PlaceBlock(intent) = envelope.command() else {
        return Err(ServerError::InvalidInput { field: "command" });
    };
    let used_stack = ctx
        .read()
        .inventory(actor)
        .map(|inventory| inventory.slots[usize::from(intent.slot().get())].clone());
    let resolved = resolve_place(actor, &intent, &ctx.read()).map_err(|_| REFUSAL)?;
    let primed_tnt = resolved.primed_tnt;
    ctx.transaction().try_place(resolved).map_err(|_| REFUSAL)?;
    if let (ActorKey::Player(session), Some(stack)) = (actor, used_stack) {
        crate::rules::cooldowns::start_storage_stack_cooldown(ctx, session, &stack)?;
    }
    if let Some((dimension, pos, owner)) = primed_tnt {
        crate::rules::explosions::prime_tnt(ctx, dimension, pos, false, Some(owner))?;
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

fn settle_interaction(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    interaction: &AuthorityInteraction,
) -> Result<PhaseReport, ServerError> {
    if interaction.kind != InteractionKind::Door {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    if let Some(report) = survival::try_settle_survival_interaction(ctx, actor, interaction)? {
        return Ok(report);
    }
    let writes = toggle_writes(&ctx.read(), actor, interaction.look)?;
    let Some(writes) = writes else {
        return Ok(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    };
    ctx.transaction()
        .try_system(SystemRule::Support, writes)
        .map_err(|_| ServerError::InvalidInput {
            field: "interaction",
        })?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}

/// The interaction-phase entry: exactly one of a placement command or an
/// authority-owned door interaction settles; every other shape refuses
/// without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::Interaction {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    match (call.command, call.internal) {
        (Some(_), Some(_)) => Err(ServerError::InvalidInput { field: "command" }),
        (Some(envelope), None) => {
            let session = SessionKey::from_raw(envelope.session())
                .ok_or(ServerError::InvalidInput { field: "session" })?;
            settle_place(ctx, ActorKey::Player(session), &call)
        }
        (None, Some(interaction)) => {
            let interaction = *interaction;
            settle_interaction(ctx, ActorKey::Player(interaction.session), &interaction)
        }
        (None, None) => Err(ServerError::InvalidInput { field: "command" }),
    }
}

#[cfg(test)]
mod checked_placement_command_tests {
    use super::*;
    use crate::contracts::{Resource, RuleReject, ServerLimits, TickBudget};
    use crate::core::command_outcome::CommandDisposition;
    use crate::state::AuthorityState;
    use domain::{
        CommandEnvelope, CommandEnvelopeParts, LookAngles, PlacementIntent, RejectReason,
    };

    #[test]
    fn checked_placement_command_contract_example() {
        let mut state = AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap();
        let mut context = TickContext::harness(&mut state, TickBudget::full());
        let envelope = |command| {
            CommandEnvelope::try_new(CommandEnvelopeParts {
                tick: 0,
                session: 1,
                sequence: 0,
                arrival_index: 0,
                command,
            })
            .unwrap()
        };
        assert_eq!(
            settle_command(&mut context, &envelope(Command::CloseContainer)),
            Ok(CommandDisposition::Unowned)
        );
        let command = Command::PlaceBlock(
            PlacementIntent::try_new(LookAngles::try_new(0.0, 0.0).unwrap(), 0).unwrap(),
        );
        assert_eq!(
            settle_command(&mut context, &envelope(command)),
            Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady))
        );
        assert_eq!(
            placement_commit_failure(RuleReject::Wire(RejectReason::ContainerCapacity)),
            Ok(CommandDisposition::Refused(RejectReason::ContainerCapacity))
        );
        for error in [
            RuleReject::Wire(RejectReason::InvalidBlock),
            RuleReject::ResourceFull(Resource::RuleEffects),
            RuleReject::StaleObservation,
        ] {
            assert_eq!(
                placement_commit_failure(error),
                Err(ServerError::Internal {
                    invariant: "placement staging"
                })
            );
        }
        assert!(context.events().is_empty());
    }
}
