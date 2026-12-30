use domain::blocks::{AIR, BlockId, DIRT, FERN, SHORT_GRASS, block_id};
use domain::items::{ITEM_CACTUS, ITEM_DOOR, ITEM_REDSTONE_TORCH, ITEM_SOUL_TORCH, ITEM_TORCH};
use domain::mining::{
    is_cactus, is_crop, is_farmland, is_flower, is_mushroom, is_sapling, is_snow_layer,
    is_sugar_cane,
};
use domain::{BlockPos, Dimension, FiniteVec3};
use storage::ItemStack;
use world::{SupportFace, SupportType};

use crate::core::{
    contracts::{
        BlockObservation, BlockWrite, DropBatch, DropSource, EnvironmentState, PhaseReport,
        RuleCall, RulePhase, ServerError, SystemRule,
    },
    state::TickContext,
};

mod arch;
mod dripstone;
mod fire;
mod queue;
mod survival;
#[cfg(test)]
use queue::SMALL_QUEUE_LINEAR_LIMIT;
pub(crate) use queue::SupportQueue;
use queue::SupportWork;

mod states;
use states::{
    SugarCaneWaterState, bed_counterpart, is_door_lower, is_door_upper, is_double_plant_lower,
    is_double_plant_upper,
};

const MAX_SUPPORT_STEPS: usize = 4096;
const HORIZONTAL_OFFSETS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn offset(pos: BlockPos, dx: i32, dy: i32, dz: i32) -> Option<BlockPos> {
    let x = pos.x().checked_add(dx)?;
    let y = pos.y().checked_add(dy)?;
    let z = pos.z().checked_add(dz)?;
    (-64..320).contains(&y).then(|| BlockPos::new(x, y, z))
}

fn single_stack(item: u16) -> Vec<ItemStack> {
    vec![ItemStack {
        item,
        count: 1,
        durability: 0,
    }]
}

fn torch_drop_item(block: u16) -> Option<u16> {
    match block_id(block)? {
        BlockId::Torch => Some(ITEM_TORCH),
        BlockId::RedstoneTorch => Some(ITEM_REDSTONE_TORCH),
        BlockId::SoulTorch => Some(ITEM_SOUL_TORCH),
        _ => None,
    }
}

struct SupportSweep<'a, 'b> {
    ctx: &'a mut TickContext<'b>,
    env: &'a EnvironmentState,
    pending: SupportQueue,
    report: PhaseReport,
}

impl<'a, 'b> SupportSweep<'a, 'b> {
    fn new(ctx: &'a mut TickContext<'b>, env: &'a EnvironmentState, pending: SupportQueue) -> Self {
        Self {
            ctx,
            env,
            pending,
            report: PhaseReport {
                examined: 0,
                applied: 0,
                carried: 0,
                rejected: 0,
            },
        }
    }

    fn enqueue(&mut self, dim: Dimension, pos: BlockPos) {
        self.pending.push(dim, pos);
    }

    fn drop_batch(&self, target: BlockObservation, stacks: Vec<ItemStack>) -> DropBatch {
        DropBatch {
            source: DropSource::System {
                rule: SystemRule::Support,
                tick: self.ctx.read().tick(),
                target: target.pos,
            },
            dimension: target.key.dimension,
            origin: FiniteVec3::try_new([
                target.pos.x() as f32 + 0.5,
                target.pos.y() as f32 + 0.5,
                target.pos.z() as f32 + 0.5,
            ])
            .expect("finite cell center"),
            stacks,
            pickup_delay: self.env.tunables.drop_pickup_delay_ticks(),
        }
    }

    fn write_batch(
        &mut self,
        writes: Vec<BlockWrite>,
        drop: Option<(BlockObservation, Vec<ItemStack>)>,
    ) -> bool {
        let result = if let Some((anchor, stacks)) = drop {
            let batch = self.drop_batch(anchor, stacks);
            self.ctx
                .transaction()
                .try_system_with_drops(SystemRule::Support, writes, batch)
        } else {
            self.ctx
                .transaction()
                .try_system(SystemRule::Support, writes)
        };
        match result {
            Ok(outcome) => {
                self.report.applied += outcome.changed.len();
                true
            }
            Err(_) => {
                self.report.rejected += 1;
                false
            }
        }
    }

    fn write_block(
        &mut self,
        observed: BlockObservation,
        replacement: u16,
        stacks: Option<Vec<ItemStack>>,
    ) -> bool {
        let write = BlockWrite::try_new(observed, replacement).expect("registered replacement");
        self.write_batch(vec![write], stacks.map(|s| (observed, s)))
    }

