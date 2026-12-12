use super::*;

/// 解析后的输入视图:全部访问只读原始字节,不复制区段数据。
pub(crate) struct RescanView<'a> {
    pub(super) bytes: &'a [u8],
    /// 每区段记录的起始偏移。
    pub(super) section_offsets: [usize; SECTIONS_PER_CHUNK],
    /// 均匀区段的 uniform_id;密集区段为 `None`。
    pub(super) section_uniform: [Option<u16>; SECTIONS_PER_CHUNK],
    pub(super) skirt_offset: usize,
    pub(super) metadata_offset: usize,
    pub(super) center_x: i32,
    pub(super) center_z: i32,
    pub(super) x0: usize,
    pub(super) x1: usize,
    pub(super) z0: usize,
    pub(super) z1: usize,
    pub(super) start_section: usize,
    pub(super) budget: u32,
}

/// 元数据表的 (dx,dz) → 区块序映射:中心、(-1,-1)、(0,-1)、(1,-1)、
/// (-1,0)、(1,0)、(-1,1)、(0,1)、(1,1)。只被内部固定方向调用。
pub(crate) fn chunk_meta_index(dx: i32, dz: i32) -> usize {
    match (dx, dz) {
        (0, 0) => 0,
        (-1, -1) => 1,
        (0, -1) => 2,
        (1, -1) => 3,
        (-1, 0) => 4,
        (1, 0) => 5,
        (-1, 1) => 6,
        (0, 1) => 7,
        (1, 1) => 8,
        _ => unreachable!("元数据表只覆盖 3×3 邻域的固定方向"),
    }
}

/// 盒内局部列 (bx,bz) → 裙边列序:四边主序 (x=-1,z=0..15)、(x=16,
/// z=0..15)、(z=-1,x=0..15)、(z=16,x=0..15),随后四角 (-1,-1)/(16,-1)/
/// (-1,16)/(16,16)。角列只是布局定长的一部分:五邻偏移无对角,重扫
/// 永远不会读角列。
pub(crate) fn skirt_column(bx: i32, bz: i32) -> usize {
    match (bx, bz) {
        (0, 1..=16) => (bz - 1) as usize,
        (17, 1..=16) => SECTION_SIZE + (bz - 1) as usize,
        (1..=16, 0) => 2 * SECTION_SIZE + (bx - 1) as usize,
        (1..=16, 17) => 3 * SECTION_SIZE + (bx - 1) as usize,
        (0, 0) => 4 * SECTION_SIZE,
        (17, 0) => 4 * SECTION_SIZE + 1,
        (0, 17) => 4 * SECTION_SIZE + 2,
        (17, 17) => 4 * SECTION_SIZE + 3,
        _ => unreachable!("盒内局部列必须在 0..=17"),
    }
}

/// Dense section cell index for one box cell: `x + z*16 + y16*256` with x
/// fastest, the section-record order the MFL1 wire layout pins. Kept beside
/// `skirt_column` so every reader shares one index rule.
pub(crate) fn section_cell_index(bx: i32, y: i32, bz: i32) -> usize {
    (bx - 1) as usize
        + (bz - 1) as usize * SECTION_SIZE
        + y as usize % SECTION_SIZE * SECTION_SIZE * SECTION_SIZE
}

