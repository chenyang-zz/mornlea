use domain::items::{ITEM_NONE, ITEM_SHIELD, SHIELD_RAISE_DELAY_TICKS};
use domain::{HotbarSlot, SurvivalState, SurvivalStateParts};
use storage::ItemStack;

use crate::core::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, EatingProgress, InventoryPatch,
    InventoryRecord, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError, SessionKey,
};
use crate::core::state::TickContext;
use crate::rules::player_survival::{ConsumeOutcome, FoodData, consume_spec};
use crate::rules::shield;

fn step_report(applied: bool) -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: usize::from(applied),
        carried: 0,
        rejected: 0,
    }
}

/// The eating-phase entry: exactly one player actor settles per call; every
/// other shape refuses without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::Eating {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    if call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let actor = call
        .actor
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    let ActorKey::Player(session) = actor else {
        return Err(ServerError::InvalidInput { field: "actor" });
    };
    settle_actor(ctx, actor, session)
}

fn settle_actor(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    session: SessionKey,
) -> Result<PhaseReport, ServerError> {
    let view = ctx.read();
    let Some(runtime) = view.runtime(actor).cloned() else {
        return Ok(step_report(false));
    };
    let held = runtime
        .controls
        .is_some_and(|control| control.actions().eating);
    let suspended = view.viewer(session).is_some() || !runtime.has_view;
    let basis = if held && !runtime.reset && !suspended {
        match (view.actor(actor), view.inventory(actor)) {
            (Some(record), Some(inventory)) if record.lifecycle == ActorLifecycle::Active => {
                Some((record.clone(), inventory.clone()))
            }
            _ => None,
        }
    } else {
        None
    };
    let Some((record, inventory)) = basis else {
        return stage_progress(ctx, runtime, None);
    };
    let slot = inventory.selected;
    let stack = inventory.slots[usize::from(slot.get())].clone();
    if crate::rules::cooldowns::is_storage_stack_on_cooldown(&view, actor, &stack) {
        return stage_progress(ctx, runtime, None);
    }
    if stack.item == ITEM_SHIELD {
        if !shield::is_intact_shield(&stack) {
            return stage_progress(ctx, runtime, None);
        }
        let ticks = match runtime.eating {
            Some(progress)
                if progress.slot == slot && progress.item == ITEM_SHIELD && progress.ticks != 0 =>
            {
                progress
                    .ticks
                    .saturating_add(1)
                    .min(u16::from(SHIELD_RAISE_DELAY_TICKS))
            }
            _ => 1,
        };
        return stage_progress(
            ctx,
            runtime,
            Some(EatingProgress {
                slot,
                item: ITEM_SHIELD,
                ticks,
            }),
        );
    }
    let Some(spec) = consume_spec(stack.item) else {
        return stage_progress(ctx, runtime, None);
    };
    let hunger = record.survival.hunger();
    let food = FoodData {
        food: hunger,
        saturation: runtime.saturation,
        exhaustion: runtime.exhaustion,
        timer: runtime.food_timer,
    };
    if !food.needs_food() && !spec.can_always_use {
        return stage_progress(ctx, runtime, None);
    }
    let eating_ticks = view
        .environment()
        .ok_or(ServerError::Internal {
            invariant: "eating snapshot",
        })?
        .tunables
        .eating_ticks()
        .max(1);
    let ticks = match runtime.eating {
        Some(progress)
            if progress.slot == slot && progress.item == stack.item && progress.ticks != 0 =>
        {
            progress.ticks.saturating_add(1)
        }
        _ => 1,
    };
    if ticks < eating_ticks {
        return stage_progress(
            ctx,
            runtime,
            Some(EatingProgress {
                slot,
                item: stack.item,
                ticks,
            }),
        );
    }
    settle_completion(
        ctx,
        CompletionRequest {
            runtime,
            record,
            inventory,
            slot,
            stack,
            hunger,
            remainder: spec.remainder,
            outcome: spec.outcome,
        },
    )
}

