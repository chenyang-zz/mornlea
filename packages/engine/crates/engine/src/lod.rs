//! lod:确定性远环 LOD 壳生成(模块级核心,FFI 出口由任务 2.1 接线)。
//!
//! 对每个 tile(固定 4×4 chunk = 64×64 列)按 `lodStep` 列聚合为窗口:
//! 窗高取窗内列高 **max**(保守遮挡:矮列被高列挡住,远环绝不漏视到
//! "下方");材质取最高列的 worldgen 表层材质。同材质等高的相邻窗贪心
//! 合并为一个顶面 quad;相邻窗高度断差处由高侧窗口生成朝向断差方向的
//! 侧裙 quad——接缝在构造上不可能裂开(裙边永远补齐断差),无需
//! quadtree 式跨级缝合。
//!
//! 确定性契约:同 perm + 同 tile + 同步长 → 全平台逐位一致输出。窗口值
//! 完全由 worldgen 纯函数推导(复用 [`WorldgenParams`],本模块不重写
//! 噪声/高度公式);quad 流顺序由固定遍历序决定;编码只用整数小端字节。
//!
//! 海平面钳制(fluid × 远环,Ruling 22):worldgen 已在海平面
//! (`worldgen::SEA_LEVEL_Y`,y=64)及以下注水,海盆的固体地形低于 64、
//! 水面则与 64 齐平。若壳按固体地形高度出顶面,海盆会呈现为「干涸盆地」
//! ——与近环所见(一片水面)矛盾。因此固体顶面低于海平面的窗口把顶面
//! 高度钳到海平面、材质取水材质:钳制后所有水窗等高(恰好 64),构造上
//! 永远不会成为断差的高侧,水下侧裙无从产生也不必产生(水下从上方
//! 不可见);陆地与海交界处的裙边按钳制后高度生成——陆侧(> 64)正常
//! 发裙,跨度从 65 砌到陆侧地表,与近环岸线视觉一致。门控编码下
//! (water == air,即 Go 侧 `fluidEnabled` 关闭)钳制整体跳过,远环输出
//! 与注水门控引入前逐位一致。
//!
//! 坐标约定(与近环 quad 同源):`y` 为方块坐标,渲染可见面平面 = y+1;
//! 顶面 quad 覆盖方块列 [x, x+w) × [z, z+d);侧裙 `y` 为裙边最低方块行,
//! 竖直跨度 `d` 恰好衔接两侧地表平面(方块行 低侧 top+1 ..= 高侧 top)。

use crate::worldgen::{
    SEA_LEVEL_Y, WORLDGEN_HEADER_BYTES, WorldgenParams, parse_header, read_i32, read_u32,
};

/// tile 固定列数:4×4 chunk = 64×64 列,与 design 裁决一致。
pub(crate) const LOD_TILE_COLUMNS: i32 = 64;
/// 合法步长集合 {2,4,8};64 对三者均整除,窗口网格全局对齐(相邻 tile
/// 的窗口边界重合,跨 tile 断差才能由相邻 tile 独立补齐)。
const LOD_STEPS: [u32; 3] = [2, 4, 8];

/// LOD 壳入口输入字节数:与 `mornlea_worldgen_chunk` 完全一致的 `MGW1`
/// header(566)+ tile_x i32(566)+ tile_z i32(570)+ columns u32(574,
/// 必须等于 64)+ lod_step u32(578,合法值 2/4/8)。
pub(crate) const LOD_SHELL_INPUT_BYTES: usize = WORLDGEN_HEADER_BYTES + 16;
/// 输出流中单个壳 quad 的字节数,布局见 [`encode_shell`]。
pub(crate) const LOD_SHELL_QUAD_BYTES: usize = 20;

/// 顶面着色权重:天空光满档 × 法线朝向权重 1.0,量化为 255。
///
/// 设计裁决:远环不做光照传播,着色 = 天空光满档 × 法线朝向权重(斜坡
/// 的竖直墙视觉上变暗);昼夜 tint 由渲染侧统一计算,不内置第二套昼夜。
const SHADE_TOP: u8 = 255;
/// ±X 侧裙权重:0.6 × 255 = 153;与 ±Z 取不同权重以保留斜坡的方向立体感。
const SHADE_SIDE_X: u8 = 153;
/// ±Z 侧裙权重:0.8 × 255 = 204;数值约定俗成(顶 1.0 / Z 向 0.8 / X 向
/// 0.6),编码为常量后属于确定性契约的一部分。
const SHADE_SIDE_Z: u8 = 204;

