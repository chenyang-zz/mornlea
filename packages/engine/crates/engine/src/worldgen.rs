//! worldgen:世界生成的唯一生产内核。
//!
//! 本模块逐条镜像旧 Go `internal/worldgen` 实现:2D Perlin/fbm 高度图、
//! 地表分层(草/土/石/基岩/雪/沙/黏土/砂砾)、splitmix 系整数矿石哈希与
//! 8×8 候选格橡树。冻结语义要求与 change drop-go-test-oracles 删除 Go
//! oracle 前的迁移基线实现同种子逐位一致,该一致性由生产黑盒测试与
//! golden 字节锁锁定,因此:
//!
//! - 浮点只使用 IEEE 正确舍入的基本运算(加/乘/除/floor/截断转换),
//!   禁止 `mul_add` 与任何重结合;运算顺序与 Go 源码逐条对应。
//! - perm 表与材料 ID 由调用方(Go)传入:随机源语义与 block 注册表的
//!   所有权留在 Go,engine 不内置 RNG、不硬编码 BlockID。
//! - 整数运算全部按 Go 的补码回绕语义使用 wrapping 系列。

mod noise;
mod terrain;
mod trees;
use trees::*;
mod tree_blocks;
pub(crate) use tree_blocks::*;
mod probe;
pub(crate) use probe::*;

/// 世界 Y 下界,必须与 Go `core.MinY` 一致;header 校验强制相等。
pub(crate) const WORLD_MIN_Y: i32 = -64;
/// 世界 Y 上界(开区间),必须与 Go `core.MaxY` 一致;header 校验强制相等。
pub(crate) const WORLD_MAX_Y: i32 = 320;
/// 区块边长(X/Z 方向 16 格),与 Go `core.SectionSize` 一致。
pub(crate) const SECTION_SIZE: i32 = 16;
/// 区块世界坐标位移量,与 Go `core.SectionShift` 一致。
pub(crate) const SECTION_SHIFT: u32 = 4;
/// 单区块 dense 输出的 u16 数量:16×16×(320−(−64)) = 98304。
pub(crate) const CHUNK_VOLUME: usize =
    (SECTION_SIZE as usize) * (SECTION_SIZE as usize) * ((WORLD_MAX_Y - WORLD_MIN_Y) as usize);

// 地形常量,与 Go 版逐字一致。
const SEA_LEVEL: f64 = 64.0;
/// 海平面的整数 Y 值,注水判定用。单独写成 i32 常量而不是由 `SEA_LEVEL`
/// 转换,是为了避免在常量上下文里做浮点转换;`sea_level_constants_agree`
/// 测试钉死两者一致。
///
/// `pub(crate)`:engine ABI v6 起远环壳(lod 模块)的海平面钳制与注水判定
/// 必须引用同一个常量——两处各写一份 64 会在任一侧调整海平面时静默分叉
/// (fluid × 远环,变更 rust-engine-lod-shell 的 Ruling 22)。
pub(crate) const SEA_LEVEL_Y: i32 = 64;
const TERRAIN_AMP: f64 = 48.0;
const TERRAIN_SCALE: f64 = 1.0 / 256.0;
const OCTAVES: usize = 5;
const LACUNARITY: f64 = 2.0;
const GAIN: f64 = 0.5;
const SOIL_DEPTH: i32 = 4;

const SNOW_LINE: i32 = 88;
const SAND_LINE: i32 = 62;
const CLAY_NOISE_SCALE: f64 = 1.0 / 96.0;
const CLAY_NOISE_OFFSET_X: i32 = 417;
const CLAY_NOISE_OFFSET_Z: i32 = -193;
const CLAY_NOISE_THRESHOLD: f64 = 0.18;
const GRAVEL_NOISE_SCALE: f64 = 1.0 / 72.0;
const GRAVEL_NOISE_OFFSET_X: i32 = -271;
const GRAVEL_NOISE_OFFSET_Z: i32 = 613;
const GRAVEL_NOISE_THRESHOLD: f64 = 0.22;
const GRAVEL_MAX_DEPTH: i32 = 10;

