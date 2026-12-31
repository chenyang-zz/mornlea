use domain::mining::{
    MiningKey, MiningStepInput, MiningStepOutcome, MiningSwing, can_mine_block, step_mining,
};
use domain::{BlockPos, CompanionId, Dimension, PlayerControl, PlayerControlParts, RejectReason};

use crate::core::actor_motion::{actor_body_height, actor_eye_height, submersion_state};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, BlockObservation, CompanionAction, MiningEntry, MiningProgress,
    PhaseReport, RuleCall, RuleEffect, RulePhase, RuleReject, ServerError,
};
use crate::core::interaction::{cast_target_ray, look_direction};
use crate::core::mutation::{
    MiningResolveFailure, companion_mineable_block, resolve_companion_mine, resolve_mine_checked,
    resolve_punch_fire_target,
};
use crate::core::state::{AuthorityReadView, TickContext};

enum TargetOutcome {
    Hit(BlockObservation),
    Empty,
    Unready,
}

fn walk_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    direction: [f32; 3],
    reach: f32,
) -> TargetOutcome {
    match cast_target_ray(view, dimension, origin, direction, reach) {
        Ok(Some(hit)) => TargetOutcome::Hit(resolve_punch_fire_target(
            view,
            dimension,
            hit.observed,
            hit.face,
        )),
        Ok(None) => TargetOutcome::Empty,
        Err(_) => TargetOutcome::Unready,
    }
}

struct ActorBasis {
    dimension: Dimension,
    position: [f32; 3],
    body_height: f32,
    eye_height: f32,
    eye: [f32; 3],
    on_ground: bool,
    reach: f32,
    inventory: crate::core::contracts::InventoryRecord,
}

fn actor_basis(view: &AuthorityReadView<'_>, actor: ActorKey) -> Option<ActorBasis> {
    let record = view.actor(actor)?;
    if record.lifecycle != ActorLifecycle::Active {
        return None;
    }
    let tunables = view.environment()?.tunables;
    let position = record.motion.position().get();
    let eye_height = actor_eye_height(view, actor, tunables.eye_height());
    let body_height = actor_body_height(view, actor);
    let inventory = view.inventory(actor)?.clone();
    Some(ActorBasis {
        dimension: record.dimension,
        position,
        body_height,
        eye_height,
        eye: [position[0], position[1] + eye_height, position[2]],
        on_ground: record.motion.on_ground(),
        reach: tunables.interaction_reach(),
        inventory,
    })
}

fn idle_report(applied: usize) -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied,
        carried: 0,
        rejected: 0,
    }
}

fn clear_mining(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    prior: Option<MiningProgress>,
) -> PhaseReport {
    if prior.is_none() {
        return idle_report(0);
    }
    ctx.set_mining_in_place(actor, None);
    idle_report(1)
}

fn write_mining(
    ctx: &mut TickContext<'_>,
    record: MiningProgress,
    prior: Option<MiningProgress>,
) -> PhaseReport {
    let applied = usize::from(prior.as_ref() != Some(&record));
    if applied != 0 {
        ctx.set_mining_in_place(record.actor, Some(record));
    }
    idle_report(applied)
}

fn swing_from_prior(
    prior: Option<MiningProgress>,
    dimension: Dimension,
) -> (Option<MiningSwing>, u8) {
    let Some(progress) = prior.filter(|entry| entry.dimension == dimension) else {
        return (None, 0);
    };
    match progress.state {
        MiningEntry::Active {
            target,
            observed_block,
            tool_slot,
            tool,
            progress,
            last_delta,
            harvestable,
            ticks,
        } => (
            Some(MiningSwing {
                key: MiningKey {
                    target,
                    block: observed_block,
                    tool_slot,
                    tool_item: tool.item,
                },
                progress,
                last_delta,
                harvestable,
                ticks,
            }),
            0,
        ),
        MiningEntry::Cooldown { remaining } => (None, remaining),
    }
}

fn active_record(
    actor: ActorKey,
    dimension: Dimension,
    tick: u64,
    tool: storage::ItemStack,
    swing: MiningSwing,
) -> MiningProgress {
    MiningProgress {
        actor,
        dimension,
        state: MiningEntry::Active {
            target: swing.key.target,
            observed_block: swing.key.block,
            tool_slot: swing.key.tool_slot,
            tool,
            progress: swing.progress,
            last_delta: swing.last_delta,
            harvestable: swing.harvestable,
            ticks: swing.ticks,
        },
        last_tick: tick,
    }
}

fn cooldown_record(
    actor: ActorKey,
    dimension: Dimension,
    tick: u64,
    remaining: u8,
) -> MiningProgress {
    MiningProgress {
        actor,
        dimension,
        state: MiningEntry::Cooldown { remaining },
        last_tick: tick,
    }
}

