use crate::input::{MeshInput, MeshViewAccess, RegistryView};
use crate::native::contracts::{KernelError, MeshScratch, MeshView};
use crate::quad::{Face, plant_material};

pub(crate) const LIGHT_MIN: i32 = -16;
pub(crate) const LIGHT_SIDE: usize = 48;
pub(crate) const LIGHT_VOLUME: usize = LIGHT_SIDE * LIGHT_SIDE * LIGHT_SIDE;
const SKY_MASK: u8 = 0xf0;
const BLOCK_MASK: u8 = 0x0f;
const DIRECTIONS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MeshError {
    EmissionOutOfRange,
    QueueOverflow,
}

pub(crate) struct LightScratch<'a> {
    levels: &'a mut [u8],
    queue: &'a mut [u32],
    tail: usize,
}

impl<'a> LightScratch<'a> {
    pub(crate) fn new(levels: &'a mut [u8], queue: &'a mut [u32]) -> Self {
        Self {
            levels,
            queue,
            tail: 0,
        }
    }

    pub(crate) fn at(&self, x: i32, y: i32, z: i32) -> u8 {
        if !inside(x, y, z) {
            return 0;
        }
        self.levels[light_index(x, y, z)]
    }

    fn enqueue(&mut self, index: usize) -> Result<(), MeshError> {
        if self.tail == self.queue.len() {
            return Err(MeshError::QueueOverflow);
        }
        self.queue[self.tail] = index as u32;
        self.tail += 1;
        Ok(())
    }

    fn reset_queue(&mut self) {
        self.tail = 0;
    }

    #[cfg(test)]
    fn tail(&self) -> usize {
        self.tail
    }
}

/// Read capability the shared light solver needs from one registry lane.
///
/// The byte ABI lane (`MeshInput` plus `RegistryView`) and the typed lane
/// (`MeshView` plus its contract registry) answer the same questions, so the
/// solver is generic over this trait and both lanes run exactly one
/// implementation of the sky and block light rules.
pub(crate) trait LightAccess {
    fn block(&self, x: i32, y: i32, z: i32) -> u16;
    fn sky_light(&self, x: i32, y: i32, z: i32) -> u8;
    fn air_id(&self) -> u16;
    fn contains(&self, id: u16) -> bool;
    fn opaque(&self, id: u16) -> bool;
    fn emission(&self, id: u16) -> u8;
    fn light_attenuation(&self, id: u16) -> u8;
    fn plant_block(&self, id: u16) -> bool;
}

/// Byte-lane access over the raw parser's borrowed input and registry
/// snapshot; both references stay owned by the ABI call frame.
struct RawLightAccess<'view, 'data> {
    input: &'view MeshInput<'data>,
    registry: &'view RegistryView<'data>,
}

impl LightAccess for RawLightAccess<'_, '_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        self.input.block(x, y, z)
    }

    fn sky_light(&self, x: i32, y: i32, z: i32) -> u8 {
        self.input.sky_light(x, y, z)
    }

    fn air_id(&self) -> u16 {
        self.input.air_id
    }

    fn contains(&self, id: u16) -> bool {
        self.registry.contains(id)
    }

    fn opaque(&self, id: u16) -> bool {
        self.registry.opaque(id)
    }

    fn emission(&self, id: u16) -> u8 {
        self.registry.emission(id)
    }

    fn light_attenuation(&self, id: u16) -> u8 {
        self.registry.light_attenuation(id)
    }

    fn plant_block(&self, id: u16) -> bool {
        self.registry
            .material(id, Face::NegX as usize)
            .is_some_and(plant_material)
    }
}

impl LightAccess for MeshViewAccess<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        MeshViewAccess::block(self, x, y, z)
    }

    fn sky_light(&self, x: i32, y: i32, z: i32) -> u8 {
        MeshViewAccess::sky_light(self, x, y, z)
    }

    fn air_id(&self) -> u16 {
        MeshViewAccess::air_id(self)
    }

    fn contains(&self, id: u16) -> bool {
        MeshViewAccess::contains(self, id)
    }

    fn opaque(&self, id: u16) -> bool {
        MeshViewAccess::opaque(self, id)
    }

    fn emission(&self, id: u16) -> u8 {
        MeshViewAccess::emission(self, id)
    }

    fn light_attenuation(&self, id: u16) -> u8 {
        MeshViewAccess::light_attenuation(self, id)
    }

    fn plant_block(&self, id: u16) -> bool {
        MeshViewAccess::material(self, id, Face::NegX as usize).is_some_and(plant_material)
    }
}