const COAL_MAX_Y: i32 = 96;
const IRON_MAX_Y: i32 = 48;
const COAL_ODDS: u64 = 2048;
const IRON_ODDS: u64 = 4096;
const COAL_SALT: u64 = 0x9E37_79B9_7F4A_7C15;
const IRON_SALT: u64 = 0xC2B2_AE3D_27D4_EB4F;

const OAK_TREE_CELL_SHIFT: u32 = 3;
const OAK_TREE_SALT: u64 = 0xA24B_AED4_963E_E407;

/// 运行时树形几何(树苗长成橡树)的参数派生 salt,ASCII "SAPLTREE"。
///
/// 与 `OAK_TREE_SALT`(世界生成 8×8 候选格网格)和
/// `SHORT_GRASS_GENERATION_SALT`(自然短草列)完全独立:生长几何必须能从
/// 任意根坐标确定性派生,不能借用世界生成的候选格网格,否则同一坐标的
/// 生长结果会随区块生成顺序与候选格布局漂移。冻结后不得改动,改动即让
/// 既有世界里的树苗长成另一棵树。
const TREE_BLOCKS_SALT: u64 = 0x5341_504C_5452_4545;

/// 运行时树形几何写入的方块编号:协议稳定值,与 Go `core` 的 `OakLogID`
/// (17)与 `LeavesID`(19)逐一对应,只能追加不能重排。
const TREE_BLOCKS_OAK_LOG: u16 = 17;
const TREE_BLOCKS_LEAVES: u16 = 19;

/// 运行时树形几何的记录上限。
///
/// 最坏普通橡树(高 7、蓬松档)是 7 条原木 + 20+20+8+5+5 条树叶 = 65 条,
/// 128 是防御性上界:越过它说明层形实现已经偏离普通橡树家族,按输出溢出
/// 显式失败而不是静默截断。
const TREE_BLOCKS_MAX_RECORDS: usize = 128;

/// 自然短草列判定的冻结 salt(natural-grass-seeds design 决策 3)。
/// 只借用既有 `ore_hash` wrapping 整数哈希,不用全局 RNG、浮点概率或
/// 区块内坐标;`hash & 3 == 0` 给合格草地列恰 1/4 的独立稀疏命中,与玩家
/// 除草掉落的 salt 完全独立。
const SHORT_GRASS_GENERATION_SALT: u64 = 0x5348_4F52_5447_5253;

/// 调用方传入的方块材料表;engine 不硬编码任何 BlockID。
///
/// 15 项必须两两互异,**唯一例外是 `water` 允许等于 `air`**:air 是空判定
/// 哨兵,其余 ID 在分层/矿石/树/短草逻辑中参与等值比较或写入,重复 ID 会
/// 破坏与 Go 语义的对应关系,由 FFI 层拒绝。`short_grass` 参与装饰写入,
/// 不在豁免集合内——关闭注水的门控编码只豁免 `water == air` 这一对。
///
/// `water == air` 是 Go 侧 `fluidEnabled` 关闭时的门控编码(design D6):
/// water 只被写入、从不参与等值比较,填 air 编号即让注水步退化为把空气
/// 写回空气,生成结果与未引入流体的基线逐位一致,Rust 侧因此不需要任何
/// 开关分支。
#[derive(Clone, Copy)]
pub(crate) struct Materials {
    pub air: u16,
    pub stone: u16,
    pub dirt: u16,
    pub grass: u16,
    pub bedrock: u16,
    pub snow: u16,
    pub sand: u16,
    pub clay: u16,
    pub gravel: u16,
    pub iron_ore: u16,
    pub coal_ore: u16,
    pub oak_log: u16,
    pub leaves: u16,
    /// 海平面注水写入的方块;等于 `air` 时注水整体退化为空操作。
    pub water: u16,
    /// 草地表面装饰的短草方块;树与海水之后仍为空气的命中列才写入。
    pub short_grass: u16,
}