fn run_human(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    control: PlayerControl,
    bow_drawn: bool,
) -> Result<PhaseReport, ServerError> {
    if bow_drawn || !control.actions().primary {
        let prior = ctx.read().mining(actor).cloned();
        return Ok(clear_mining(ctx, actor, prior));
    }
    let view = ctx.read();
    let prior = view.mining(actor).cloned();
    let Some(basis) = actor_basis(&view, actor) else {
        return Ok(clear_mining(ctx, actor, prior));
    };
    let tick = view.tick();
    let (prior_swing, delay) = swing_from_prior(prior.clone(), basis.dimension);
    if delay > 0 {
        let remaining = delay - 1;
        return if remaining > 0 {
            Ok(write_mining(
                ctx,
                cooldown_record(actor, basis.dimension, tick, remaining),
                prior,
            ))
        } else {
            Ok(clear_mining(ctx, actor, prior))
        };
    }
    let control = if ctx.owns_command_prefix() {
        let look = view
            .actor(actor)
            .ok_or(ServerError::Internal {
                invariant: "human mining basis",
            })?
            .look;
        PlayerControl::new(PlayerControlParts {
            movement: control.movement(),
            look,
            actions: control.actions(),
        })
    } else {
        control
    };
    let look = control.look();
    let observed = match walk_target(
        &view,
        basis.dimension,
        basis.eye,
        look_direction(look.yaw(), look.pitch()),
        basis.reach,
    ) {
        TargetOutcome::Hit(observed) => observed,
        TargetOutcome::Empty | TargetOutcome::Unready => {
            return Ok(clear_mining(ctx, actor, prior));
        }
    };
    let mode = view.mining_mode(actor);
    let slot = basis.inventory.selected;
    let stack = basis.inventory.slots[usize::from(slot.get())].clone();
    if !can_mine_block(observed.block, stack.item, mode) {
        return Ok(clear_mining(ctx, actor, prior));
    }
    let eye_in_water = submersion_state(
        &view,
        basis.dimension,
        basis.position,
        basis.body_height,
        basis.eye_height,
    )?
    .eye_in_water;
    match step_mining(
        prior_swing,
        0,
        MiningStepInput {
            active: true,
            target: Some((observed.pos, observed.block)),
            tool_slot: slot,
            tool_item: stack.item,
            on_ground: basis.on_ground,
            eye_in_water,
            mode,
        },
    ) {
        MiningStepOutcome::Idle { .. } => Ok(clear_mining(ctx, actor, prior)),
        MiningStepOutcome::InProgress(swing) => Ok(write_mining(
            ctx,
            active_record(actor, basis.dimension, tick, stack, swing),
            prior,
        )),
        MiningStepOutcome::Completed {
            next_destroy_delay, ..
        } => {
            let resolved = match resolve_mine_checked(actor, &control, &ctx.read()) {
                Ok(Some(resolved)) => resolved,
                Ok(None) => return Ok(clear_mining(ctx, actor, prior)),
                Err(MiningResolveFailure::Refused(reason)) => {
                    return completion_refusal(ctx, actor, prior, reason);
                }
                Err(MiningResolveFailure::Trusted(_)) => {
                    return Err(ServerError::Internal {
                        invariant: "mining resolution",
                    });
                }
            };
            if !mode.is_creative() {
                ctx.check_charge_capacity()?;
            }
            match ctx.transaction().try_mine(resolved) {
                Ok(_) => {
                    if next_destroy_delay > 0 {
                        ctx.set_mining_in_place(
                            actor,
                            Some(cooldown_record(
                                actor,
                                basis.dimension,
                                tick,
                                next_destroy_delay,
                            )),
                        );
                    } else {
                        ctx.set_mining_in_place(actor, None);
                    }
                    if !mode.is_creative() {
                        ctx.note_charge(actor, crate::core::state::ActionKind::Mining)?;
                    }
                    Ok(idle_report(1))
                }
                Err(RuleReject::Wire(RejectReason::DropCapacity)) => {
                    completion_refusal(ctx, actor, prior, RejectReason::DropCapacity)
                }
                Err(_) => Err(ServerError::Internal {
                    invariant: "mining staging",
                }),
            }
        }
    }
}

fn completion_refusal(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    prior: Option<MiningProgress>,
    reason: RejectReason,
) -> Result<PhaseReport, ServerError> {
    let mut report = clear_mining(ctx, actor, prior);
    if !ctx.owns_command_prefix() {
        return Err(ServerError::InvalidInput { field: "mining" });
    }
    let ActorKey::Player(session) = actor else {
        return Err(ServerError::Internal {
            invariant: "held mining rejection owner",
        });
    };
    ctx.record_held_mining_rejection(session, reason)?;
    report.rejected = 1;
    Ok(report)
}

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::MiningStep {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    if call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let actor = call
        .actor
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    match actor {
        ActorKey::Player(session) => {
            if ctx.mining_suppressed(actor) {
                let prior = ctx.read().mining(actor).cloned();
                return Ok(clear_mining(ctx, actor, prior));
            }
            let view = ctx.read();
            if ctx.owns_command_prefix()
                && view
                    .actor(actor)
                    .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
                && (view.runtime(actor).is_none()
                    || view.inventory(actor).is_none()
                    || view.environment().is_none())
            {
                return Err(ServerError::Internal {
                    invariant: "human mining basis",
                });
            }
            if view
                .runtime(actor)
                .is_none_or(|runtime| runtime.reset || !runtime.has_view)
                || view.viewer(session).is_some()
                || view.inventory(actor).is_some_and(|inventory| {
                    matches!(
                        inventory.slots[usize::from(inventory.selected.get())].item,
                        domain::items::ITEM_BOW | domain::items::ITEM_BROKEN_BOW
                    )
                })
            {
                let prior = view.mining(actor).cloned();
                return Ok(clear_mining(ctx, actor, prior));
            }
            let held = view.runtime(actor).and_then(|record| record.controls);
            let bow_drawn = view.runtime(actor).is_some_and(|record| {
                record.bow.is_some() || crate::rules::shield::is_raising_shield(record)
            });
            let Some(control) = held else {
                let prior = ctx.read().mining(actor).cloned();
                return Ok(clear_mining(ctx, actor, prior));
            };
            run_human(ctx, actor, control, bow_drawn)
        }
        ActorKey::Companion(id) => run_companion(ctx, actor, id),
        ActorKey::Hostile(_) | ActorKey::Passive(_) => {
            Err(ServerError::InvalidInput { field: "actor" })
        }
    }
}

mod companion;
use self::companion::run_companion;
