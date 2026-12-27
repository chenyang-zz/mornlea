use std::collections::{BTreeSet, VecDeque};

use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BED_HEAD_EAST, BED_HEAD_SOUTH, DIRT, DOOR_LOWER_FIRST, DOOR_LOWER_LAST,
    DOOR_UPPER, SAPLING, SHORT_GRASS, TORCH_STANDING,
};
use domain::items::{ITEM_DOOR, ITEM_SAPLING, ITEM_TORCH};
use domain::mining::{is_crop, is_farmland, is_snow_layer};
use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3};
use storage::ItemStack;
use world::{SupportFace, SupportType};

use crate::core::{
    contracts::{
        BlockObservation, BlockWrite, ChunkKey, DropBatch, DropSource, EnvironmentState,
        PhaseReport, RuleCall, RulePhase, ServerError, SystemRule,
    },
    state::TickContext,
};

const MAX_SUPPORT_STEPS: usize = 4096;
const SMALL_QUEUE_LINEAR_LIMIT: usize = 32;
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

fn bed_counterpart(pos: BlockPos, block: u16) -> Option<(BlockPos, u16)> {
    if !(BED_FOOT_SOUTH..=BED_HEAD_EAST).contains(&block) {
        return None;
    }
    let dir = (block - BED_FOOT_SOUTH) % 4;
    let (dx, dz) = match dir {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        _ => (1, 0),
    };
    if block < BED_HEAD_SOUTH {
        Some((offset(pos, dx, 0, dz)?, block + 4))
    } else {
        Some((offset(pos, -dx, 0, -dz)?, block - 4))
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SupportQueue {
    queue: VecDeque<(Dimension, BlockPos)>,
    queued: Option<BTreeSet<(Dimension, BlockPos)>>,
}

impl SupportQueue {
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }

    pub(crate) fn push(&mut self, dim: Dimension, pos: BlockPos) {
        let entry = (dim, pos);
        if let Some(set) = &mut self.queued {
            if set.insert(entry) {
                self.queue.push_back(entry);
            }
            return;
        }
        if self.queue.contains(&entry) {
            return;
        }
        if self.queue.len() >= SMALL_QUEUE_LINEAR_LIMIT {
            let mut set: BTreeSet<_> = self.queue.iter().copied().collect();
            set.insert(entry);
            self.queued = Some(set);
        }
        self.queue.push_back(entry);
    }

    pub(crate) fn pop(&mut self) -> Option<(Dimension, BlockPos)> {
        let entry = self.queue.pop_front()?;
        if self.queue.is_empty() {
            self.queued = None;
            self.queue = VecDeque::new();
        } else if let Some(set) = &mut self.queued {
            set.remove(&entry);
        }
        Some(entry)
    }

    pub(crate) fn retain_not_chunk(&mut self, key: ChunkKey) {
        if self.queue.is_empty() {
            return;
        }
        let keep = |&(dim, pos): &(Dimension, BlockPos)| {
            dim != key.dimension || ChunkPos::new(pos.x() >> 4, pos.z() >> 4) != key.pos
        };
        self.queue.retain(keep);
        if self.queue.is_empty() {
            self.queued = None;
            self.queue = VecDeque::new();
        } else if self.queue.len() < SMALL_QUEUE_LINEAR_LIMIT {
            self.queued = None;
        } else if let Some(set) = &mut self.queued {
            set.retain(keep);
        }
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

    fn face_sturdy(
        &self,
        dim: Dimension,
        pos: BlockPos,
        block: u16,
        face: SupportFace,
        kind: SupportType,
    ) -> bool {
        world::is_face_sturdy(
            block,
            || offset(pos, 0, -1, 0).and_then(|below| self.ctx.read().block(dim, below)),
            face,
            kind,
        )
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
        } else if (DOOR_LOWER_FIRST..=DOOR_LOWER_LAST).contains(&below_block)
            && cur_block != DOOR_UPPER
            && let Some(below_obs) = self.ctx.read().observation(dim, below_pos)
            && self.write_block(below_obs, AIR, Some(single_stack(ITEM_DOOR)))
        {
            self.enqueue(dim, below_pos);
        }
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
            block if is_snow_layer(block) && world::snow_support(cur_block).is_none() => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            SAPLING if !world::supports_sapling(cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above =
                        self.write_block(above_obs, AIR, Some(single_stack(ITEM_SAPLING)));
                }
            }
            block if is_crop(block) && !world::supports_crop(cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    let stacks = crate::rules::crops::environment_plant_outputs(
                        self.env.seed,
                        self.ctx.read().tick(),
                        dim,
                        above_pos,
                        block,
                    );
                    cleared_above = self.write_block(above_obs, AIR, stacks);
                }
            }
            DOOR_LOWER_FIRST..=DOOR_LOWER_LAST
                if !self.face_sturdy(dim, pos, cur_block, SupportFace::Up, SupportType::Full) =>
            {
                let Some(above_obs) = self.ctx.read().observation(dim, above_pos) else {
                    return;
                };
                let mut writes = vec![BlockWrite::try_new(above_obs, AIR).expect("air")];
                let mut cleared = vec![above_pos];
                if let Some(upper_pos) = offset(above_pos, 0, 1, 0)
                    && let Some(upper_obs) = self.ctx.read().observation(dim, upper_pos)
                    && upper_obs.block == DOOR_UPPER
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
            DOOR_UPPER if !(DOOR_LOWER_FIRST..=DOOR_LOWER_LAST).contains(&cur_block) => {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above = self.write_block(above_obs, AIR, None);
                }
            }
            TORCH_STANDING
                if !self.face_sturdy(dim, pos, cur_block, SupportFace::Up, SupportType::Center) =>
            {
                if let Some(above_obs) = self.ctx.read().observation(dim, above_pos) {
                    cleared_above =
                        self.write_block(above_obs, AIR, Some(single_stack(ITEM_TORCH)));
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
                    && !self.face_sturdy(
                        dim,
                        pos,
                        cur_block,
                        attachment.required_support_face,
                        attachment.support_type,
                    )
                    && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                    && self.write_block(neighbor_obs, AIR, Some(single_stack(ITEM_TORCH)))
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
            }
        }
    }

    fn settle_door_upper_torches(&mut self, dim: Dimension, pos: BlockPos, cur_block: u16) {
        let Some(above_pos) = offset(pos, 0, 1, 0) else {
            return;
        };
        if self.ctx.read().block(dim, above_pos) != Some(DOOR_UPPER) {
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
                    DOOR_UPPER,
                    || Some(cur_block),
                    attachment.required_support_face,
                    attachment.support_type,
                )
                && let Some(neighbor_obs) = self.ctx.read().observation(dim, neighbor_pos)
                && self.write_block(neighbor_obs, AIR, Some(single_stack(ITEM_TORCH)))
            {
                self.enqueue(dim, neighbor_pos);
            }
        }
    }

    fn run(mut self) -> (PhaseReport, SupportQueue) {
        while self.report.examined < MAX_SUPPORT_STEPS {
            let Some((dim, pos)) = self.pending.pop() else {
                break;
            };
            self.report.examined += 1;
            let Some(cur_block) = self.ctx.read().block(dim, pos) else {
                continue;
            };
            self.settle_below(dim, pos, cur_block);
            self.settle_above(dim, pos, cur_block);
            self.settle_horizontal(dim, pos, cur_block);
            if (DOOR_LOWER_FIRST..=DOOR_LOWER_LAST).contains(&cur_block) {
                self.settle_door_upper_torches(dim, pos, cur_block);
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