/// Box cell to world position: x/z use the center chunk's `×16` base (box
/// column 1 is local 0) and y uses `core.MinY`. The legacy byte encoder and
/// the typed provider both route through here so their coordinates cannot
/// drift apart.
pub(crate) fn box_to_world(center: [i32; 2], bx: i32, y: i32, bz: i32) -> [i32; 3] {
    [
        center[0] * SECTION_SIZE as i32 + bx - 1,
        y + WORLD_MIN_Y,
        center[1] * SECTION_SIZE as i32 + bz - 1,
    ]
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// 读元数据表 (chunk, section) 的均匀值;flag=0(非均匀)返回 `None`。
/// 输入已通过 `parse_rescan_input` 校验,索引必定在界内。
pub(super) fn metadata_uniform(
    bytes: &[u8],
    metadata_offset: usize,
    chunk: usize,
    section: usize,
) -> Option<u16> {
    let offset = metadata_offset + (chunk * SECTIONS_PER_CHUNK + section) * 3;
    if bytes[offset] == METADATA_NON_UNIFORM {
        None
    } else {
        Some(read_u16(bytes, offset + 1))
    }
}

/// 解析并校验 MFL1 输入;任何违约(长度、layout_version、reserved、
/// start_section、区域界、区段记录 kind/pad、总长度、元数据 flag/id、
/// 中心区块坐标溢出)返回 `None`,由 FFI 层转为 `MORNLEA_STATUS_INPUT`。
pub(crate) fn parse_rescan_input(bytes: &[u8]) -> Option<RescanView<'_>> {
    if bytes.len() < RESCAN_HEADER_BYTES {
        return None;
    }
    if read_u32(bytes, 0) != RESCAN_LAYOUT_VERSION || bytes[21] != 0 {
        return None;
    }
    let center_x = read_i32(bytes, 4);
    let center_z = read_i32(bytes, 8);
    let x0 = read_u16(bytes, 12);
    let x1 = read_u16(bytes, 14);
    let z0 = read_u16(bytes, 16);
    let z1 = read_u16(bytes, 18);
    let start_section = bytes[20];
    let budget = read_u32(bytes, 22);
    if start_section as usize >= SECTIONS_PER_CHUNK {
        return None;
    }
    // 扫描区域是盒内局部列闭区间;布局域含裙边(0 与 17),生产调用方
    // (Go 五段平面)只会传中心列 1..=16,但布局本身不收紧。
    if x0 > x1 || x1 as usize >= BOX_COLUMNS || z0 > z1 || z1 as usize >= BOX_COLUMNS {
        return None;
    }
    // 世界坐标与裙边读都以 center×16 为基数;基数或 [−1, 16] 偏移溢出
    // i32 的区块无法在本 kernel 内表示,按输入违约拒绝(镜像 lod 对越界
    // tile 的处理)。
    for center in [center_x, center_z] {
        let base = center.checked_mul(SECTION_SIZE as i32)?;
        base.checked_add(BOX_COLUMNS as i32 - 2)?;
        base.checked_sub(1)?;
    }

    // 24 条区段记录:kind 决定记录长度,记录间紧密排列。
    let mut section_offsets = [0_usize; SECTIONS_PER_CHUNK];
    let mut section_uniform: [Option<u16>; SECTIONS_PER_CHUNK] = [None; SECTIONS_PER_CHUNK];
    let mut offset = RESCAN_HEADER_BYTES;
    for section in 0..SECTIONS_PER_CHUNK {
        if bytes.len() < offset + 2 {
            return None;
        }
        let kind = bytes[offset];
        if bytes[offset + 1] != 0 {
            return None;
        }
        section_offsets[section] = offset;
        match kind {
            SECTION_KIND_UNIFORM => {
                if bytes.len() < offset + UNIFORM_SECTION_BYTES {
                    return None;
                }
                section_uniform[section] = Some(read_u16(bytes, offset + 2));
                offset += UNIFORM_SECTION_BYTES;
            }
            SECTION_KIND_DENSE => {
                let end = offset.checked_add(DENSE_SECTION_BYTES)?;
                if bytes.len() < end {
                    return None;
                }
                offset = end;
            }
            _ => return None,
        }
    }

    // 裙边与元数据表的总长是固定剩余量:输入必须精确到字节。
    let skirt_offset = offset;
    let metadata_offset = skirt_offset.checked_add(SKIRT_COLUMNS * SKIRT_COLUMN_BYTES)?;
    if bytes.len() != metadata_offset.checked_add(METADATA_BYTES)? {
        return None;
    }
    // 元数据表:flag 只允许 0/1,flag=0(非均匀)时 id 必须为 0。
    for record in bytes[metadata_offset..].chunks_exact(3) {
        let flag = record[0];
        let id = u16::from_le_bytes([record[1], record[2]]);
        if flag > 1 || (flag == METADATA_NON_UNIFORM && id != 0) {
            return None;
        }
    }

    Some(RescanView {
        bytes,
        section_offsets,
        section_uniform,
        skirt_offset,
        metadata_offset,
        center_x,
        center_z,
        x0: x0 as usize,
        x1: x1 as usize,
        z0: z0 as usize,
        z1: z1 as usize,
        start_section: start_section as usize,
        budget,
    })
}

impl<'a> RescanView<'a> {
    /// 读盒内单格(bx、bz ∈ 0..=17,y ∈ 0..384);调用方保证范围内。
    pub(super) fn box_cell(&self, bx: i32, y: i32, bz: i32) -> u16 {
        debug_assert!((0..BOX_COLUMNS as i32).contains(&bx));
        debug_assert!((0..BOX_COLUMNS as i32).contains(&bz));
        debug_assert!((0..WORLD_HEIGHT as i32).contains(&y));
        if (1..=SECTION_SIZE as i32).contains(&bx) && (1..=SECTION_SIZE as i32).contains(&bz) {
            let section = y as usize / SECTION_SIZE;
            match self.section_uniform[section] {
                Some(id) => id,
                None => {
                    let base = self.section_offsets[section] + 2;
                    let index = section_cell_index(bx, y, bz);
                    read_u16(self.bytes, base + index * 2)
                }
            }
        } else {
            let column = skirt_column(bx, bz);
            read_u16(
                self.bytes,
                self.skirt_offset + column * SKIRT_COLUMN_BYTES + y as usize * 2,
            )
        }
    }

    /// 镜像 Go `fluidRescanBlockAt`:世界 y 越界读 Barrier;盒内读中心
    /// 区段数据或裙边列。Go 侧「chunk 未就绪读 Barrier」由编码方用
    /// Barrier 裙边表达,kernel 不感知就绪状态。
    pub(super) fn block_at(&self, bx: i32, y: i32, bz: i32) -> u16 {
        if y < 0 || y >= WORLD_HEIGHT as i32 {
            return BARRIER;
        }
        self.box_cell(bx, y, bz)
    }
}
