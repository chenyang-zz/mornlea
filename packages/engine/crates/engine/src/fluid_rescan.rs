//! fluid_rescan:流体重扫扫描内核(确定性、无状态)。
//!
//! 逐条镜像 Go `internal/sim/realm/environment.go` 的重扫记账契约
//! (`enqueueChunkFluids` 及其两个不动点判定):队列的 `Enqueue` 在 kernel
//! 里变成输出坐标流,平面编排、预算分摊与游标推进留在 Go 侧。被扫描的
//! 区块是盒中心区块(Go 侧五段平面各自的「当前 chunk」),裙边与元数据
//! 描述它的 3×3 邻域。
//!
//! 记账三档(与 Go 一致):均匀非流体区段计 1;均匀水源区段且区段级
//! 不动点成立(下方区段 + 四个水平邻区段全部「均匀且不可替换」)计 1;
//! 其余区段逐格记账,扫描范围内每格计 1。区段循环前先查额度,进入一个
//! 区段后必须整段完成,单次调用至多超支一个区段。水源格额外过五邻
//! 不动点(下方 + 四个水平邻格全部不可替换),成立则不产出;流动水
//! 一律产出。
//!
//! 输入布局 MFL1 v1(header + 中心区块 + 裙边 + 元数据):
//! - header 26 字节:u32 layout_version=1 | i32 center_chunk_x |
//!   i32 center_chunk_z | u16 x0 | u16 x1 | u16 z0 | u16 z1(盒内局部列
//!   0..17,含裙边)| u8 start_section(0..23)| u8 reserved=0 | u32 budget;
//! - 中心区块 24 区段记录(按 y 区段 0..23):u8 kind(0=均匀、1=密集)|
//!   u8 pad=0;kind=0 追加 u16 uniform_id(记录共 4 字节),kind=1 追加
//!   4096×u16 LE(区段内序 x + z*16 + y16*256,与 Go `world.blockIndex`
//!   一致);
//! - 裙边 68 列 × 384 u16(列序固定:(x=-1,z=0..15)、(x=16,z=0..15)、
//!   (z=-1,x=0..15)、(z=16,x=0..15)、四角 (-1,-1)/(16,-1)/(-1,16)/(16,16);
//!   列内 y 0..383);
//! - 元数据 9 区块 × 24 区段 × 3B(u8 uniform_flag + u16 id,flag=0 时
//!   id=0):区块序 中心、(-1,-1)、(0,-1)、(1,-1)、(-1,0)、(1,0)、
//!   (-1,1)、(0,1)、(1,1)。
//!
//! 盒内局部坐标:中心区块局部 (lx,lz) ∈ 0..15 映射盒 (lx+1, lz+1);y
//! 全高 0..383 是世界高度指标,对应世界 y_base + 0..383(y_base =
//! `core.MinY` = −64,由 Go 编码方保证,亦是输出世界 y 的换算基数)。
//!
//! 未就绪邻块的编码约定由 Go 侧承担:元数据表记 flag=1(均匀)+ id=Barrier,
//! 对应裙边列整列填 Barrier——kernel 不感知就绪状态,Barrier 的「实心不可
//! 替换」语义由此进入区段级与五邻不动点判定,镜像 Go 对未就绪读 Barrier
//! 的行为。扫描区域域宽含裙边列(0 与 17),但生产调用方只扫描中心列
//! 1..=16:触及最外裙边列的区域一旦在该列遇到水源,五邻不动点读会越出盒
//! 外,在 `skirt_column` 以 unreachable panic 拒绝——该路径在生产不可达,
//! 布局不收紧域宽只是保留防御性解析空间。
//!
//! 输出布局:流体格世界坐标流(每条 12 字节:u32 x、u32 y、u32 z LE;
//! 世界坐标可为负,按二进制补码编码,Go 侧以 int32 重读)+ 尾部 summary
//! 8 字节(u32 spent | u8 done | u8[3] pad)。done 表示从 start_section
//! 起的扫描范围在预算内全部完成;spent 是本次记账总数。

use crate::fluid_eval::{BARRIER, WATER_SOURCE, is_fluid, replaceable};
use crate::native::contracts::KernelError;
use crate::worldgen::{read_i32, read_u32};