    fn settle_below(&mut self, dim: Dimension, pos: BlockPos, cur_block: u16) {
        let Some(below_pos) = offset(pos, 0, -1, 0) else {
            return;
        };
        let Some(below_block) = self.ctx.read().block(dim, below_pos) else {
            return;
        };
        if is_farmland(below_block) && !world::farmland_survives_under(cur_block) {
            if let Some(below_obs) = self.ctx.read().observation(dim, below_pos)
                && self.write_block(below_obs, DIRT, None)
            {
                self.enqueue(dim, below_pos);
            }
        } else if is_door_lower(below_block)
            && !is_door_upper(cur_block)
            && let Some(below_obs) = self.ctx.read().observation(dim, below_pos)
            && self.write_block(below_obs, AIR, Some(single_stack(ITEM_DOOR)))
        {
            self.enqueue(dim, below_pos);
        } else if let Some(plant) = is_double_plant_lower(below_block)
            && is_double_plant_upper(cur_block) != Some(plant)
            && let Some(below_obs) = self.ctx.read().observation(dim, below_pos)
            && self.write_block(below_obs, AIR, None)
        {
            self.enqueue(dim, below_pos);
        }
    }

    fn clear_plant_above(&mut self, dim: Dimension, above_pos: BlockPos, block: u16) -> bool {
        let Some(above_obs) = self.ctx.read().observation(dim, above_pos) else {
            return false;
        };
        let stacks = crate::rules::crops::environment_plant_outputs(
            self.env.seed,
            self.ctx.read().tick(),
            dim,
            above_pos,
            block,
        );
        self.write_block(above_obs, AIR, stacks)
    }

