use std::collections::BTreeSet;

use domain::blocks::{BlockId, state_of};
use domain::items::{ITEM_COAL, ITEM_NONE, MAX_STACK_COUNT};
use domain::{ContainerRef, Dimension};
use storage::{FurnaceSlot, ItemStack};

use crate::core::contracts::{
    BlockWrite, ChunkKey, ContainerRecord, ContainerSlots, PhaseReport, RuleCall, RuleEffect,
    RulePhase, ServerError, SystemRule,
};
use crate::core::state::TickContext;

pub fn run(_ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::FurnaceStep
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    Ok(PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    })
}

pub fn advance_active(
    ctx: &mut TickContext<'_>,
    active_keys: &[ChunkKey],
) -> Result<PhaseReport, ServerError> {
    ctx.advance_furnaces_in_place(active_keys, step_furnace_slot)
}

pub fn advance(
    ctx: &mut TickContext<'_>,
    interest: &[ContainerRef],
) -> Result<PhaseReport, ServerError> {
    let ordered: BTreeSet<ContainerRef> = interest.iter().copied().collect();
    let view = ctx.read();
    let mut present: Vec<ContainerRecord> = Vec::with_capacity(ordered.len());
    for reference in &ordered {
        let Some(record) = view.container(*reference) else {
            continue;
        };
        match &record.slots {
            ContainerSlots::Furnace { .. } => present.push(record),
            ContainerSlots::Chest(_) => {
                return Err(ServerError::InvalidInput { field: "interest" });
            }
        }
    }
    if present.is_empty() {
        return Ok(PhaseReport {
            examined: ordered.len(),
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    let tunables = view
        .environment()
        .ok_or(ServerError::Internal {
            invariant: "furnace snapshot",
        })?
        .tunables;
    let coal_burn_ticks = tunables.furnace_burn_ticks().max(1);
    let smelt_ticks = tunables.furnace_smelt_ticks().max(1);
    let mut applied = 0usize;
    for before in present {
        if let Some(after) = advance_furnace(&before, coal_burn_ticks, smelt_ticks)? {
            let should_be_lit =
                matches!(after.slots, ContainerSlots::Furnace { fuel, .. } if fuel > 0);
            let reference = before.reference;
            ctx.stage(RuleEffect::Container { before, after })
                .map_err(|_| ServerError::InvalidInput { field: "furnace" })?;
            if let Some(pos) = ctx.read().container_position(reference)
                && let Some(obs) = ctx.read().observation(Dimension::OVERWORLD, pos)
                && let Some(state) = state_of(obs.block)
                && state.block() == BlockId::Furnace
                && state.lit() != Some(should_be_lit)
            {
                let next_block = state.with_lit(should_be_lit).expect("furnace state").id();
                ctx.transaction()
                    .try_system(
                        SystemRule::Support,
                        vec![BlockWrite::try_new(obs, next_block).expect("registered furnace")],
                    )
                    .map_err(|_| ServerError::InvalidInput { field: "furnace" })?;
            }
            applied += 1;
        }
    }
    Ok(PhaseReport {
        examined: ordered.len(),
        applied,
        carried: 0,
        rejected: 0,
    })
}

pub(crate) fn step_furnace_slot(
    slot: &mut FurnaceSlot,
    coal_burn_ticks: u16,
    smelt_ticks: u8,
) -> bool {
    let before = *slot;
    let was_lit = slot.burn_ticks > 0;
    if was_lit {
        slot.burn_ticks -= 1;
    }
    let product = if slot.input.count > 0 {
        domain::smelting_output(slot.input.item)
    } else {
        None
    };
    let can_burn = product.is_some_and(|out| {
        slot.output.item == ITEM_NONE
            || (slot.output.item == out && slot.output.count < MAX_STACK_COUNT)
    });
    if slot.burn_ticks > 0 || (slot.fuel.count > 0 && slot.input.count > 0) {
        if slot.burn_ticks == 0 && can_burn {
            let duration = if slot.fuel.item == ITEM_COAL {
                Some(coal_burn_ticks.max(1))
            } else {
                domain::fuel_burn_ticks(slot.fuel.item)
            };
            if let Some(dur) = duration
                && slot.fuel.count > 0
            {
                slot.fuel.count -= 1;
                if slot.fuel.count == 0 {
                    slot.fuel = ItemStack::default();
                }
                slot.burn_ticks = dur;
                slot.burn_total = dur;
            }
        }
        if slot.burn_ticks > 0 && can_burn {
            slot.progress_ticks = slot.progress_ticks.saturating_add(1);
            if slot.progress_ticks >= smelt_ticks.max(1) {
                slot.progress_ticks = 0;
                slot.input.count -= 1;
                if slot.input.count == 0 {
                    slot.input = ItemStack::default();
                }
                let out = product.expect("can_burn guarantees smelting product");
                if slot.output.item == ITEM_NONE {
                    slot.output = ItemStack {
                        item: out,
                        count: 1,
                        durability: 0,
                    };
                } else {
                    slot.output.count += 1;
                }
            }
        } else {
            slot.progress_ticks = 0;
        }
    } else if slot.burn_ticks == 0 && slot.progress_ticks > 0 {
        slot.progress_ticks = slot.progress_ticks.saturating_sub(2);
    }
    if slot.burn_ticks == 0 {
        slot.burn_total = 0;
    }
    *slot != before
}

fn advance_furnace(
    record: &ContainerRecord,
    coal_burn_ticks: u16,
    smelt_ticks: u8,
) -> Result<Option<ContainerRecord>, ServerError> {
    let ContainerSlots::Furnace {
        slots,
        fuel,
        burn_total,
        progress,
    } = &record.slots
    else {
        return Err(ServerError::InvalidInput { field: "interest" });
    };
    let mut slot = FurnaceSlot {
        generation: record.reference.generation(),
        active: true,
        block_index: 0,
        input: slots[0],
        fuel: slots[1],
        output: slots[2],
        burn_ticks: u16::try_from(*fuel)
            .map_err(|_| ServerError::InvalidInput { field: "fuel" })?,
        burn_total: u16::try_from(*burn_total).map_err(|_| ServerError::InvalidInput {
            field: "burn_total",
        })?,
        progress_ticks: u8::try_from(*progress)
            .map_err(|_| ServerError::InvalidInput { field: "progress" })?,
    };
    if !step_furnace_slot(&mut slot, coal_burn_ticks, smelt_ticks) {
        return Ok(None);
    }
    Ok(Some(ContainerRecord {
        reference: record.reference,
        revision: record.revision,
        slots: ContainerSlots::Furnace {
            slots: [slot.input, slot.fuel, slot.output],
            fuel: u32::from(slot.burn_ticks),
            burn_total: u32::from(slot.burn_total),
            progress: u32::from(slot.progress_ticks),
        },
    }))
}