/// Raw byte-lane entry used by the engine ABI adapter; its behavior is pinned
/// by the ABI tests.
pub(crate) fn build_light(
    input: &MeshInput<'_>,
    registry: &RegistryView<'_>,
    scratch: &mut LightScratch<'_>,
) -> Result<(), MeshError> {
    build_light_core(&RawLightAccess { input, registry }, scratch)
}

/// Typed native entry: builds sky and block light for one validated view into
/// the typed scratch.
///
/// The caller (`native::mesh`) validates the view's registry first. Every build
/// clears the complete level volume and empties the queue before each pass, so
/// the caller may reuse one `MeshScratch` across sections without retained
/// light or queue state.
pub(crate) fn build_light_view(
    view: &MeshView<'_>,
    scratch: &mut MeshScratch,
) -> Result<(), KernelError> {
    let access = MeshViewAccess::new(view);
    let mut light = LightScratch::new(&mut scratch.levels[..], &mut scratch.queue[..]);
    build_light_core(&access, &mut light).map_err(|error| match error {
        MeshError::EmissionOutOfRange => KernelError::EmissionOutOfRange,
        MeshError::QueueOverflow => KernelError::QueueOverflow,
    })
}

/// Runs the two light passes over one lane, resetting all owned scratch state
/// first so a reused scratch can never carry levels or queue entries across
/// builds.
fn build_light_core(
    access: &impl LightAccess,
    scratch: &mut LightScratch<'_>,
) -> Result<(), MeshError> {
    scratch.levels.fill(0);
    scratch.reset_queue();
    build_sky(access, scratch)?;
    scratch.reset_queue();
    build_block(access, scratch)
}

fn build_sky(access: &impl LightAccess, scratch: &mut LightScratch<'_>) -> Result<(), MeshError> {
    let end = LIGHT_MIN + LIGHT_SIDE as i32;
    for x in LIGHT_MIN..end {
        for z in LIGHT_MIN..end {
            let mut direct = false;
            for y in (LIGHT_MIN..end).rev() {
                if access.sky_light(x, y, z) == 15 {
                    direct = true;
                }
                if !direct {
                    continue;
                }
                let id = access.block(x, y, z);
                if !access.contains(id)
                    || access.opaque(id)
                    || (id != access.air_id() && !access.plant_block(id))
                {
                    direct = false;
                    continue;
                }
                let index = light_index(x, y, z);
                scratch.levels[index] = SKY_MASK;
                scratch.enqueue(index)?;
            }
        }
    }

    // 按亮度降序分桶推进，每个桶再分两相位。逐列扫描先把露天空气以及它正下方
    // 连续的空气或植物写成满亮直射种子；其他透明方块会中断直射，只能由 BFS 进入。
    //
    // **为什么不能再用朴素 FIFO**：每步扣减改成按方块查表的 1 或 2 之后，FIFO 里的值
    // 不再单调不增，同一格可以先被 2 代价路径够到、再被 1 代价路径改进并重复入队。
    // 而队列容量是恰好 LIGHT_VOLUME（见 ffi.rs），溢出会一路变成 Go 侧渲染热路径上的
    // panic。固定扣减 1 的年代「每格至多入队一次」是显然的，这里必须把它挣回来。
    //
    // **前提（必读）**：本证明只在 `light_attenuation <= 1`、即**每格扣减只可能是 1 或 2**
    // 时成立。衰减到 2 就有 1/2/3 三种扣减，`B(L+1)` 产出的 L-2 会和 `A(L)` 产出的 L-1
    // 落进同一个桶段、桶不再单亮度，下面第 2 条随即失效、队列溢出。这个前提由
    // `RegistryView::validate`（以及 Go 侧 mesh.BuildRegistrySnapshot / encodeNativeInput）
    // 的 `> 1` 校验强制，越界条目根本到不了这里。真要支持 >= 2 的衰减，是一次独立变更：
    // 把分桶泛化成每个 step 一个桶，而不是放宽那条校验。
    //
    // **为什么这样就够**：设正在处理亮度 L 的桶。相位 A 只放松零衰减邻居（一律产出
    // L-1），相位 B 只放松有衰减邻居（在前提下一律产出恰好 L-2）。于是：
    //
    //   1. 相位 A 跑完时，所有本轮能拿到 L-1 的格子都已经定在 L-1；相位 B 递上来的
    //      L-2 对它们不是改进，被 `>= candidate` 挡掉，不会造成第二次入队；
    //   2. 只在相位 B 拿到 L-2 的格子，此后再无人能给它更高的值——L-1 只可能由 L 桶的
    //      相位 A 产生，而那一相位已经结束，更低的桶只会产出 <= L-2。
    //
    // 两条合起来：每格恰好在它的**最终**亮度上入队一次，容量 LIGHT_VOLUME 因此够用，
    // 也不存在需要跳过的陈旧队列项。守卫见 sky_queue_enqueues_each_cell_at_most_once_in_mixed_media。
    //
    // 桶在队列里天然连续：写入顺序是 A(L+1)→L、B(L+1)→L-1、A(L)→L-1、B(L)→L-2……
    // 所以 L-1 号桶正好是 B(L+1) 段紧接 A(L) 段，用 start/end 两个下标就能划出来。
    let mut start = 0;
    let mut end = scratch.tail;
    while start < scratch.tail {
        let deferred = spread(access, scratch, start..end, false)?;
        let next_end = scratch.tail;
        // 没有任何有衰减的邻居被推迟时整个相位 B 是空转，直接跳过：这让不含流体的
        // 世界维持与固定扣减时代逐格相同的工作量。
        if deferred {
            spread(access, scratch, start..end, true)?;
        }
        // 空桶会自愈：start 不动、end 前移到当前 tail，下一轮自然落到再下一个桶。
        start = end;
        end = next_end;
    }
    Ok(())
}

