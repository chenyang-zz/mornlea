use domain::{
    Command, CommandEnvelope, CraftingSize, Dimension, MenuClick, MenuTarget, RejectReason,
};

use super::{MenuSession, inventory_slots_valid};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::core::contracts::{
    ActorKey, ActorLifecycle, ChunkKey, ContainerRecord, InventoryPatch, PhaseReport, RuleEffect,
    RulePhase, RuleReject, ServerError, SessionKey,
};
use crate::core::state::TickContext;
use crate::rules::{drops, player_survival};

pub fn admit_click(ctx: &mut TickContext<'_>, envelope: &CommandEnvelope) -> CommandResult {
    let Command::MenuClick(click) = envelope.command() else {
        return Ok(CommandDisposition::Unowned);
    };
    if matches!(click.target(), MenuTarget::Container(_)) {
        ctx.defer(*envelope, RulePhase::ContainerMove)?;
        return Ok(CommandDisposition::Settled(applied_report()));
    }
    settle_click(ctx, envelope, click)
}

pub fn settle_container_click(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let Command::MenuClick(click) = envelope.command() else {
        return Ok(CommandDisposition::Unowned);
    };
    if !matches!(click.target(), MenuTarget::Container(_)) {
        return Ok(CommandDisposition::Unowned);
    }
    settle_click(ctx, envelope, click)
}

fn settle_click(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    click: MenuClick,
) -> CommandResult {
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "menu click session",
    })?;
    let actor = ActorKey::Player(session);
    let (before_inventory, before_drag, stored_container) = {
        let view = ctx.read();
        let Some(dimension) = view
            .actor(actor)
            .filter(|record| record.lifecycle == ActorLifecycle::Active)
            .map(|record| record.dimension)
        else {
            return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
        };
        let Some(before_inventory) = view.inventory(actor).cloned() else {
            return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
        };
        let before_drag = view.runtime(actor).and_then(|r| r.drag);
        let stored_container = match click.target() {
            MenuTarget::Container(reference) => {
                if dimension != Dimension::OVERWORLD {
                    return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
                }
                if view.viewer(session).map(|lease| lease.reference()) != Some(reference)
                    || !view.ready_chunk(ChunkKey {
                        dimension: Dimension::OVERWORLD,
                        pos: reference.chunk(),
                    })
                {
                    return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
                }
                match view.container(reference) {
                    Some(stored) => Some(stored),
                    None => return Ok(CommandDisposition::Refused(RejectReason::InvalidInput)),
                }
            }
            MenuTarget::Workbench => {
                if before_inventory.crafting_size != CraftingSize::Workbench {
                    return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
                }
                None
            }
            MenuTarget::Inventory => None,
        };
        (before_inventory, before_drag, stored_container)
    };
    let before_slots = stored_container.as_ref().map(|c| c.slots.clone());
    let mut menu = match MenuSession::new(
        click.target(),
        before_inventory.clone(),
        before_slots,
        before_drag,
    ) {
        Ok(session) => session,
        Err(reason) => return Ok(CommandDisposition::Refused(reason)),
    };
    if let Err(reason) = menu.apply_action(click.action()) {
        return Ok(CommandDisposition::Refused(reason));
    }
    if !inventory_slots_valid(&menu.inventory) {
        return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
    }
    let inventory_changed = menu.inventory != before_inventory;
    let container_change = match (stored_container, menu.container) {
        (Some(before_record), Some(after_slots)) if after_slots != before_record.slots => {
            Some((before_record, after_slots))
        }
        _ => None,
    };
    let drag_changed = before_drag != menu.drag;
    let map_stage_err = |reject: RuleReject| match reject {
        RuleReject::StaleObservation => ServerError::Internal {
            invariant: "menu click stale observation",
        },
        _ => ServerError::Internal {
            invariant: "menu click staging",
        },
    };
    if container_change.is_none() && menu.drops.is_empty() && !drag_changed {
        if inventory_changed {
            let patch =
                InventoryPatch::try_new(actor, before_inventory, menu.inventory).map_err(|_| {
                    ServerError::Internal {
                        invariant: "menu inventory patch",
                    }
                })?;
            ctx.stage(RuleEffect::Inventory(patch))
                .map_err(map_stage_err)?;
        }
    } else {
        let drop_batches = match drops::prepare_player_drops_checked(
            ctx,
            session,
            envelope.sequence(),
            &menu.drops,
            drops::DropActorGate::RequireActive,
        ) {
            Ok(batches) => batches,
            Err(drops::PlayerDropFailure::Refused(reason)) => {
                return Ok(CommandDisposition::Refused(reason));
            }
            Err(drops::PlayerDropFailure::Trusted(_)) => {
                return Err(ServerError::Internal {
                    invariant: "menu click drop preparation",
                });
            }
        };
        let mut effects = Vec::with_capacity(
            usize::from(inventory_changed)
                + usize::from(container_change.is_some())
                + drop_batches.len()
                + usize::from(drag_changed),
        );
        if inventory_changed {
            let patch =
                InventoryPatch::try_new(actor, before_inventory, menu.inventory).map_err(|_| {
                    ServerError::Internal {
                        invariant: "menu inventory patch",
                    }
                })?;
            effects.push(RuleEffect::Inventory(patch));
        }
        if let Some((before_record, after_slots)) = container_change {
            let after_record = ContainerRecord {
                reference: before_record.reference,
                revision: before_record.revision,
                slots: after_slots,
            };
            effects.push(RuleEffect::Container {
                before: before_record,
                after: after_record,
            });
        }
        for batch in drop_batches {
            effects.push(RuleEffect::Drops(batch));
        }
        if drag_changed {
            let view = ctx.read();
            let record = view.actor(actor).ok_or(ServerError::Internal {
                invariant: "menu drag requires player actor",
            })?;
            let mut next_runtime =
                player_survival::merged_runtime(&view, record).map_err(|_| {
                    ServerError::Internal {
                        invariant: "menu drag requires player actor",
                    }
                })?;
            if next_runtime.drag != menu.drag {
                next_runtime.drag = menu.drag;
                effects.push(RuleEffect::Runtime(next_runtime));
            }
        }
        if effects.len() == 1 {
            ctx.stage(effects.pop().expect("len checked"))
                .map_err(map_stage_err)?;
        } else if !effects.is_empty() {
            ctx.stage(RuleEffect::Compound(effects))
                .map_err(map_stage_err)?;
        }
    }
    if inventory_changed {
        ctx.record_inventory_publication_dirty(session);
        if matches!(
            click.target(),
            MenuTarget::Inventory | MenuTarget::Workbench
        ) {
            ctx.record_crafting_command_publication_dirty(session);
        }
    }
    Ok(CommandDisposition::Settled(applied_report()))
}

fn applied_report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    }
}