impl Materials {
    /// 运行时树形几何专用材料表:普通橡树(`rare = false`、`branch_count = 0`)
    /// 的层形判定只读 `air`、`oak_log`、`leaves` 三项,其余字段在运行时路径
    /// 不可达。
    ///
    /// 不可达字段一律填 1(既非空气也非原木/树叶):一旦后续改动让普通档读了
    /// 新字段,比较结果会立刻偏离测试预期,而不是静默取到 0 蒙混过关。三项
    /// 编号是协议稳定值,由 `runtime_block_ids_match_go_core` 钉位。
    const RUNTIME_TREE: Materials = Materials {
        air: 0,
        stone: 1,
        dirt: 1,
        grass: 1,
        bedrock: 1,
        snow: 1,
        sand: 1,
        clay: 1,
        gravel: 1,
        iron_ore: 1,
        coal_ore: 1,
        oak_log: TREE_BLOCKS_OAK_LOG,
        leaves: TREE_BLOCKS_LEAVES,
        water: 1,
        short_grass: 1,
    };

    /// 按 header 编码顺序展开为数组,供互异性校验使用。
    pub(crate) fn as_array(&self) -> [u16; 15] {
        [
            self.air,
            self.stone,
            self.dirt,
            self.grass,
            self.bedrock,
            self.snow,
            self.sand,
            self.clay,
            self.gravel,
            self.iron_ore,
            self.coal_ore,
            self.oak_log,
            self.leaves,
            self.water,
            self.short_grass,
        ]
    }
}

/// 单次 worldgen 调用的全部确定性输入:seed、材料表与 Go 播种的 perm 表。
pub(crate) struct WorldgenParams {
    pub seed: i64,
    pub materials: Materials,
    /// 512 项 Perlin 置换表;u8 取值域即合法域,索引 `perm[perm[i]+j]` 恒在界内。
    pub perm: [u8; 512],
}