/// 壳面朝向:远环只有顶面与四向侧裙,无底面(纯地表壳,不产生地下面)。
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum LodFace {
    /// 顶面,法线 +Y。
    Top = 0,
    /// 侧裙,法线 −X(裙边属于其东侧的高窗口)。
    NegX = 1,
    /// 侧裙,法线 +X(裙边属于其西侧的高窗口)。
    PosX = 2,
    /// 侧裙,法线 −Z。
    NegZ = 3,
    /// 侧裙,法线 +Z。
    PosZ = 4,
}

/// 远环壳 quad:世界坐标大四边形,不复用近环 section 的 4-bit 局部编码
/// (X/Y/Z 各 4 bit、W/H ≤16 装不下远环的世界坐标大 quad)。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LodQuad {
    /// 世界 X(block):顶面为覆盖区起始列;侧裙为裙边所在边界面的方块列
    /// (PosX 面 = x+1 平面,NegX 面 = x 平面)。
    pub x: i32,
    /// 世界 Z(block):顶面为覆盖区起始行;侧裙语义同 `x` 的 Z 向镜像。
    pub z: i32,
    /// 方块 Y:顶面为最高实心方块;侧裙为裙边最低方块行(低侧 top+1)。
    pub y: i32,
    /// 跨度(block):顶面 w = X 跨度(≤64);侧裙 w = 墙面水平跨度。
    pub w: u16,
    /// 跨度(block):顶面 d = Z 跨度(≤64);侧裙 d = 竖直跨度(断差块数)。
    pub d: u16,
    /// 面朝向。
    pub face: LodFace,
    /// 材质 ID(最高列 worldgen 表层材质)。
    pub material: u16,
    /// 着色权重(0..255)。
    pub shade: u8,
}

/// 单次 LOD 壳请求:worldgen 参数 + tile 原点(chunk 坐标)+ 步长。
pub(crate) struct LodShellRequest {
    /// worldgen 确定性输入(seed、材料表、perm 播种)。
    pub params: WorldgenParams,
    /// tile 原点 chunk 坐标 X(tile 覆盖 [tile_x*64, tile_x*64+64) 列)。
    pub tile_x: i32,
    /// tile 原点 chunk 坐标 Z。
    pub tile_z: i32,
    /// 列合并步长,已验证 ∈ {2,4,8}。
    pub step: u32,
}

/// 步长窗聚合结果:`top` 为窗内最高列高(截断到世界 Y 上界内),material
/// 为该列的 worldgen 表层材质;material == air 表示无地表窗口(生产
/// worldgen 高度域远离 Y 界不会出现,仅为空 tile 语义完备)。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LodWindow {
    top: i32,
    material: u16,
}

/// 窗口场:tile 内 N×N 窗口加边界外一圈,以全局窗口坐标 gi/gj ∈ −1..=N
/// 索引;边界外一圈只参与断差裙边比较,不产生顶面 quad。
///
/// Cells are borrowed from the caller (a reusable fixed sample buffer on the
/// warm path) and encoded as `[top, material as i32]` records; the field only
/// decodes them, so sampling never owns or reallocates window storage.
pub(crate) struct WindowField<'a> {
    step: i32,
    base_x: i32,
    base_z: i32,
    /// 每轴内部窗口数 N = 64/step。
    n: usize,
    /// (N+2)×(N+2) 个窗口,下标 (gj+1)*(N+2)+(gi+1)。
    cells: &'a [[i32; 2]],
}

impl WindowField<'_> {
    /// 取全局窗口坐标 (gi, gj) 处的窗口;调用方保证 ∈ −1..=N。
    fn window(&self, gi: i32, gj: i32) -> LodWindow {
        let record = self.cells[((gj + 1) as usize) * (self.n + 2) + (gi + 1) as usize];
        LodWindow {
            top: record[0],
            material: record[1] as u16,
        }
    }
}