/// spread 把 `queue[slots]` 这一个桶里的格子向六邻放松一轮，返回是否**推迟**过邻居。
///
/// `attenuating` 选择本轮处理哪一类邻居：`false` 只处理 `light_attenuation == 0` 的
/// 邻居（扣减恰好 1），`true` 只处理有衰减的邻居（扣减至少 2）。同一个桶跑两遍、
/// 零衰减那遍在先，是「每格至多入队一次」的关键，推导见 `build_sky`。
///
/// 返回值只在 `attenuating == false` 时有意义：为真表示本轮至少跳过了一个有衰减的
/// 邻居，调用方据此决定要不要真的跑相位 B。
fn spread(
    access: &impl LightAccess,
    scratch: &mut LightScratch<'_>,
    slots: std::ops::Range<usize>,
    attenuating: bool,
) -> Result<bool, MeshError> {
    let mut deferred = false;
    for slot in slots {
        let mut index = scratch.queue[slot] as usize;
        let z = (index % LIGHT_SIDE) as i32 + LIGHT_MIN;
        index /= LIGHT_SIDE;
        let y = (index % LIGHT_SIDE) as i32 + LIGHT_MIN;
        let x = (index / LIGHT_SIDE) as i32 + LIGHT_MIN;
        let current = scratch.at(x, y, z) >> 4;
        // 最小可能扣减是 1，所以 current<=1 时任何邻居都拿不到正的光照。
        if current <= 1 {
            continue;
        }
        // best 是本格能给出的**最好**结果（扣减恰好为 1）。先拿它剪枝，已经不低于
        // best 的邻居连查表都不必做——这既省掉热路径上的两次二分查找，也保住了
        // 「稳定输入不再采样已定型邻居」这条既有性质。
        let best = current - 1;
        for (dx, dy, dz) in DIRECTIONS {
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            if !inside(nx, ny, nz) {
                continue;
            }
            let next = light_index(nx, ny, nz);
            if scratch.levels[next] >> 4 >= best {
                continue;
            }
            let id = access.block(nx, ny, nz);
            if !access.contains(id) || access.opaque(id) {
                continue;
            }
            let attenuation = access.light_attenuation(id);
            if (attenuation != 0) != attenuating {
                deferred |= !attenuating;
                continue;
            }
            // 每格扣减 = 固定的 1 + 目标方块查表得到的额外衰减。六个方向共用同一个
            // 公式，竖直向下没有任何特例：水的额外衰减是 1，于是每下沉一格扣 2。
            let step = 1 + attenuation;
            if current <= step {
                continue;
            }
            let candidate = current - step;
            if scratch.levels[next] >> 4 >= candidate {
                continue;
            }
            scratch.levels[next] = (scratch.levels[next] & BLOCK_MASK) | (candidate << 4);
            scratch.enqueue(next)?;
        }
    }
    Ok(deferred)
}