impl WorldgenParams {
    /// 单点基础方块查询:地形非空优先,空气处叠加橡树,仍为空气时叠加海水,
    /// 最终仍是空气的格才查询自然短草。
    ///
    /// 层叠顺序与 `generate_chunk` 冻结一致:地形 → 橡树 → 海水 → 短草。
    /// 树或海水在当前格产生非空气即早返回,只有最终空气才进入短草判定,
    /// 因此短草绝不可能覆盖既有内容;`TerrainBlockAt` 与 `HeightAt` 不经
    /// 本函数,天然忽略装饰层。
    pub(crate) fn base_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let base = self.terrain_block_at(x, y, z);
        if base != self.materials.air {
            return base;
        }
        let tree = self.tree_block_at(x, y, z);
        if tree != self.materials.air {
            return tree;
        }
        let sea = self.sea_block_at(y);
        if sea != self.materials.air {
            return sea;
        }
        self.short_grass_block_at(x, y, z)
    }

    /// 海平面注水的单点形式:世界高度范围内且 `y <= SEA_LEVEL_Y` 时为 water,
    /// 否则为 air。Y 界外不注水,与 `generate_chunk` 只写 `[MIN_Y, MAX_Y)` 一致。
    fn sea_block_at(&self, y: i32) -> u16 {
        if (WORLD_MIN_Y..=SEA_LEVEL_Y).contains(&y) {
            self.materials.water
        } else {
            self.materials.air
        }
    }

    /// 列 (wx,wz) 的截断地表高度:与 `generate_chunk` 的写入高度一致,
    /// 高度图越上界时截到 `WORLD_MAX_Y - 1`。
    fn truncated_surface(&self, wx: i32, wz: i32) -> i32 {
        let mut height = self.height_at(wx, wz);
        if height >= WORLD_MAX_Y {
            height = WORLD_MAX_Y - 1;
        }
        height
    }

    /// 自然短草的单点形式:调用方已确认地形/树/海水层都返回空气。
    ///
    /// 判定条件与 `apply_short_grass` 冻结一致:目标格是截断地表的 +1、
    /// 地表方块是 `grass`、`ore_hash(seed, wx, 0, wz, salt) & 3 == 0`。
    /// 树结构只写在 surface+1 及以上、海水只改写空气格,因此这里的
    /// `generated_block_at(surface) == grass` 与整块路径里对 dense 数组
    /// 的最终值检查逐格等价;传截断高度作 `height` 与 `generate_chunk`
    /// 的写入参数同源,避免越上界地层的分叉。
    fn short_grass_block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        if ore_hash(self.seed, x, 0, z, SHORT_GRASS_GENERATION_SALT) & 3 != 0 {
            return self.materials.air;
        }
        let surface = self.truncated_surface(x, z);
        if y != surface + 1 || !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&surface) {
            return self.materials.air;
        }
        if self.generated_block_at(x, surface, z, surface) != self.materials.grass {
            return self.materials.air;
        }
        self.materials.short_grass
    }

    /// 生成整区块 dense 数组,布局 `[y−min_y][lz][lx]`,与 Go `GenerateChunk`
    /// 的写入集合逐位一致:地形只写到截断后的地表高度,其余保持 air。
    ///
    /// 生成顺序冻结为:terrain/ores → `apply_oak_trees` → `flood_sea_level`
    /// → `apply_short_grass`。短草层排在最后,只把"树与海水结算后仍是空气"
    /// 的命中草地列改为 `short_grass`,不触碰任何既有非空气方块。
    pub(crate) fn generate_chunk(&self, chunk_x: i32, chunk_z: i32, dense: &mut [u16]) {
        debug_assert_eq!(dense.len(), CHUNK_VOLUME);
        dense.fill(self.materials.air);
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);

        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = base_x.wrapping_add(lx);
                let wz = base_z.wrapping_add(lz);
                let h = self.truncated_surface(wx, wz);
                for y in WORLD_MIN_Y..=h {
                    dense[dense_index(lx, y, lz)] = self.generated_block_at(wx, y, wz, h);
                }
            }
        }
        self.apply_oak_trees(chunk_x, chunk_z, dense);
        self.flood_sea_level(dense);
        self.apply_short_grass(chunk_x, chunk_z, dense);
    }

    /// 自然短草装饰层:恰好遍历区块 16×16 = 256 个世界列,每列一次常数
    /// 哈希判定。命中(`hash & 3 == 0`)且地表是最终 `grass`、目标格仍是
    /// 空气时,在 surface+1 写 `short_grass`。
    ///
    /// 判定只依赖世界种子与世界坐标(世界 X/Z、固定 Y=0),不用区块内坐标
    /// 或邻区块状态,因此负坐标、区块边界与生成顺序下结果恒定;与
    /// `short_grass_block_at` 的单点路径逐格一致。
    fn apply_short_grass(&self, chunk_x: i32, chunk_z: i32, dense: &mut [u16]) {
        let m = self.materials;
        let base_x = chunk_x.wrapping_shl(SECTION_SHIFT);
        let base_z = chunk_z.wrapping_shl(SECTION_SHIFT);
        for lz in 0..SECTION_SIZE {
            for lx in 0..SECTION_SIZE {
                let wx = base_x.wrapping_add(lx);
                let wz = base_z.wrapping_add(lz);
                let surface = self.truncated_surface(wx, wz);
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&surface) {
                    continue;
                }
                // 地表最终方块必须是 grass:树只写在 surface+1 及以上、
                // 海水只改写空气格,该格在树/水之后不可能再变化。
                if dense[dense_index(lx, surface, lz)] != m.grass {
                    continue;
                }
                let target = surface + 1;
                if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&target)
                    || dense[dense_index(lx, target, lz)] != m.air
                {
                    continue;
                }
                if ore_hash(self.seed, wx, 0, wz, SHORT_GRASS_GENERATION_SALT) & 3 == 0 {
                    dense[dense_index(lx, target, lz)] = m.short_grass;
                }
            }
        }
    }

    /// 海平面注水:把海平面及以下**仍为空气**的格改写为 `materials.water`。
    ///
    /// 必须排在 `apply_oak_trees` 之后:注水只填最终空气格,不参与任何分层、
    /// 矿石或树木判定,因此这三者的生成结果逐位不变。
    ///
    /// 无门控分支:Go 侧关闭 `fluidEnabled` 时 `materials.water == materials.air`,
    /// 本步逐格把空气写回空气,输出与未引入流体的基线逐位一致(design D6)。
    fn flood_sea_level(&self, dense: &mut [u16]) {
        let m = self.materials;
        const LAYER_CELLS: usize = (SECTION_SIZE as usize) * (SECTION_SIZE as usize);
        for y in WORLD_MIN_Y..=SEA_LEVEL_Y {
            let layer = (y - WORLD_MIN_Y) as usize * LAYER_CELLS;
            for cell in &mut dense[layer..layer + LAYER_CELLS] {
                if *cell == m.air {
                    *cell = m.water;
                }
            }
        }
    }
}