/// 输入布局版本:header `layout_version` 字段的唯一合法值。
pub(crate) const RESCAN_LAYOUT_VERSION: u32 = 1;
/// 输入头部长度(字段和钉位:4+4+4+2+2+2+2+1+1+4)。
pub(crate) const RESCAN_HEADER_BYTES: usize = 26;
/// 每区块区段数,镜像 `core.SectionsPerChunk`。
const SECTIONS_PER_CHUNK: usize = 24;
/// 区段边长,镜像 `core.SectionSize`。
const SECTION_SIZE: usize = 16;
/// 盒内每轴列数:中心 16 列 + 两侧裙边各 1 列。
const BOX_COLUMNS: usize = SECTION_SIZE + 2;
/// 世界全高(方块数)= 24 区段 × 16,即裙边列长。
const WORLD_HEIGHT: usize = SECTIONS_PER_CHUNK * SECTION_SIZE;
/// 世界最低方块 y,镜像 `core.MinY`:盒内 y 指标 0..383 对应世界
/// y = WORLD_MIN_Y + 指标。
const WORLD_MIN_Y: i32 = -64;
/// 裙边列数:四边各 16 列 + 四角 4 列。
const SKIRT_COLUMNS: usize = 4 * SECTION_SIZE + 4;
/// 裙边单列字节数:全高 384 个 u16。
const SKIRT_COLUMN_BYTES: usize = WORLD_HEIGHT * 2;
/// 元数据表覆盖的区块数:3×3 邻域。
const METADATA_CHUNKS: usize = 9;
/// 元数据表字节数:9 区块 × 24 区段 × 3B。
const METADATA_BYTES: usize = METADATA_CHUNKS * SECTIONS_PER_CHUNK * 3;
/// 均匀区段记录字节数:kind + pad + u16 uniform_id。
const UNIFORM_SECTION_BYTES: usize = 4;
/// 密集区段记录字节数:kind + pad + 4096×u16。
const DENSE_SECTION_BYTES: usize = 2 + SECTION_SIZE * SECTION_SIZE * SECTION_SIZE * 2;
/// 区段记录 kind:均匀。
const SECTION_KIND_UNIFORM: u8 = 0;
/// 区段记录 kind:密集。
const SECTION_KIND_DENSE: u8 = 1;
/// 元数据 uniform_flag:非均匀(id 必须为 0)。
const METADATA_NON_UNIFORM: u8 = 0;
/// 单条输出坐标字节数:u32 x、u32 y、u32 z(LE)。
pub(crate) const RESCAN_POSITION_BYTES: usize = 12;
/// 输出尾部 summary 字节数:u32 spent + u8 done + u8[3] pad。
pub(crate) const RESCAN_SUMMARY_BYTES: usize = 8;

/// 水源密封判定的五个邻格偏移:下方 + 四个水平方向,与 Go
/// `fluidSealedSourceOffsets` 同序(结果与顺序无关,保序只为可读)。
const SEALED_OFFSETS: [(i32, i32, i32); 5] =
    [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)];

mod byte_view;
use byte_view::metadata_uniform;
pub(crate) use byte_view::{
    RescanView, box_to_world, chunk_meta_index, parse_rescan_input, section_cell_index,
    skirt_column,
};

/// Capability seam for the shared rescan accounting loop.
///
/// The loop reads box cells, center-section uniforms, neighbour metadata
/// uniforms and world positions through this trait, so the legacy byte view
/// and the typed native view run exactly one accounting implementation.
/// `cell` answers the world-height barrier rule for a y outside the world
/// column and `Err(KernelError::MissingHalo)` for a horizontal coordinate the
/// view does not own; the seal predicates propagate that error instead of
/// substituting a barrier, because a fabricated barrier would silently change
/// which cells are treated as fixed points.
pub(crate) trait RescanSource {
    /// Reads one box cell `(bx, y, bz)`, applying the `fluidRescanBlockAt`
    /// world-height rule; a coordinate outside the owned halo is
    /// `Err(KernelError::MissingHalo)`.
    fn cell(&self, bx: i32, y: i32, bz: i32) -> Result<u16, KernelError>;

    /// The uniform id of the center chunk's section, if that section is
    /// uniform. Center section records always win over the metadata table.
    fn section_uniform(&self, section: usize) -> Option<u16>;

    /// A neighbour chunk's metadata uniform id for one section.
    fn meta_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<u16>;

    /// The world position of a box cell.
    fn position(&self, bx: i32, y: i32, bz: i32) -> [i32; 3];

