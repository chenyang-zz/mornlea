use crate::locations::BlockPos;
use crate::values::HotbarSlot;

use super::MINING_DESTROY_DELAY;
use super::table::{
    block_mining_spec, can_destroy_block, destroy_progress, destroy_speed,
    has_correct_tool_for_drops, is_creative_breakable, tool_speed,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MiningMode {
    #[default]
    Survival,
    Creative,
}

impl MiningMode {
    pub const fn is_creative(self) -> bool {
        matches!(self, Self::Creative)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MiningKey {
    pub target: BlockPos,
    pub block: u16,
    pub tool_slot: HotbarSlot,
    pub tool_item: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiningSwing {
    pub key: MiningKey,
    pub progress: f32,
    pub last_delta: f32,
    pub harvestable: bool,
    pub ticks: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MiningStepInput {
    pub active: bool,
    pub target: Option<(BlockPos, u16)>,
    pub tool_slot: HotbarSlot,
    pub tool_item: u16,
    pub on_ground: bool,
    pub eye_in_water: bool,
    pub mode: MiningMode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MiningStepOutcome {
    Idle {
        destroy_delay: u8,
    },
    InProgress(MiningSwing),
    Completed {
        swing: MiningSwing,
        next_destroy_delay: u8,
    },
}

pub fn step_mining(
    prior: Option<MiningSwing>,
    destroy_delay: u8,
    input: MiningStepInput,
) -> MiningStepOutcome {
    if !input.active {
        return MiningStepOutcome::Idle { destroy_delay: 0 };
    }
    if destroy_delay > 0 {
        return MiningStepOutcome::Idle {
            destroy_delay: destroy_delay - 1,
        };
    }
    if !can_destroy_block(input.tool_item, input.mode) {
        return MiningStepOutcome::Idle { destroy_delay: 0 };
    }
    let Some((target, block)) = input.target else {
        return MiningStepOutcome::Idle { destroy_delay: 0 };
    };
    if input.mode.is_creative() {
        if !is_creative_breakable(block) {
            return MiningStepOutcome::Idle { destroy_delay: 0 };
        }
        let swing = MiningSwing {
            key: MiningKey {
                target,
                block,
                tool_slot: input.tool_slot,
                tool_item: input.tool_item,
            },
            progress: 1.0,
            last_delta: 1.0,
            harvestable: false,
            ticks: 1,
        };
        return MiningStepOutcome::Completed {
            swing,
            next_destroy_delay: MINING_DESTROY_DELAY,
        };
    }
    let spec = block_mining_spec(block);
    if spec.hardness < 0.0 {
        return MiningStepOutcome::Idle { destroy_delay: 0 };
    }
    let harvestable = has_correct_tool_for_drops(block, input.tool_item);
    let speed = destroy_speed(
        tool_speed(block, input.tool_item),
        input.eye_in_water,
        input.on_ground,
    );
    let delta = destroy_progress(spec.hardness, harvestable, speed);
    if !delta.is_finite() || delta <= 0.0 {
        return MiningStepOutcome::Idle { destroy_delay: 0 };
    }
    let key = MiningKey {
        target,
        block,
        tool_slot: input.tool_slot,
        tool_item: input.tool_item,
    };
    let (progress, ticks) = match prior {
        Some(prev) if prev.key == key => {
            if prev.progress >= 1.0 {
                (prev.progress, prev.ticks)
            } else {
                (prev.progress + delta, prev.ticks.saturating_add(1))
            }
        }
        _ => (delta, 1),
    };
    let swing = MiningSwing {
        key,
        progress,
        last_delta: delta,
        harvestable,
        ticks,
    };
    if progress >= 1.0 {
        let next_destroy_delay = if ticks <= 1 { 0 } else { MINING_DESTROY_DELAY };
        MiningStepOutcome::Completed {
            swing,
            next_destroy_delay,
        }
    } else {
        MiningStepOutcome::InProgress(swing)
    }
}