fn build_block(access: &impl LightAccess, scratch: &mut LightScratch<'_>) -> Result<(), MeshError> {
    let end = LIGHT_MIN + LIGHT_SIDE as i32;
    let mut source_counts = [0_usize; 16];
    for x in LIGHT_MIN..end {
        for y in LIGHT_MIN..end {
            for z in LIGHT_MIN..end {
                let level = access.emission(access.block(x, y, z));
                if level == 0 {
                    continue;
                }
                if level > 15 {
                    return Err(MeshError::EmissionOutOfRange);
                }
                source_counts[level as usize] += 1;
            }
        }
    }

    // 光源与传播都按亮度从高到低推进。生产 registry 只有 14/15 两档光源，先扫一遍
    // 计数后只为实际存在的档位重扫输入；16 个计数器是唯一新增状态，固定 scratch
    // 仍严格为 48³ levels + 48³ queue。
    //
    // 处理亮度 L 时，所有能生成更高候选值的桶都已结束；同一目标第一次写入的 L-1
    // 因而就是最终值。较低档光源若已被更高路径照亮也不会再次入队。每格最多入队一次，
    // 所以任意合法光源排列的 tail 都不超过 LIGHT_VOLUME。
    let mut start = 0;
    for level in (1_u8..=15).rev() {
        if source_counts[level as usize] != 0 {
            for x in LIGHT_MIN..end {
                for y in LIGHT_MIN..end {
                    for z in LIGHT_MIN..end {
                        if access.emission(access.block(x, y, z)) != level {
                            continue;
                        }
                        let index = light_index(x, y, z);
                        if scratch.levels[index] & BLOCK_MASK >= level {
                            continue;
                        }
                        scratch.levels[index] = (scratch.levels[index] & SKY_MASK) | level;
                        scratch.enqueue(index)?;
                    }
                }
            }
        }

        let bucket_end = scratch.tail;
        for slot in start..bucket_end {
            let mut index = scratch.queue[slot] as usize;
            let z = (index % LIGHT_SIDE) as i32 + LIGHT_MIN;
            index /= LIGHT_SIDE;
            let y = (index % LIGHT_SIDE) as i32 + LIGHT_MIN;
            let x = (index / LIGHT_SIDE) as i32 + LIGHT_MIN;
            debug_assert_eq!(scratch.at(x, y, z) & BLOCK_MASK, level);
            if level <= 1 {
                continue;
            }
            let candidate = level - 1;
            for (dx, dy, dz) in DIRECTIONS {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !inside(nx, ny, nz) {
                    continue;
                }
                let next = light_index(nx, ny, nz);
                let id = access.block(nx, ny, nz);
                if scratch.levels[next] & BLOCK_MASK >= candidate
                    || !block_light_destination(access, id)
                {
                    continue;
                }
                scratch.levels[next] = (scratch.levels[next] & SKY_MASK) | candidate;
                scratch.enqueue(next)?;
            }
        }
        start = bucket_end;
    }
    Ok(())
}

// block_light_destination 只放行空气与离散植物材质；未登记编号因无材质而关闭。
fn block_light_destination(access: &impl LightAccess, id: u16) -> bool {
    id == access.air_id() || access.plant_block(id)
}

fn inside(x: i32, y: i32, z: i32) -> bool {
    let end = LIGHT_MIN + LIGHT_SIDE as i32;
    (LIGHT_MIN..end).contains(&x) && (LIGHT_MIN..end).contains(&y) && (LIGHT_MIN..end).contains(&z)
}

fn light_index(x: i32, y: i32, z: i32) -> usize {
    (((x - LIGHT_MIN) as usize * LIGHT_SIDE + (y - LIGHT_MIN) as usize) * LIGHT_SIDE)
        + (z - LIGHT_MIN) as usize
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