    /// Mirrors Go `fluidSourceIsFixedPoint` over the five-neighbour seal rule
    /// (below plus the four horizontals, all unreplaceable for new level-1
    /// water). Every neighbour read goes through `cell`, so a missing halo
    /// propagates as `MissingHalo` and is never read as a seal.
    fn source_is_fixed_point(&self, bx: i32, y: i32, bz: i32) -> Result<bool, KernelError> {
        for &(dx, dy, dz) in &SEALED_OFFSETS {
            if replaceable(self.cell(bx + dx, y + dy, bz + dz)?, 1) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Mirrors Go `fluidSectionIsFixedPoint`: the section below plus the four
    /// horizontal neighbour sections are all uniform and unreplaceable. The
    /// below section is judged from the center chunk's own section records,
    /// never from the metadata table, and section 0 is sealed below (Go's
    /// out-of-range section rule). A missing or non-uniform neighbour record
    /// is not a seal. The result shares the error channel with
    /// `source_is_fixed_point` so the loop propagates a read failure instead
    /// of inventing one.
    fn section_is_fixed_point(&self, section: usize) -> Result<bool, KernelError> {
        let below_is_unreplaceable = section == 0
            || matches!(
                self.section_uniform(section - 1),
                Some(id) if !replaceable(id, 1)
            );
        if !below_is_unreplaceable {
            return Ok(false);
        }
        for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
            match self.meta_uniform(dx, dz, section) {
                Some(id) if !replaceable(id, 1) => {}
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}

impl RescanSource for RescanView<'_> {
    /// The parsed legacy box owns every column `0..=17` and the full height,
    /// so this adapter keeps the historical reads (and the historical
    /// `skirt_column` panic for a coordinate outside the box) unchanged.
    fn cell(&self, bx: i32, y: i32, bz: i32) -> Result<u16, KernelError> {
        Ok(self.block_at(bx, y, bz))
    }

    fn section_uniform(&self, section: usize) -> Option<u16> {
        self.section_uniform.get(section).copied().flatten()
    }

    fn meta_uniform(&self, dx: i32, dz: i32, section: usize) -> Option<u16> {
        metadata_uniform(
            self.bytes,
            self.metadata_offset,
            chunk_meta_index(dx, dz),
            section,
        )
    }

    fn position(&self, bx: i32, y: i32, bz: i32) -> [i32; 3] {
        box_to_world([self.center_x, self.center_z], bx, y, bz)
    }
}

/// Shared rescan accounting loop, mirroring Go `enqueueChunkFluids`.
///
/// The budget is checked before every section, an entered section always
/// completes (one call may overshoot by at most one section), the two uniform
/// fast paths cost one each, and every other cell inside the span costs one in
/// `y16` outer, `z` middle, `x` inner order. Positions are appended through
/// `sink` in that same order. The returned triple is
/// `(spent, done, next_section)`: on a budget break `next_section` is the
/// section that was not entered, and on completion it is the section count.
pub(crate) fn rescan_scan<S, F>(
    source: &S,
    span: (usize, usize, usize, usize),
    start_section: usize,
    budget: u32,
    sink: &mut F,
) -> Result<(u64, bool, usize), KernelError>
where
    S: RescanSource,
    F: FnMut([i32; 3]),
{
    let (x0, x1, z0, z1) = span;
    let mut spent: u64 = 0;
    let budget = u64::from(budget);
    let mut done = true;
    let mut section = start_section;
    while section < SECTIONS_PER_CHUNK {
        // 区段循环前查额度:进入一个区段后必须整段完成,单次调用至多
        // 超支一个区段(spent 在进入前 < budget,整段最多再计 4096)。
        if spent >= budget {
            done = false;
            break;
        }
        if let Some(id) = source.section_uniform(section) {
            // 档 1:均匀非流体区段整段计 1。
            if !is_fluid(id) {
                spent += 1;
                section += 1;
                continue;
            }
            // 档 2:均匀水源区段且区段级不动点成立,整段计 1;均匀
            // 流动水区段落到档 3(Go 同样只在均匀 + 源 + 不动点时捷径)。
            if id == WATER_SOURCE && source.section_is_fixed_point(section)? {
                spent += 1;
                section += 1;
                continue;
            }
        }
        // 档 3:逐格记账,扫描范围内每格计 1;循环序 y16 外、z 中、x 内,
        // 与 Go 一致,产出坐标流因此确定。
        for y16 in 0..SECTION_SIZE {
            let y = (section * SECTION_SIZE + y16) as i32;
            for bz in z0..=z1 {
                for bx in x0..=x1 {
                    spent += 1;
                    let id = source.cell(bx as i32, y, bz as i32)?;
                    if !is_fluid(id) {
                        continue;
                    }
                    if id == WATER_SOURCE
                        && source.source_is_fixed_point(bx as i32, y, bz as i32)?
                    {
                        continue;
                    }
                    sink(source.position(bx as i32, y, bz as i32));
                }
            }
        }
        section += 1;
    }
    // 扫描范围至多 18×18 列 × 全高 384,spent 不可能超出 u32。
    debug_assert!(spent <= u32::MAX as u64);
    Ok((spent, done, section))
}

/// 执行重扫扫描并编码输出(坐标流 + summary)。
///
/// 扫描循环镜像 Go `enqueueChunkFluids` 的结构:区段循环前查额度 →
/// 均匀段捷径(非流体计 1;水源 + 区段级不动点计 1)→ 逐格循环(每格
/// 计 1,流体格产出,水源格过五邻不动点)。`done` 为假时调用方以
/// `spent` 重放记账可推出续扫区段(记账确定性)。
pub(crate) fn fluid_rescan(view: &RescanView) -> Vec<u8> {
    let mut output = Vec::new();
    let mut push = |position: [i32; 3]| {
        let mut entry = [0_u8; RESCAN_POSITION_BYTES];
        entry[0..4].copy_from_slice(&position[0].to_le_bytes());
        entry[4..8].copy_from_slice(&position[1].to_le_bytes());
        entry[8..12].copy_from_slice(&position[2].to_le_bytes());
        output.extend_from_slice(&entry);
    };
    let (spent, done, _) = rescan_scan(
        view,
        (view.x0, view.x1, view.z0, view.z1),
        view.start_section,
        view.budget,
        &mut push,
    )
    .unwrap_or_else(|_| {
        unreachable!("the parsed legacy view owns every coordinate the scan reads")
    });
    let mut tail = [0_u8; RESCAN_SUMMARY_BYTES];
    tail[0..4].copy_from_slice(&(spent as u32).to_le_bytes());
    tail[4] = u8::from(done);
    output.extend_from_slice(&tail);
    output
}

/// 测试助手:按 MFL1 布局手工拼装输入盒(本模块与 `ffi.rs` 的 FFI 测试
/// 共用,镜像 `fluid_eval::encode_eval_input` 的惯例)。
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// 测试专用「非作物实心方块」样本(协议稳定值,钉位见 `fluid_eval`)。
    pub(crate) const STONE: u16 = 2;

    /// 单个区段记录的内容:均匀值或 4096 格密集数据。
    enum SectionRecord {
        Uniform(u16),
        Dense(Vec<u16>),
    }

    pub(crate) struct RescanBox {
        pub center_x: i32,
        pub center_z: i32,
        pub x0: u16,
        pub x1: u16,
        pub z0: u16,
        pub z1: u16,
        pub start_section: u8,
        pub budget: u32,
        /// 刻意可改,用于构造违约输入。
        pub layout_version: u32,
        pub reserved: u8,
        sections: Vec<SectionRecord>,
        skirt: Vec<u16>,
        metadata: Vec<u8>,
    }

    impl RescanBox {
        /// 全实心默认盒:24 个均匀石段、石裙边、全均匀石元数据、全区块
        /// 列扫描(盒列 1..=16)、start_section=0、budget 充裕。
        pub(crate) fn new(center_x: i32, center_z: i32) -> Self {
            Self {
                center_x,
                center_z,
                x0: 1,
                x1: SECTION_SIZE as u16,
                z0: 1,
                z1: SECTION_SIZE as u16,
                start_section: 0,
                budget: 100_000,
                layout_version: RESCAN_LAYOUT_VERSION,
                reserved: 0,
                sections: (0..SECTIONS_PER_CHUNK)
                    .map(|_| SectionRecord::Uniform(STONE))
                    .collect(),
                skirt: vec![STONE; SKIRT_COLUMNS * WORLD_HEIGHT],
                metadata: [1, STONE as u8, 0]
                    .iter()
                    .copied()
                    .cycle()
                    .take(METADATA_BYTES)
                    .collect(),
            }
        }

        /// 把区段置为均匀。
        pub(crate) fn uniform_section(&mut self, section: usize, id: u16) {
            self.sections[section] = SectionRecord::Uniform(id);
        }

        /// 把区段置为密集并按 (lx, y16, lz) 填充。
        pub(crate) fn dense_section(
            &mut self,
            section: usize,
            fill: impl Fn(usize, usize, usize) -> u16,
        ) {
            let mut cells = Vec::with_capacity(SECTION_SIZE.pow(3));
            for y16 in 0..SECTION_SIZE {
                for lz in 0..SECTION_SIZE {
                    for lx in 0..SECTION_SIZE {
                        cells.push(fill(lx, y16, lz));
                    }
                }
            }
            self.sections[section] = SectionRecord::Dense(cells);
        }

        /// 在密集区段上改单格(区段须已转密集,否则视为夹具错误)。
        pub(crate) fn set_center_cell(
            &mut self,
            section: usize,
            lx: usize,
            y16: usize,
            lz: usize,
            id: u16,
        ) {
            let SectionRecord::Dense(cells) = &mut self.sections[section] else {
                panic!("set_center_cell 要求区段已是密集记录");
            };
            cells[lx + lz * SECTION_SIZE + y16 * SECTION_SIZE * SECTION_SIZE] = id;
        }

        /// 写裙边单格(bx/bz 为盒内局部列 0..=17)。
        pub(crate) fn set_skirt_cell(&mut self, bx: i32, y: usize, bz: i32, id: u16) {
            let column = skirt_column(bx, bz);
            self.skirt[column * WORLD_HEIGHT + y] = id;
        }

        /// 写邻区块元数据 (flag, id);(0,0) 是中心条目。
        pub(crate) fn set_meta(&mut self, dx: i32, dz: i32, section: usize, flag: u8, id: u16) {
            let offset = (chunk_meta_index(dx, dz) * SECTIONS_PER_CHUNK + section) * 3;
            self.metadata[offset] = flag;
            self.metadata[offset + 1..offset + 3].copy_from_slice(&id.to_le_bytes());
        }

        /// 编码为完整 MFL1 输入字节流。
        pub(crate) fn build(&self) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(
                RESCAN_HEADER_BYTES
                    + SECTIONS_PER_CHUNK * DENSE_SECTION_BYTES
                    + SKIRT_COLUMNS * SKIRT_COLUMN_BYTES
                    + METADATA_BYTES,
            );
            bytes.extend_from_slice(&self.layout_version.to_le_bytes());
            bytes.extend_from_slice(&self.center_x.to_le_bytes());
            bytes.extend_from_slice(&self.center_z.to_le_bytes());
            for value in [self.x0, self.x1, self.z0, self.z1] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.push(self.start_section);
            bytes.push(self.reserved);
            bytes.extend_from_slice(&self.budget.to_le_bytes());
            for section in &self.sections {
                match section {
                    SectionRecord::Uniform(id) => {
                        bytes.push(SECTION_KIND_UNIFORM);
                        bytes.push(0);
                        bytes.extend_from_slice(&id.to_le_bytes());
                    }
                    SectionRecord::Dense(cells) => {
                        bytes.push(SECTION_KIND_DENSE);
                        bytes.push(0);
                        for id in cells {
                            bytes.extend_from_slice(&id.to_le_bytes());
                        }
                    }
                }
            }
            for id in &self.skirt {
                bytes.extend_from_slice(&id.to_le_bytes());
            }
            bytes.extend_from_slice(&self.metadata);
            bytes
        }

        /// 解析并扫描,返回输出字节(测试期望输入必然合法)。
        pub(crate) fn run(&self) -> Vec<u8> {
            let bytes = self.build();
            let view = parse_rescan_input(&bytes).expect("测试盒必须是合法输入");
            fluid_rescan(&view)
        }
    }

    /// 解码输出尾部 summary 为 (spent, done)。
    pub(crate) fn decode_summary(output: &[u8]) -> (u32, bool) {
        let tail = &output[output.len() - RESCAN_SUMMARY_BYTES..];
        (
            u32::from_le_bytes(tail[0..4].try_into().expect("定长切片")),
            tail[4] == 1,
        )
    }

    /// 解码全部坐标为 (x, y, z)(二进制补码重读,与 Go 侧约定一致)。
    pub(crate) fn decode_positions(output: &[u8]) -> Vec<(i32, i32, i32)> {
        output[..output.len() - RESCAN_SUMMARY_BYTES]
            .chunks_exact(RESCAN_POSITION_BYTES)
            .map(|entry| {
                (
                    i32::from_le_bytes(entry[0..4].try_into().expect("定长切片")),
                    i32::from_le_bytes(entry[4..8].try_into().expect("定长切片")),
                    i32::from_le_bytes(entry[8..12].try_into().expect("定长切片")),
                )
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "fluid_rescan_tests.rs"]
mod tests;