/// 解析并校验 LOD 壳入口输入;任何违约(长度、header、列数、步长、tile
/// 原点乘 64 溢出)返回 None,由 FFI 层转为对应 status。
pub(crate) fn parse_lod_input(bytes: &[u8]) -> Option<LodShellRequest> {
    if bytes.len() != LOD_SHELL_INPUT_BYTES {
        return None;
    }
    let params = parse_header(bytes)?;
    let tile_x = read_i32(bytes, WORLDGEN_HEADER_BYTES);
    let tile_z = read_i32(bytes, WORLDGEN_HEADER_BYTES + 4);
    let columns = read_u32(bytes, WORLDGEN_HEADER_BYTES + 8);
    let step = read_u32(bytes, WORLDGEN_HEADER_BYTES + 12);
    if columns != LOD_TILE_COLUMNS as u32 || !LOD_STEPS.contains(&step) {
        return None;
    }
    // 越界 tile 拒绝:原点 × 64(base)是 tile 内一切世界坐标推导的基数。
    // 窗口场连同边界外一圈实际访问的坐标区间是 [base − 8, base + 64 + 7]
    // (边界环 gi = −1 按最大步长 8 向外扩;gi = n 的窗口起点是 base + 64,
    // 窗内列再 +step−1,step ≤ 8)。由于 base 是 64 的倍数而 step ≤ 8 < 64,
    // 在 64 倍数网格上 "base + 64 ≤ i32::MAX" 与 "base + 64 + step − 1 ≤
    // i32::MAX" 之间不存在格点,checked_add(64) 通过即隐含后者;负方向由
    // 对 base 本身的 checked_sub(8) 精确兜住最小访问 base − 8(注意不能与
    // 正向校验链式串联——那会错检 base + 56)。任一环节失败都说明该 tile
    // 无法在 i32 世界坐标内表示,由 FFI 层转为 INPUT。
    let max_step = LOD_STEPS[2] as i32;
    for tile in [tile_x, tile_z] {
        let base = tile.checked_mul(LOD_TILE_COLUMNS)?;
        base.checked_add(LOD_TILE_COLUMNS)?;
        base.checked_sub(max_step)?;
    }
    Some(LodShellRequest {
        params,
        tile_x,
        tile_z,
        step,
    })
}

/// Keep the first highest column in row-major order. Sample its material
/// from the same terrain column so the height noise is evaluated only once.
fn sample_window(params: &WorldgenParams, base_x: i32, base_z: i32, step: i32) -> LodWindow {
    let mut best = LodWindow {
        top: i32::MIN,
        material: params.materials.air,
    };
    let mut highest = [base_x, base_z];
    for lz in 0..step {
        for lx in 0..step {
            let wx = base_x + lx;
            let wz = base_z + lz;
            let mut column = params.column_at(wx, wz);
            if column.height > best.top {
                highest = [wx, wz];
                best = LodWindow {
                    top: column.height,
                    material: column.surface_block(),
                };
            }
        }
    }
    let mut best = clamp_window_to_sea_level(params, best);
    // The shell has no thin geometry. Tint the exposed ground without
    // lifting it by a full block or changing the ownership of skirts.
    if params.snow_layer.is_some()
        && best.material != params.materials.water
        && best.material != params.materials.air
        && params.snow_at_surface(highest[0], best.top, highest[1], best.material)
    {
        best.material = params.materials.snow;
    }
    best
}

/// 海平面钳制:有地表(top 哨兵已刷新)且固体顶面低于海平面的窗口,
/// 顶面钳到海平面、材质取水材质。
///
/// 为什么不区分「海盆」与「低地」:worldgen 的注水判定同样是
/// `y <= SEA_LEVEL_Y`,任何固体顶面低于海平面的窗口在该规则下必然被
/// 水覆盖到 64——壳与近环按同一规则推导,不存在第二条判定。空窗口
/// (哨兵未刷新)不钳制:把它变成水窗会让「无地表」语义(不出顶面、
/// 不出裙边)失效。门控编码(water == air,`fluidEnabled` 关闭)下
/// 钳制整体跳过——此时钳制只会把干涸盆地错误地变成 air 窗(远环出现
/// 洞),而正确的行为是保持门控引入前的逐位一致。
fn clamp_window_to_sea_level(params: &WorldgenParams, window: LodWindow) -> LodWindow {
    let m = &params.materials;
    if window.top != i32::MIN && window.top < SEA_LEVEL_Y && m.water != m.air {
        return LodWindow {
            top: SEA_LEVEL_Y,
            material: m.water,
        };
    }
    window
}