    fn settle_above(&mut self, dim: Dimension, pos: BlockPos, cur_block: u16) {
        let Some(above_pos) = offset(pos, 0, 1, 0) else {
            return;
        };
        let Some(above_block) = self.ctx.read().block(dim, above_pos) else {
            return;
        };
        let mut cleared_above = false;
        match above_block {
            SHORT_GRASS if !world::supports_short_grass(cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            FERN if !world::supports_ground_flora(cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            block if is_snow_layer(block) && world::snow_support(cur_block).is_none() => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            block
                if (is_sapling(block) && !world::supports_sapling(cur_block))
                    || (is_flower(block) && !world::supports_ground_flora(cur_block))
                    || (is_crop(block) && !world::supports_crop(cur_block))
                    || (is_cactus(block) && !world::supports_cactus_base(cur_block))
                    || (is_mushroom(block) && !world::supports_mushroom(cur_block))
                    || (is_sugar_cane(block)
                        && !is_sugar_cane(cur_block)
                        && (!world::supports_sugar_cane_base(cur_block)
                            || matches!(
                                self.observe_sugar_cane_water(dim, pos),
                                SugarCaneWaterState::Dry
                            ))) =>
            {
                cleared_above = self.clear_plant_above(dim, above_pos, block);
            }
            block
                if is_double_plant_lower(block).is_some()
                    && !world::supports_ground_flora(cur_block) =>
            {
                let plant = is_double_plant_lower(block).expect("checked lower double plant");
                let Some(above_obs) = self.ctx.read().observation(dim, above_pos) else {
                    return;
                };
                let mut writes = vec![BlockWrite::try_new(above_obs, AIR).expect("air")];
                let mut cleared = vec![above_pos];
                if let Some(upper_pos) = offset(above_pos, 0, 1, 0)
                    && let Some(upper_obs) = self.ctx.read().observation(dim, upper_pos)
                    && is_double_plant_upper(upper_obs.block) == Some(plant)
                {
                    writes.push(BlockWrite::try_new(upper_obs, AIR).expect("air"));
                    cleared.push(upper_pos);
                }
                if self.write_batch(writes, None) {
                    for cleared_pos in cleared {
                        self.enqueue(dim, cleared_pos);
                    }
                }
            }
            block
                if let Some(plant) = is_double_plant_upper(block)
                    && is_double_plant_lower(cur_block) != Some(plant) =>
            {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            block
                if is_door_lower(block)
                    && !world::is_face_sturdy(cur_block, SupportFace::Up, SupportType::Full) =>
            {
                let Some(above_obs) = self.ctx.read().observation(dim, above_pos) else {
                    return;
                };
                let mut writes = vec![BlockWrite::try_new(above_obs, AIR).expect("air")];
                let mut cleared = vec![above_pos];
                if let Some(upper_pos) = offset(above_pos, 0, 1, 0)
                    && let Some(upper_obs) = self.ctx.read().observation(dim, upper_pos)
                    && is_door_upper(upper_obs.block)
                {
                    writes.push(BlockWrite::try_new(upper_obs, AIR).expect("air"));
                    cleared.push(upper_pos);
                }
                if self.write_batch(writes, Some((above_obs, single_stack(ITEM_DOOR)))) {
                    for cleared_pos in cleared {
                        self.enqueue(dim, cleared_pos);
                    }
                }
            }
            block if is_door_upper(block) && !is_door_lower(cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            block
                if world::torch_attachment(block)
                    .is_some_and(|att| att.support_offset == (0, -1, 0))
                    && !world::is_face_sturdy(cur_block, SupportFace::Up, SupportType::Center) =>
            {
                if let Some(item) = torch_drop_item(block)
                    && let Some(above_obs) = self.ctx.read().observation(dim, above_pos)
                {
                    cleared_above = self.write_block(above_obs, AIR, Some(single_stack(item)));
                }
            }
            _ => {}
        }
        if cleared_above {
            self.enqueue(dim, above_pos);
        }
    }

    fn settle_horizontal(&mut self, dim: Dimension, pos: BlockPos, cur_block: u16) {
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let Some(neighbor_pos) = offset(pos, dx, 0, dz) else {
                continue;
            };
            let Some(neighbor_block) = self.ctx.read().block(dim, neighbor_pos) else {
                continue;
            };
            if let Some(attachment) = world::torch_attachment(neighbor_block) {
                let (adx, ady, adz) = attachment.support_offset;
                if offset(neighbor_pos, adx, ady, adz) == Some(pos)
                    && !world::is_face_sturdy(
                        cur_block,
                        attachment.required_support_face,
                        attachment.support_type,
                    )
                    && let Some(item) = torch_drop_item(neighbor_block)
                    && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                    && self.write_block(neighbor_obs, AIR, Some(single_stack(item)))
                {
                    self.enqueue(dim, neighbor_pos);
                }
            } else if let Some((counterpart_pos, expected_block)) =
                bed_counterpart(neighbor_pos, neighbor_block)
                && counterpart_pos == pos
                && cur_block != expected_block
                && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                && self.write_block(neighbor_obs, AIR, None)
            {
                self.enqueue(dim, neighbor_pos);
            } else if is_cactus(neighbor_block) && world::blocks_cactus_neighbor(cur_block) {
                if let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                    && self.write_block(neighbor_obs, AIR, Some(single_stack(ITEM_CACTUS)))
                {
                    self.enqueue(dim, neighbor_pos);
                }
            } else {
                self.settle_chest_unpair(dim, pos, cur_block, neighbor_pos, neighbor_block);
            }
            self.settle_sugar_cane_water_loss(dim, cur_block, neighbor_pos, neighbor_block);
        }
    }

    fn settle_door_upper_torches(&mut self, dim: Dimension, pos: BlockPos) {
        let Some(above_pos) = offset(pos, 0, 1, 0) else {
            return;
        };
        let Some(upper_block) = self.ctx.read().block(dim, above_pos) else {
            return;
        };
        if !is_door_upper(upper_block) {
            return;
        }
        for (dx, dz) in HORIZONTAL_OFFSETS {
            let Some(neighbor_pos) = offset(above_pos, dx, 0, dz) else {
                continue;
            };
            let Some(neighbor_block) = self.ctx.read().block(dim, neighbor_pos) else {
                continue;
            };
            if let Some(attachment) = world::torch_attachment(neighbor_block)
                && offset(
                    neighbor_pos,
                    attachment.support_offset.0,
                    attachment.support_offset.1,
                    attachment.support_offset.2,
                ) == Some(above_pos)
                && !world::is_face_sturdy(
                    upper_block,
                    attachment.required_support_face,
                    attachment.support_type,
                )
                && let Some(item) = torch_drop_item(neighbor_block)
                && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                && self.write_block(neighbor_obs, AIR, Some(single_stack(item)))
            {
                self.enqueue(dim, neighbor_pos);
            }
        }
    }

    fn run(mut self) -> (PhaseReport, SupportQueue) {
        while self.report.examined < MAX_SUPPORT_STEPS {
            let Some(work) = self.pending.pop() else {
                break;
            };
            self.report.examined += 1;
            match work {
                SupportWork::Changed(dim, pos) => {
                    let Some(cur_block) = self.ctx.read().block(dim, pos) else {
                        continue;
                    };
                    self.settle_below(dim, pos, cur_block);
                    self.settle_above(dim, pos, cur_block);
                    self.settle_horizontal(dim, pos, cur_block);
                    if is_door_lower(cur_block) {
                        self.settle_door_upper_torches(dim, pos);
                    }
                    self.settle_leaf(dim, pos);
                    self.settle_leaves_neighbors(dim, pos);
                    self.settle_arch_cell_and_neighbors(dim, pos, cur_block);
                    self.settle_dripstone_cell_and_neighbors(dim, pos);
                    self.settle_survival_cell_and_neighbors(dim, pos, cur_block);
                    self.settle_fire_cell_and_neighbors(dim, pos);
                }
                SupportWork::Leaf(dim, pos) => {
                    self.settle_leaf(dim, pos);
                }
            }
        }
        self.report.carried = self.pending.len();
        (self.report, self.pending)
    }
}

/// Settles unsupported blocks and paired-block integrity after earlier writers.
/// Propagates in bounded deterministic FIFO order from carried and changed cells.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if call.phase != RulePhase::Support
        || call.actor.is_some()
        || call.command.is_some()
        || call.internal.is_some()
    {
        return Err(ServerError::InvalidInput { field: "support" });
    }
    if ctx.read().environment().is_none() {
        return Err(ServerError::InvalidInput {
            field: "environment",
        });
    }
    if !ctx.has_pending_support_work() {
        return Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        });
    }
    let env = ctx
        .read()
        .environment()
        .cloned()
        .expect("environment validated above");
    let mut pending = ctx.take_support_queue();
    for (dim, pos) in ctx.changed_block_coords() {
        pending.push(dim, pos);
    }
    let (report, pending) = SupportSweep::new(ctx, &env, pending).run();
    ctx.restore_support_queue(pending);
    Ok(report)
}

#[cfg(test)]
mod tests;