/// 用世界种子、三维坐标和 salt 生成稳定 64 位混合值,与 Go `oreHash` 一致。
///
/// Go 侧表达式 `hash ^= uint64(v) + K + hash<<6 + hash>>2` 为一串 uint64
/// 回绕加法后再异或,此处逐项用 wrapping_add 镜像。
fn ore_hash(seed: i64, x: i32, y: i32, z: i32, salt: u64) -> u64 {
    let mut hash = (seed as u64) ^ salt;
    for value in [i64::from(x), i64::from(y), i64::from(z)] {
        hash ^= (value as u64)
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(hash << 6)
            .wrapping_add(hash >> 2);
        hash = hash.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        hash ^= hash >> 33;
    }
    hash = hash.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    hash ^= hash >> 33;
    hash
}

/// dense 数组下标:`[y−min_y][lz][lx]` 布局,y 在外层便于 Go 顺序回写。
pub(crate) fn dense_index(lx: i32, y: i32, lz: i32) -> usize {
    let layer = (y - WORLD_MIN_Y) as usize;
    layer * (SECTION_SIZE as usize) * (SECTION_SIZE as usize)
        + (lz as usize) * (SECTION_SIZE as usize)
        + lx as usize
}

// ---- 运行时树形几何(树苗长成橡树) ----
//
// `mornlea_tree_blocks` 的带内契约:输入 28 字节 `MTB1` magic(4) +
// layout u32 LE(4,必须 1) + 世界种子 i64 LE(8) + 根坐标 x/y/z i32 LE(12);
// 输出 `count u32` LE + 每条 8 字节 `dx i8 | dy i8 | dz i8 | reserved u8 |
// block u16 LE | reserved u16`。记录是相对根格的偏移,根格自身(偏移全零)
// 是树干底。布局与世界生成共用的 `MGW1` header 无关:本入口只吃种子与根
// 坐标,不读 perm、材料表或区块坐标。

#[cfg(test)]
#[path = "worldgen_tests.rs"]
mod tests;

/// 运行时树形几何(`tree_blocks`)的主题测试。
///
/// 该入口与世界生成的 8×8 候选格橡树是两条独立路径:参数由 `TREE_BLOCKS_SALT`
/// 从 (世界种子, 根坐标) 派生,因此这里既不断言世界生成行为,也不复用
/// `oak_tree_for_cell` 的语料;层形复用由「记录集合逐层等于普通档树冠层」
/// 这一可观察断言覆盖。
#[cfg(test)]
#[path = "worldgen/tree_blocks_tests.rs"]
mod tree_blocks_tests;