/// Sample the tile window field (plus a one-window halo) into the caller-owned sample buffer.
///
/// 边界外一圈只用于断差裙边的高侧判定:相邻 tile 以同一 worldgen 纯函数
/// 重算同一边界窗口,两侧逐位一致,因此跨 tile 断差恰由高侧 tile 独立
/// 补齐,不重复也不遗漏。
///
/// Exactly `(n+2)^2` records are written in the existing
/// `(gj+1)*(n+2)+(gi+1)` order as `[top, material as i32]`; the remaining
/// buffer slots stay untouched so one warm scratch serves every step size.
/// The returned field borrows the buffer for its whole lifetime, which keeps
/// sampling allocation-free on the warm path.
pub(crate) fn sample_field_into<'a>(
    params: &WorldgenParams,
    tile_x: i32,
    tile_z: i32,
    step: i32,
    cells: &'a mut [[i32; 2]; 1156],
) -> WindowField<'a> {
    let n = (LOD_TILE_COLUMNS / step) as usize;
    let base_x = tile_x * LOD_TILE_COLUMNS;
    let base_z = tile_z * LOD_TILE_COLUMNS;
    for gj in -1..=(n as i32) {
        for gi in -1..=(n as i32) {
            let window = sample_window(params, base_x + gi * step, base_z + gj * step, step);
            cells[((gj + 1) as usize) * (n + 2) + (gi + 1) as usize] =
                [window.top, i32::from(window.material)];
        }
    }
    WindowField {
        step,
        base_x,
        base_z,
        n,
        cells,
    }
}

/// Walk the window field emitting the shell quad stream: greedy top-face merge first, then X- and Z-direction cliff skirts.
///
/// quad 顺序属于确定性契约:顶面按 Z 外、X 内的行主序贪心生长(先沿 X
/// 扩宽、再沿 Z 扩深,与近环 greedy 同策略);裙边 X 向先于 Z 向,均按
/// 行主序遍历窗口对。合并键 = (top, material):等高同材质才合并,顶面
/// 着色恒为满档,不参与键。
///
/// Every quad is handed to `emit` in that fixed order. The walk always runs to
/// completion and reports no count; the emitter mirrors the tree visitor's
/// `bool` signature and callers count the emissions they accept. The claimed
/// mask is the only allocation and stays local to one walk.
pub(crate) fn visit_lod_shell(
    field: &WindowField<'_>,
    air: u16,
    mut emit: impl FnMut(LodQuad) -> bool,
) {
    let n = field.n;
    let step = field.step;

    // 顶面贪心合并:claimed 标记防止跨 quad 重复覆盖;无地表窗口(air)
    // 既不作为起点也不可被并入,天然成为合并屏障。
    let mut claimed = vec![false; n * n];
    for j in 0..n {
        for i in 0..n {
            if claimed[j * n + i] {
                continue;
            }
            let key = field.window(i as i32, j as i32);
            if key.material == air {
                continue;
            }
            let mut width = 1;
            while i + width < n
                && !claimed[j * n + i + width]
                && field.window((i + width) as i32, j as i32) == key
            {
                width += 1;
            }
            let mut depth = 1;
            'grow: while j + depth < n {
                for k in 0..width {
                    let index = (j + depth) * n + i + k;
                    if claimed[index] || field.window((i + k) as i32, (j + depth) as i32) != key {
                        break 'grow;
                    }
                }
                depth += 1;
            }
            for dj in 0..depth {
                for di in 0..width {
                    claimed[(j + dj) * n + i + di] = true;
                }
            }
            emit(LodQuad {
                x: field.base_x + (i as i32) * step,
                z: field.base_z + (j as i32) * step,
                y: key.top,
                w: (width * step as usize) as u16,
                d: (depth * step as usize) as u16,
                face: LodFace::Top,
                material: key.material,
                shade: SHADE_TOP,
            });
        }
    }

    // X 向断差:窗口对 (g, g+1) 覆盖全部内部相邻对与 tile 西/东边界对
    // (g = −1 与 g = N−1);只有高侧在 tile 内才由本 tile 出裙边。
    for j in 0..n {
        for g in -1..(n as i32) {
            let a = field.window(g, j as i32);
            let b = field.window(g + 1, j as i32);
            if a.material == air || b.material == air {
                continue;
            }
            // 两窗共享的 X 边界(方块列坐标):a 东缘平面 = x+1,b 西缘
            // 平面 = x,二者指向同一位置。
            let edge_x = field.base_x + (g + 1) * step;
            let z = field.base_z + (j as i32) * step;
            if a.top > b.top && g >= 0 {
                emit(LodQuad {
                    x: edge_x - 1,
                    z,
                    y: b.top + 1,
                    w: step as u16,
                    d: (a.top - b.top) as u16,
                    face: LodFace::PosX,
                    material: a.material,
                    shade: SHADE_SIDE_X,
                });
            } else if b.top > a.top && g + 1 < n as i32 {
                emit(LodQuad {
                    x: edge_x,
                    z,
                    y: a.top + 1,
                    w: step as u16,
                    d: (b.top - a.top) as u16,
                    face: LodFace::NegX,
                    material: b.material,
                    shade: SHADE_SIDE_X,
                });
            }
        }
    }

    // Z 向断差:与 X 向镜像,裙边 shade 取 ±Z 档以保留方向立体感。
    for i in 0..n {
        for g in -1..(n as i32) {
            let a = field.window(i as i32, g);
            let b = field.window(i as i32, g + 1);
            if a.material == air || b.material == air {
                continue;
            }
            let edge_z = field.base_z + (g + 1) * step;
            let x = field.base_x + (i as i32) * step;
            if a.top > b.top && g >= 0 {
                emit(LodQuad {
                    x,
                    z: edge_z - 1,
                    y: b.top + 1,
                    w: step as u16,
                    d: (a.top - b.top) as u16,
                    face: LodFace::PosZ,
                    material: a.material,
                    shade: SHADE_SIDE_Z,
                });
            } else if b.top > a.top && g + 1 < n as i32 {
                emit(LodQuad {
                    x,
                    z: edge_z,
                    y: a.top + 1,
                    w: step as u16,
                    d: (b.top - a.top) as u16,
                    face: LodFace::NegZ,
                    material: b.material,
                    shade: SHADE_SIDE_Z,
                });
            }
        }
    }
}

