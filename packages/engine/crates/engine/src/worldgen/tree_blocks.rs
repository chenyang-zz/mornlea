use super::*;

/// 运行时树形几何的输入字节数。
pub(crate) const TREE_BLOCKS_INPUT_BYTES: usize = 28;
/// 输入布局版本,唯一合法值。
pub(crate) const TREE_BLOCKS_LAYOUT: u32 = 1;
/// 单条记录字节数。
pub(crate) const TREE_BLOCKS_RECORD_BYTES: usize = 8;
/// 输出头部字节数:`count u32`。
pub(crate) const TREE_BLOCKS_COUNT_BYTES: usize = 4;
/// 输出静态最大字节数:头部 + 记录上限 × 单条长度。
pub(crate) const TREE_BLOCKS_MAX_OUTPUT_BYTES: usize =
    TREE_BLOCKS_COUNT_BYTES + TREE_BLOCKS_MAX_RECORDS * TREE_BLOCKS_RECORD_BYTES;
/// 根坐标 Y 的上界(含)。最坏普通橡树高 7、顶格在 `root_y + 8`,因此根格
/// 必须低到让最坏几何完整落在 `[WORLD_MIN_Y, WORLD_MAX_Y)` 内;不满足即
/// 按输入越界拒绝,而不是返回被截断的几何。
const TREE_BLOCKS_MAX_ROOT_Y: i32 = WORLD_MAX_Y - 9;

/// 运行时树形几何请求:世界种子与树苗根坐标。
pub(crate) struct TreeBlocksRequest {
    pub seed: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// 运行时树形几何的一条记录:相对根坐标的偏移与方块编号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeBlock {
    pub dx: i8,
    pub dy: i8,
    pub dz: i8,
    pub block: u16,
}

/// 解析运行时树形几何输入;任何违约返回 None(FFI 层转为 StatusInput)。
///
/// 校验项:长度精确等于 28、magic `MTB1`、layout 等于 1、根坐标 Y 落在
/// `[WORLD_MIN_Y, TREE_BLOCKS_MAX_ROOT_Y]`,以及 X/Z 的 ±2 邻域不越出 i32
/// 值域(否则几何坐标加法会回绕)。X/Z 本身无世界边界约束——它们只参与
/// 哈希,几何偏移与绝对坐标无关。
pub(crate) fn parse_tree_blocks_input(bytes: &[u8]) -> Option<TreeBlocksRequest> {
    if bytes.len() != TREE_BLOCKS_INPUT_BYTES
        || &bytes[0..4] != b"MTB1"
        || read_u32(bytes, 4) != TREE_BLOCKS_LAYOUT
    {
        return None;
    }
    let request = TreeBlocksRequest {
        seed: read_i64(bytes, 8),
        x: read_i32(bytes, 16),
        y: read_i32(bytes, 20),
        z: read_i32(bytes, 24),
    };
    // 几何要取根 ±2 的水平邻域;坐标贴近 i32 边界时加法会回绕,回绕后的
    // 坐标虽然仍是合法 i32,却已经不是调用方给的那棵树,按越界坐标拒绝。
    let neighborhood_fits = request.x.checked_add(2).is_some()
        && request.x.checked_sub(2).is_some()
        && request.z.checked_add(2).is_some()
        && request.z.checked_sub(2).is_some();
    let fits_world_height = (WORLD_MIN_Y..=TREE_BLOCKS_MAX_ROOT_Y).contains(&request.y);
    (neighborhood_fits && fits_world_height).then_some(request)
}

/// 由 `TREE_BLOCKS_SALT` 从 (世界种子, 根坐标) 派生普通橡树参数。
///
/// 高度取 `5 + hash % 3`(5..7),蓬松位取另一段位域;珍异与分杈恒关,
/// 因此层形只走 `oak_tree_block_at` 的普通档。
fn runtime_oak_tree(request: &TreeBlocksRequest) -> OakTree {
    let hash = ore_hash(
        request.seed,
        request.x,
        request.y,
        request.z,
        TREE_BLOCKS_SALT,
    );
    OakTree {
        root_x: request.x,
        root_y: request.y,
        root_z: request.z,
        height: (5 + hash % 3) as i32,
        fluffy: (hash >> 3) & 1 == 1,
        rare: false,
        branch_count: 0,
        branch_dir: [0, 0],
    }
}

