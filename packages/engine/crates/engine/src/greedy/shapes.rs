use super::*;

/// is_plant 报告一格是不是植物，判据是它的 material 落在植物区间。
///
/// 取 face 0 的 material 即可：植物六个面共用同一层（交叉斜面没有"朝向"），
/// Go 侧 `assets.Registry.Material` 对作物的全部 face 返回同一个 `LayerWheatN`。
pub(super) fn is_plant<A: MeshAccess>(access: &A, id: u16) -> bool {
    matches!(access.material(id, 0), Some(material) if plant_material(material))
}

/// mesh_plants emits the cross quads for every plant cell in the section.
///
/// 植物格的六个轴向面已经被上面的循环挡掉了——出面规则的唯一真值源是 Go 的
/// `assets.Registry.FaceVisible`，它对作物一律返回 false，烘焙进可见性位图后
/// Rust 这边连 mask 都不会写进去。于是这里是植物几何的**全部**来源。
///
/// 三条规则：
///
///  - **每格恰好 4 条**（两条对角线 × 正反两面），`w = h = 1`、不参与贪心合并。
///    合并后 `w`/`h` 那 8 bit 已被正背标志占用，尺寸再也表达不出来；而且交叉斜面
///    的形状是逐格的，合并等于把相邻两株抹成一片更大的斜板。
///  - **光照取正上方相邻格 `(x, y+1, z)`**。交叉斜面长在方块内部，没有"相邻空气面"
///    可采——轴向面采的是 `p + step` 那一格，植物根本不出轴向面。取上方格既是
///    `plant-visual-presentation` 的明文规则，也让露天作物直接拿到满天空光 15：
///    植物自身那格在列顶图里就是列顶，`sky_light` 判的是"严格高于列顶"，因此
///    该格自身恒为 0，只有它上方那格才是 15。
///  - **AO 记满**（`0xff`，四角均无遮蔽）。AO 的计算前提是"面贴在方块表面、四周
///    有共面邻居"，交叉斜面两者都不满足，硬算只会得到与视角无关的脏阴影。
///
/// 枚举次序是 `y → z → x`（与区段方块的存储次序一致），保证输出确定。
pub(super) fn mesh_plants<A: MeshAccess, S: QuadStage>(
    access: &A,
    light: &LightScratch<'_>,
    stage: &mut S,
) -> Result<(), S::Error> {
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                let id = access.block(x, y, z);
                // 空气早退：绝大多数格是空气，先挡掉能省下一次 registry 二分。
                if id == access.air_id() || !is_plant(access, id) {
                    continue;
                }
                let Some(material) = access.material(id, 0) else {
                    continue;
                };
                let light_above = light.at(x, y + 1, z);
                for (face, back) in PLANT_QUADS {
                    stage.push(Quad {
                        x: x as u8,
                        y: y as u8,
                        z: z as u8,
                        w: 1,
                        h: 1,
                        face,
                        material,
                        ao: 0xff,
                        light: light_above,
                        corners: [0; 4],
                        back,
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// cell_height 返回一格流体的 4-bit 高度原值，非流体返回 `None`。
///
/// 规则（design D2，全整数、无浮点）：
///
/// - 上方也是流体 → 取满格 `FULL_FLUID_HEIGHT`（15），使水柱内部无斜面、与上格无缝；
/// - 否则取 registry 里烘焙好的 `h_raw`（Go 侧 `14 - level`，源 14、最弱 7）。
pub(super) fn cell_height<A: MeshAccess>(access: &A, x: i32, y: i32, z: i32) -> Option<u8> {
    let raw = access.fluid_height(access.block(x, y, z))?;
    if access.fluid_height(access.block(x, y + 1, z)).is_some() {
        return Some(FULL_FLUID_HEIGHT);
    }
    Some(raw)
}

/// corner_height 返回顶点格 `(vx, vz)` 在第 `y` 层上的 4-bit 角高度。
///
/// 一个顶点被四列共享：`(vx-1,vz-1) (vx,vz-1) (vx-1,vz) (vx,vz)`。角高度取其中
/// **流体格** `h_raw` 的整数平均（向下取整）；四格中任一格上方也是流体则直接取满格
/// 15。整除是唯一的算术，**不引入任何浮点**（spec：呈现不得引入浮点不确定性）。
///
/// 因为结果只由顶点坐标决定，两个水平相邻的流体格在共享边上必然读出同一个值，
/// 斜面于是天然连续。四格全非流体时返回 0，调用方只在流体格上调用它，不会命中。
pub(super) fn corner_height<A: MeshAccess>(access: &A, vx: i32, y: i32, vz: i32) -> u8 {
    let mut sum = 0_u32;
    let mut count = 0_u32;
    for (dx, dz) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
        let Some(height) = cell_height(access, vx + dx, y, vz + dz) else {
            continue;
        };
        if height == FULL_FLUID_HEIGHT {
            return FULL_FLUID_HEIGHT;
        }
        sum += u32::from(height);
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    (sum / count) as u8
}

/// fluid_corners 求一个流体面四个顶点的高度原值，顺序见 `Quad::corners`。
///
/// 只有落在该格顶面那一层（世界 y == `p[1] + 1`）的顶点才带高度；侧面的两个下顶点
/// 与底面的四个顶点都在方块底面，语义上高度为 0。顶面四角全部带高度，底面全 0
/// 因而按普通 1×1 quad 打包——它本来就是平的，没有可插值的东西。
pub(super) fn fluid_corners<A: MeshAccess>(
    access: &A,
    p: [i32; 3],
    face: Face,
    axis: usize,
    u: usize,
    v: usize,
) -> [u8; 4] {
    let mut corners = [0; 4];
    for (index, [du, dv]) in [[-1, -1], [1, -1], [1, 1], [-1, 1]].into_iter().enumerate() {
        let mut vertex = p;
        // 正方向面贴在方块的 +1 边，负方向面贴在 0 边。
        vertex[axis] += i32::from((face as u8) & 1);
        vertex[u] += (du + 1) / 2;
        vertex[v] += (dv + 1) / 2;
        if vertex[1] == p[1] + 1 {
            corners[index] = corner_height(access, vertex[0], p[1], vertex[2]);
        }
    }
    corners
}

/// short_block_corners 求一个非满格短方块的面四个顶点的高度原值，顺序见
/// `Quad::corners`。
///
/// 形状与 `fluid_corners` 一致：只有落在该格顶层（世界 y == `p[1] + 1`）的顶点
/// 才带高度——于是顶面四角全下沉、四个侧面上缘两角下沉、底面四角为 0，
/// 与短方块的碰撞盒（底面整格、顶面 (h_raw+1)/16）逐面一致。
///
/// 与流体的差异：不走 `corner_height` 邻域平均，直接采用 registry 常量
/// `raw`。短方块是刚体方块，相邻同类格的高度由 registry 保证恒等，不存在
/// 需要插值的斜面；这也天然规避了流体规则里「上方也是流体则取满格 15」的
/// 污染——贴着上方方块的耕地不会被错误拉平。
pub(super) fn short_block_corners(
    p: [i32; 3],
    face: Face,
    axis: usize,
    u: usize,
    v: usize,
    raw: u8,
) -> [u8; 4] {
    let mut corners = [0; 4];
    for (index, [du, dv]) in [[-1, -1], [1, -1], [1, 1], [-1, 1]].into_iter().enumerate() {
        let mut vertex = p;
        // 正方向面贴在方块的 +1 边，负方向面贴在 0 边。
        vertex[axis] += i32::from((face as u8) & 1);
        vertex[u] += (du + 1) / 2;
        vertex[v] += (dv + 1) / 2;
        if vertex[1] == p[1] + 1 {
            corners[index] = raw;
        }
    }
    corners
}