fn stage_progress(
    ctx: &mut TickContext<'_>,
    mut runtime: ActorRuntime,
    eating: Option<EatingProgress>,
) -> Result<PhaseReport, ServerError> {
    const STAGE: ServerError = ServerError::InvalidInput { field: "eating" };
    if runtime.eating == eating {
        return Ok(step_report(false));
    }
    runtime.eating = eating;
    ctx.stage(RuleEffect::Runtime(runtime)).map_err(|_| STAGE)?;
    Ok(step_report(true))
}

struct CompletionRequest {
    runtime: ActorRuntime,
    record: ActorRecord,
    inventory: InventoryRecord,
    slot: HotbarSlot,
    stack: ItemStack,
    hunger: u8,
    remainder: Option<u16>,
    outcome: ConsumeOutcome,
}

fn settle_completion(
    ctx: &mut TickContext<'_>,
    request: CompletionRequest,
) -> Result<PhaseReport, ServerError> {
    let CompletionRequest {
        mut runtime,
        record,
        inventory,
        slot,
        stack,
        hunger,
        remainder,
        outcome,
    } = request;
    const STAGE: ServerError = ServerError::InvalidInput { field: "eating" };
    let index = usize::from(slot.get());
    if stack.item == ITEM_NONE || stack.count == 0 {
        return stage_progress(ctx, runtime, None);
    }
    let mut after = inventory.clone();
    let replacement = if let Some(remainder_item) = remainder {
        ItemStack::with_components(remainder_item, 1, 0, stack.components.clone())
    } else {
        let mut consumed = stack.clone();
        consumed.count -= 1;
        if consumed.count == 0 {
            ItemStack::EMPTY
        } else {
            consumed
        }
    };
    after.slots[index] = replacement;
    let ActorKey::Player(session) = record.key else {
        return Err(ServerError::Internal {
            invariant: "eating player identity",
        });
    };
    let settled = match outcome {
        ConsumeOutcome::Food {
            nutrition,
            saturation,
        } => {
            let mut food = FoodData {
                food: hunger,
                saturation: runtime.saturation,
                exhaustion: runtime.exhaustion,
                timer: runtime.food_timer,
            };
            food.eat_properties(nutrition, saturation);
            let survival = SurvivalState::try_new(SurvivalStateParts {
                health: record.survival.health(),
                hunger: food.food,
                oxygen: record.survival.oxygen(),
                saturation_zero: food.saturation == 0.0,
                armor_points: record.survival.armor_points(),
                attack_ticker: record.survival.attack_ticker(),
                freeze_ticks: record.survival.freeze_ticks(),
            })
            .map_err(|_| STAGE)?;
            let ActorBody::Player(mut save) = record.body.clone() else {
                return Err(ServerError::Internal {
                    invariant: "eating settlement body",
                });
            };
            save.hunger = food.food;
            save.saturation = food.saturation;
            runtime.saturation = food.saturation;
            Some(
                ActorRecord::try_new(
                    record.key,
                    record.lifecycle,
                    record.dimension,
                    record.motion,
                    record.look,
                    survival,
                    ActorBody::Player(save),
                )
                .map_err(|_| STAGE)?,
            )
        }
        // Status effects runtime is not yet implemented; milk clears no food stats.
        ConsumeOutcome::MilkBucket => None,
    };
    runtime.eating = None;
    let started = crate::rules::cooldowns::apply_stack_cooldown_to_runtime(&mut runtime, &stack)?;
    let patch = InventoryPatch::try_new(record.key, inventory, after).map_err(|_| STAGE)?;
    let mut effects = Vec::with_capacity(3);
    effects.push(RuleEffect::Inventory(patch));
    if let Some(actor_record) = settled {
        effects.push(RuleEffect::Actor(actor_record));
    }
    effects.push(RuleEffect::Runtime(runtime));
    ctx.stage(RuleEffect::Compound(effects))
        .map_err(|_| STAGE)?;
    if let Some((group, duration_ticks)) = started {
        crate::rules::cooldowns::emit_cooldown(ctx, session, group, duration_ticks)?;
    }
    ctx.record_inventory_publication_dirty(session);
    Ok(step_report(true))
}