/// 计算运行时树形几何:相对根坐标的方块偏移列表,根格自身为树干底。
///
/// 层形复用 `oak_tree_block_at` 的普通档(`rare = false`、`branch_count = 0`),
/// 与世界生成的树冠共用同一份实现,不产生珍异巨树或分杈。遍历序固定为
/// dy 外层、dz 中层、dx 内层,记录顺序因此完全由输入决定。
///
/// Traverse runtime tree block geometry and emit each block in dy/dz/dx order.
///
/// Returns None if the emitter returns false or the 128-record bound is exceeded.
pub(crate) fn visit_tree_blocks(
    request: &TreeBlocksRequest,
    mut emit: impl FnMut(TreeBlock) -> bool,
) -> Option<usize> {
    let tree = runtime_oak_tree(request);
    let materials = Materials::RUNTIME_TREE;
    let mut count = 0;
    for dy in 0..=tree.height + 1 {
        for dz in -2..=2 {
            for dx in -2..=2 {
                let block = oak_tree_block_at(
                    &tree,
                    &materials,
                    request.x + dx,
                    request.y + dy,
                    request.z + dz,
                );
                if block == materials.air {
                    continue;
                }
                if count == TREE_BLOCKS_MAX_RECORDS {
                    return None;
                }
                let item = TreeBlock {
                    dx: dx as i8,
                    dy: dy as i8,
                    dz: dz as i8,
                    block,
                };
                if !emit(item) {
                    return None;
                }
                count += 1;
            }
        }
    }
    Some(count)
}

/// Compute runtime tree block geometry: offsets relative to the root coordinate.
pub(crate) fn tree_blocks(request: &TreeBlocksRequest) -> Option<Vec<TreeBlock>> {
    let mut records = Vec::with_capacity(TREE_BLOCKS_MAX_RECORDS);
    let count = visit_tree_blocks(request, |record| {
        records.push(record);
        true
    })?;
    debug_assert_eq!(records.len(), count);
    Some(records)
}

/// 把树形几何编码为输出布局:`count u32` LE 加每条 8 字节记录。
///
/// 保留字节恒写 0,保证输出字节完全由输入决定。
pub(crate) fn encode_tree_blocks(records: &[TreeBlock], out: &mut [u8]) {
    debug_assert_eq!(
        out.len(),
        TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES
    );
    out[0..4].copy_from_slice(&(records.len() as u32).to_le_bytes());
    for (index, record) in records.iter().enumerate() {
        let offset = TREE_BLOCKS_COUNT_BYTES + index * TREE_BLOCKS_RECORD_BYTES;
        out[offset] = record.dx as u8;
        out[offset + 1] = record.dy as u8;
        out[offset + 2] = record.dz as u8;
        out[offset + 3] = 0;
        out[offset + 4..offset + 6].copy_from_slice(&record.block.to_le_bytes());
        out[offset + 6..offset + 8].fill(0);
    }
}

// ---- ABI 编码常量与解析 ----
//
// 两个 worldgen 入口共用 magic `MGW1` 的 566 字节 header:
// magic(4) + layout version(4) + seed(8) + min_y(4) + max_y(4) +
// 材料表 15×u16(30) + perm 512×u8(512)。
//
// engine ABI v4 把材料表从 13 项扩到 14 项(末项 water),当时新增的 u16
// 正当占用 v3 预留的 reserved 槽(偏移 50),header 总长不变,但布局语义
// 确实变了,因此 layout version 1 → 2——它是独立于 ABI 版本号的带内第二道
// 混装防线。engine ABI v10 再把材料表从 14 项扩到 15 项(末项 short_grass,
// 位于偏移 52,perm 后移到偏移 54),header 564 → 566 字节,layout 2 → 3。
//
// **不再保留空槽是刻意选择,不是漏了**:新增一个 reserved 槽本身就要把 perm
// 往后挪,而 reserved 的意义是推迟这个代价、不是提前支付;何况下一次扩字段
// 必然同样改动材料表布局、必然升 ABI 版本,而 ABI 版本号每次调用都校验,
// 混装在那一步就被挡住。空槽在一个本来就不兼容的版本里买不到兼容性。
// chunk 入口追加 chunk_x/chunk_z(8);probe 入口追加 record_count(4) 与
// 每条 16 字节的查询记录(mode + wx/wy/wz)。