/// Collect the shell quad stream for a window field: thin test collector, ordering semantics live entirely in [`visit_lod_shell`].
#[cfg(test)]
fn build_shell(field: &WindowField<'_>, air: u16) -> Vec<LodQuad> {
    let mut quads = Vec::new();
    visit_lod_shell(field, air, |quad| {
        quads.push(quad);
        true
    });
    quads
}

/// 生产入口:解析后的请求 → 壳 quad 流(世界坐标,顺序确定)。
#[cfg(test)]
pub(crate) fn lod_shell(request: &LodShellRequest) -> Vec<LodQuad> {
    let mut cells = [[0i32; 2]; 1156];
    let field = sample_field_into(
        &request.params,
        request.tile_x,
        request.tile_z,
        request.step as i32,
        &mut cells,
    );
    build_shell(&field, request.params.materials.air)
}

/// 把壳 quad 流追加编码为稳定字节流(LE),供 FFI 出口直接拷贝给调用方。
///
/// 单 quad 20 字节:x i32(0)| z i32(4)| y i32(8)| w u16(12)| d u16(14)|
/// face u8(16,取值见 [`LodFace`])| material u16(17)| shade u8(19)。
/// material 落在非对齐偏移,逐字节写入不做对齐假设。
pub(crate) fn encode_shell(quads: &[LodQuad], out: &mut Vec<u8>) {
    out.reserve(quads.len() * LOD_SHELL_QUAD_BYTES);
    for quad in quads {
        out.extend_from_slice(&quad.x.to_le_bytes());
        out.extend_from_slice(&quad.z.to_le_bytes());
        out.extend_from_slice(&quad.y.to_le_bytes());
        out.extend_from_slice(&quad.w.to_le_bytes());
        out.extend_from_slice(&quad.d.to_le_bytes());
        out.push(quad.face as u8);
        out.extend_from_slice(&quad.material.to_le_bytes());
        out.push(quad.shade);
    }
}

#[cfg(test)]
#[path = "lod_tests.rs"]
mod tests;
