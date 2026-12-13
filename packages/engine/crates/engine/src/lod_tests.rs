use super::{
    LOD_SHELL_INPUT_BYTES, LOD_SHELL_QUAD_BYTES, LodFace, LodQuad, LodShellRequest, LodWindow,
    WindowField, build_shell, clamp_window_to_sea_level, encode_shell, lod_shell, parse_lod_input,
    sample_field_into, sample_window,
};
use crate::worldgen::{Materials, SEA_LEVEL_Y, WORLD_MAX_Y, WorldgenParams};

/// 测试材料表:与 worldgen 测试同款,取值互异即可。
fn materials() -> Materials {
    materials_with_water(13)
}

/// 指定 water 编号的测试材料表:恒等表 0..=12 + water + short_grass(14);
/// 传 water=0(= air)即 fluidEnabled 关闭的门控编码,用于断言钳制的
/// 门控跳过。short_grass 只影响 worldgen 装饰层,LOD 不得消费它。
fn materials_with_water(water: u16) -> Materials {
    Materials {
        air: 0,
        stone: 1,
        dirt: 2,
        grass: 3,
        bedrock: 4,
        snow: 5,
        sand: 6,
        clay: 7,
        gravel: 8,
        iron_ore: 9,
        coal_ore: 10,
        oak_log: 11,
        leaves: 12,
        water,
        short_grass: 14,
    }
}

/// 恒等 perm 表 + 固定 seed 的 worldgen 参数(镜像 worldgen 测试)。
fn params(seed: i64) -> WorldgenParams {
    params_with_materials(seed, materials())
}

/// 指定材料表的 worldgen 参数:恒等 perm,材料表由调用方给定
/// (门控编码测试传 water == air 的表)。
fn params_with_materials(seed: i64, materials: Materials) -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i & 255) as u8;
    }
    WorldgenParams {
        preset: crate::worldgen::TerrainPreset::Base,
        seed,
        materials,
        perm,
    }
}

/// 构造 LOD 壳入口输入字节。layout 3:材料表 15 项(末项 short_grass,
/// 偏移 52;perm 后移到 54),header 566 字节,输入总长 582。
fn lod_input(seed: i64, tile_x: i32, tile_z: i32, columns: u32, step: u32) -> Vec<u8> {
    assert_eq!(LOD_SHELL_INPUT_BYTES, 582);
    let mut bytes = vec![0u8; LOD_SHELL_INPUT_BYTES];
    bytes[0..4].copy_from_slice(b"MGW1");
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&seed.to_le_bytes());
    bytes[16..20].copy_from_slice(&(-64i32).to_le_bytes());
    bytes[20..24].copy_from_slice(&320i32.to_le_bytes());
    for index in 0..15u16 {
        bytes[24 + 2 * index as usize..26 + 2 * index as usize]
            .copy_from_slice(&index.to_le_bytes());
    }
    for index in 0..512 {
        bytes[54 + index] = (index & 255) as u8;
    }
    bytes[566..570].copy_from_slice(&tile_x.to_le_bytes());
    bytes[570..574].copy_from_slice(&tile_z.to_le_bytes());
    bytes[574..578].copy_from_slice(&columns.to_le_bytes());
    bytes[578..582].copy_from_slice(&step.to_le_bytes());
    bytes
}

/// Build a synthetic window field (plus a one-window halo) from a closure over global window coordinates; window records go into the
/// caller buffer, and the returned field borrows that buffer.
fn field<'a>(
    step: i32,
    n: usize,
    base_x: i32,
    base_z: i32,
    cells: &'a mut Vec<[i32; 2]>,
    f: impl Fn(i32, i32) -> LodWindow,
) -> WindowField<'a> {
    cells.clear();
    for gj in -1..=(n as i32) {
        for gi in -1..=(n as i32) {
            let window = f(gi, gj);
            cells.push([window.top, i32::from(window.material)]);
        }
    }
    WindowField {
        step,
        base_x,
        base_z,
        n,
        cells: cells.as_slice(),
    }
}

const GRASS: u16 = 3;
const AIR: u16 = 0;

fn grass(top: i32) -> LodWindow {
    LodWindow {
        top,
        material: GRASS,
    }
}

#[test]
fn empty_tile_produces_no_quads() {
    // 空 tile:全部窗口无地表(air),壳流必须为空,编码为空字节。
    let mut cells = Vec::new();
    let air_field = field(4, 16, 0, 0, &mut cells, |_, _| LodWindow {
        top: 40,
        material: AIR,
    });
    assert!(build_shell(&air_field, AIR).is_empty());
    let mut encoded = Vec::new();
    encode_shell(&[], &mut encoded);
    assert!(encoded.is_empty());
}

#[test]
fn uniform_tile_merges_to_single_top_quad() {
    // 单一材质 + 等高:整个 tile 贪心合并为 1 个顶面 quad,无裙边。
    let mut cells = Vec::new();
    let uniform = field(4, 16, 0, 0, &mut cells, |_, _| grass(70));
    let quads = build_shell(&uniform, AIR);
    assert_eq!(
        quads,
        vec![LodQuad {
            x: 0,
            z: 0,
            y: 70,
            w: 64,
            d: 64,
            face: LodFace::Top,
            material: GRASS,
            shade: 255,
        }]
    );
}

#[test]
fn height_step_generates_closing_skirt() {
    // 断差闭合:左列窗口 top=80、右列 top=64(n=2, step=8);边界外
    // 一圈与相邻内部等高以隔离出唯一的内部断差。高侧东缘每行窗口各
    // 出一条 PosX 裙边(裙边不合并是既定取舍),竖直跨度精确衔接两侧
    // 地表平面。
    let mut cells = Vec::new();
    let stepped = field(8, 2, 0, 0, &mut cells, |gi, _| {
        let top = match gi {
            -1 => 80,
            0 => 80,
            _ => 64,
        };
        grass(top)
    });
    let quads = build_shell(&stepped, AIR);
    assert_eq!(quads.len(), 4, "{quads:?}");
    let tops: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == LodFace::Top)
        .collect();
    assert_eq!(
        tops,
        vec![
            LodQuad {
                x: 0,
                z: 0,
                y: 80,
                w: 8,
                d: 16,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
            LodQuad {
                x: 8,
                z: 0,
                y: 64,
                w: 8,
                d: 16,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
        ]
    );
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 7,
        z: 0,
        y: 65,
        w: 8,
        d: 16,
        face: LodFace::PosX,
        material: GRASS,
        shade: 153,
    };
    assert_eq!(skirts, vec![skirt, LodQuad { z: 8, ..skirt }]);
    // 构造闭合:裙边从低侧地表平面(64+1)恰好砌到高侧地表平面(80+1)。
    assert_eq!(skirts[0].y, 64 + 1);
    assert_eq!(skirts[0].y + skirts[0].d as i32, 80 + 1);
}

#[test]
fn boundary_skirt_owned_by_taller_side() {
    // 边界窗:tile 西侧边界外窗口更低(64),内部边缘(80)生成朝外
    // NegX 裙边;东侧边界外更高(96),本 tile 不生成(邻居 tile 拥有)。
    let mut cells = Vec::new();
    let bounded = field(8, 2, 0, 0, &mut cells, |gi, _| {
        let top = match gi {
            -1 => 64,
            2 => 96,
            _ => 80,
        };
        grass(top)
    });
    let quads = build_shell(&bounded, AIR);
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 0,
        z: 0,
        y: 65,
        w: 8,
        d: 16,
        face: LodFace::NegX,
        material: GRASS,
        shade: 153,
    };
    // 每行窗口各一条朝外裙边;东侧边界外更高,本 tile 不出(邻居拥有)。
    assert_eq!(skirts, vec![skirt, LodQuad { z: 8, ..skirt }]);
    // 内部等高 → 顶面仍合并为单 quad。
    assert_eq!(quads.len(), 3, "{quads:?}");
}

#[test]
fn parse_rejects_invalid_lod_input() {
    let valid = lod_input(42, -3, 2, 64, 4);
    assert!(parse_lod_input(&valid).is_some());
    // 长度不精确匹配(过长/过短)。
    let mut long = valid.clone();
    long.push(0);
    assert!(parse_lod_input(&long).is_none());
    assert!(parse_lod_input(&valid[..valid.len() - 1]).is_none());
    // header 违约复用 worldgen 校验(magic)。
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert!(parse_lod_input(&bad_magic).is_none());
    // 列数必须固定 64。
    assert!(parse_lod_input(&lod_input(42, 0, 0, 63, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, 0, 128, 4)).is_none());
    // 步长只接受 2/4/8。
    for step in [0u32, 1, 3, 5, 6, 7, 16, 64] {
        assert!(parse_lod_input(&lod_input(42, 0, 0, 64, step)).is_none());
    }
    // tile 原点 × 64 溢出 i32(越界 tile)。
    assert!(parse_lod_input(&lod_input(42, i32::MAX, 0, 64, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, i32::MIN, 64, 4)).is_none());
}

/// 极值 tile 邻域(真实 overflow 门禁):窗口场连同边界外一圈会访问
/// [base−8, base+64+step−1] 的世界坐标,校验链必须把该区间整体锁在
/// i32 界内——仅 checked_mul(64) 会放过 base+64 或 base−8 溢出的 tile,
/// 导致 debug panic / release 回绕两种构建结果分叉。
#[test]
fn parse_rejects_extreme_tiles_at_i32_boundary() {
    // 正向:33554430 = (i32::MAX − 64 − 7)/64 是最大合法 tile(base =
    // 2147483520,边界环 +64 与窗内 +step−1 后仍 ≤ i32::MAX);
    // 33554431 = 2²⁵−1 通过 checked_mul(64) 但 base+64 = 2³¹ 溢出。
    assert!(parse_lod_input(&lod_input(42, 33554430, 0, 64, 8)).is_some());
    assert!(parse_lod_input(&lod_input(42, 33554431, 0, 64, 4)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, 33554431, 64, 2)).is_none());
    // 负向:−33554431 合法(base = i32::MIN + 64,边界环 −8 不溢出);
    // −33554432 的 base = i32::MIN 恰通过 checked_mul(64),但边界环
    // gi = −1 × 最大步长 8 会下溢。
    assert!(parse_lod_input(&lod_input(42, -33554431, 0, 64, 8)).is_some());
    assert!(parse_lod_input(&lod_input(42, -33554432, 0, 64, 2)).is_none());
    assert!(parse_lod_input(&lod_input(42, 0, -33554432, 64, 8)).is_none());
    // 合法极值 tile 必须真正可生成(边界环每个坐标都可计算、不 panic),
    // 编码长度保持 20 字节对齐。
    let request = parse_lod_input(&lod_input(42, -33554431, 33554430, 64, 8)).unwrap();
    let mut encoded = Vec::new();
    encode_shell(&lod_shell(&request), &mut encoded);
    assert_eq!(encoded.len() % LOD_SHELL_QUAD_BYTES, 0);
}

#[test]
fn parse_accepts_valid_request_fields() {
    let request = parse_lod_input(&lod_input(-7, -3, 2, 64, 8)).unwrap();
    assert_eq!(request.params.seed, -7);
    assert_eq!((request.tile_x, request.tile_z), (-3, 2));
    assert_eq!(request.step, 8);
}

#[test]
fn window_aggregates_match_worldgen() {
    // 复用核验:窗口 top == 窗内截断高度 max;material == 最高列(首
    // 个达到 max,z 外 x 内扫描序)的 terrain_block_at 表层结果。
    let p = params(11);
    let mut sample_cells = [[0i32; 2]; 1156];
    let field = sample_field_into(&p, -1, -1, 8, &mut sample_cells);
    for (gi, gj) in [(0, 0), (3, 5), (7, 7), (-1, 0), (5, -1)] {
        let base_x = -64 + gi * 8;
        let base_z = -64 + gj * 8;
        let mut expected = LodWindow {
            top: i32::MIN,
            material: AIR,
        };
        for lz in 0..8 {
            for lx in 0..8 {
                let mut height = p.height_at(base_x + lx, base_z + lz);
                if height >= WORLD_MAX_Y {
                    height = WORLD_MAX_Y - 1;
                }
                if height > expected.top {
                    expected = LodWindow {
                        top: height,
                        material: p.terrain_block_at(base_x + lx, height, base_z + lz),
                    };
                }
            }
        }
        // 复用核验同样覆盖海平面钳制(Ruling 22):期望值在聚合后按同一
        // 规则钳制,采样点里刻意包含海盆窗(见下方专项测试的选点说明)。
        expected = clamp_window_to_sea_level(&p, expected);
        assert_eq!(
            sample_window(&p, base_x, base_z, 8),
            expected,
            "({gi},{gj})"
        );
        assert_eq!(field.window(gi, gj), expected, "({gi},{gj})");
    }
}

/// 找一个固体顶面低于海平面的 step×step 窗口原点(海盆窗),返回
/// (base_x, base_z, 窗内固体 max 高度)。seed 42 + 恒等 perm 的地形
/// 振幅 ±48 必然存在低于 64 的海盆;找不到即测试夹具失效。
fn find_basin_window(params: &WorldgenParams, step: i32) -> (i32, i32, i32) {
    for gj in -40..40i32 {
        for gi in -40..40i32 {
            let (base_x, base_z) = (gi * step, gj * step);
            let mut top = i32::MIN;
            for lz in 0..step {
                for lx in 0..step {
                    let mut height = params.height_at(base_x + lx, base_z + lz);
                    if height >= WORLD_MAX_Y {
                        height = WORLD_MAX_Y - 1;
                    }
                    top = top.max(height);
                }
            }
            if top < SEA_LEVEL_Y {
                return (base_x, base_z, top);
            }
        }
    }
    panic!("测试夹具失效:seed 42 + 恒等 perm 的地形中找不到海盆窗");
}

#[test]
fn sea_level_clamp_replaces_basin_with_water_surface() {
    // Ruling 22 主断言:流体开启(water != air)时,固体顶面低于海平面
    // 的窗口顶面钳到 SEA_LEVEL_Y、材质取水材质——远环呈现水面而非
    // 干涸盆地。
    let p = params(42);
    assert_ne!(p.materials.water, p.materials.air, "夹具必须启用流体");
    let (base_x, base_z, top) = find_basin_window(&p, 8);
    assert!(top < SEA_LEVEL_Y);
    assert_eq!(
        sample_window(&p, base_x, base_z, 8),
        LodWindow {
            top: SEA_LEVEL_Y,
            material: p.materials.water,
        }
    );
}

#[test]
fn sea_level_clamp_skipped_when_fluid_gated_off() {
    // 门控编码(water == air):钳制必须整体跳过,窗口值与注水门控
    // 引入前逐位一致(干涸盆地按固体地形呈现)。
    let p = params_with_materials(42, materials_with_water(0));
    assert_eq!(p.materials.water, p.materials.air);
    let (base_x, base_z, _) = find_basin_window(&params(42), 8);
    let window = sample_window(&p, base_x, base_z, 8);
    assert!(
        window.top < SEA_LEVEL_Y,
        "门控关闭时海盆窗不得被钳制: {window:?}"
    );
    assert_ne!(window.material, p.materials.air);
}

#[test]
fn sea_level_clamp_keeps_empty_windows_empty() {
    // 空窗口(top 哨兵未刷新)不得被钳制成水窗:「无地表」语义必须
    // 保持(不出顶面、不出裙边)。哨兵直接构造,绕过采样。
    let p = params(42);
    let empty = LodWindow {
        top: i32::MIN,
        material: p.materials.air,
    };
    assert_eq!(clamp_window_to_sea_level(&p, empty), empty);
}

#[test]
fn sea_level_clamped_water_windows_emit_no_skirts_but_land_does() {
    // 结构语义:钳制后水窗等高(64),相邻水窗之间无裙边(水下从上方
    // 不可见);陆/海断差处裙边由陆侧(高侧,> 64)正常生成,裙边按
    // 钳制后高度生成——竖直跨度 [64+1, 陆侧+1)。
    // n=3/step=8:内部第 0、1 列水窗(64/材质 13),第 2 列陆地
    // top=80;边界外一圈全部取草地(80),使西边界(外侧高侧)裙边归
    // 西邻 tile、东西边界等高无裙边,隔离出唯一的内部陆/海断差。
    let water = LodWindow {
        top: SEA_LEVEL_Y,
        material: 13,
    };
    let mut cells = Vec::new();
    let bounded = field(8, 3, 0, 0, &mut cells, |gi, _| {
        if (0..2).contains(&gi) {
            water
        } else {
            grass(80)
        }
    });
    let quads = build_shell(&bounded, AIR);
    // 顶面:水窗贪心合并为一条(等高等材质),陆地一条。
    let tops: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face == LodFace::Top)
        .collect();
    assert_eq!(
        tops,
        vec![
            LodQuad {
                x: 0,
                z: 0,
                y: SEA_LEVEL_Y,
                w: 16,
                d: 24,
                face: LodFace::Top,
                material: 13,
                shade: 255,
            },
            LodQuad {
                x: 16,
                z: 0,
                y: 80,
                w: 8,
                d: 24,
                face: LodFace::Top,
                material: GRASS,
                shade: 255,
            },
        ]
    );
    // 裙边:仅内部陆/海断差(g=1,水 64 → 陆 80)出裙,陆侧 NegX 面,
    // 每行窗口(j=0,1,2)各一条;相邻水窗(g=0)等高零裙边;西边界
    // (外侧 80 高于水 64)的裙边归西邻 tile,东边界等高无裙边。
    let skirts: Vec<LodQuad> = quads
        .iter()
        .copied()
        .filter(|quad| quad.face != LodFace::Top)
        .collect();
    let skirt = LodQuad {
        x: 16,
        z: 0,
        y: SEA_LEVEL_Y + 1,
        w: 8,
        d: 16,
        face: LodFace::NegX,
        material: GRASS,
        shade: 153,
    };
    assert_eq!(
        skirts,
        vec![skirt, LodQuad { z: 8, ..skirt }, LodQuad { z: 16, ..skirt }]
    );
    // 裙边竖直跨度精确衔接:[65, 81) = 钳制后低侧(64)+1 到陆侧(80)+1。
    assert_eq!(skirts[0].y, 64 + 1);
    assert_eq!(skirts[0].y + skirts[0].d as i32, 80 + 1);
}

#[test]
fn all_steps_generate_deterministic_nonempty_shells() {
    // 三档合法步长全部产出非空壳,且同输入两次运行逐字节一致。
    for step in [2u32, 4, 8] {
        let request = LodShellRequest {
            params: params(42),
            tile_x: -3,
            tile_z: 2,
            step,
        };
        let mut first = Vec::new();
        encode_shell(&lod_shell(&request), &mut first);
        assert!(!first.is_empty());
        assert_eq!(first.len() % LOD_SHELL_QUAD_BYTES, 0);
        let mut second = Vec::new();
        encode_shell(&lod_shell(&request), &mut second);
        assert_eq!(first, second);
    }
}

#[test]
fn golden_shell_bytes_are_stable() {
    // 任务 1.2 确定性 golden:固定 perm/seed/tile/step 的输出字节快照。
    // 快照与 Go 侧 testdata/*.bin 金样同一惯例,以二进制 fixture 承载,
    // 避免在源码内展开上万字节常量;重新生成方式:临时用 fs::write 把
    // encoded 落盘后替换该文件(输入三要素在本测试内逐字钉死)。
    // 自然短草变更后该快照必须逐字节不变:LOD 只表达地形表面语义,
    // 装饰短草不改变高度、材质或远环 quad(framing 升 layout 3 不影响
    // 解析后的 worldgen 参数)。
    let request = parse_lod_input(&lod_input(42, -3, 2, 64, 4)).unwrap();
    let mut encoded = Vec::new();
    encode_shell(&lod_shell(&request), &mut encoded);
    assert_eq!(encoded.len(), GOLDEN_SHELL_BYTES.len());
    assert_eq!(encoded, GOLDEN_SHELL_BYTES);
    assert_eq!(GOLDEN_SHELL_BYTES.len() % LOD_SHELL_QUAD_BYTES, 0);
}

#[test]
fn lod_shell_ignores_short_grass_decoration() {
    // 同一 tile 只改 header 的 short_grass 编号(偏移 52),壳输出必须
    // 逐字节一致:远环只消费地形高度与表层材质,装饰短草不进入 LOD。
    let base = lod_input(42, -3, 2, 64, 4);
    let mut altered = base.clone();
    altered[52..54].copy_from_slice(&15u16.to_le_bytes());
    let first = parse_lod_input(&base).unwrap();
    let second = parse_lod_input(&altered).unwrap();
    let mut a = Vec::new();
    let mut b = Vec::new();
    encode_shell(&lod_shell(&first), &mut a);
    encode_shell(&lod_shell(&second), &mut b);
    assert_eq!(a, b, "short_grass 编号不得影响壳输出");

    // 壳流材质只可能是地形表层材质,不得出现装饰短草编号(14)。
    for quad in lod_shell(&first) {
        assert_ne!(quad.material, 14, "LOD quad 出现装饰短草材质");
    }
}

/// 固定 seed 42、恒等 perm(layout 2 十四项恒等材料表,water=13)、
/// tile(−3,2)、step 4(默认档)的壳输出字节快照。v2:Ruling 22 海平面
/// 钳制与 worldgen layout 2 输入变更后的定版(v1 为钳制前、layout 1
/// 十三项输入的快照);重新生成方式:临时用 fs::write 把 encoded 落盘
/// 后替换该文件(输入三要素在本测试内逐字钉死)。
const GOLDEN_SHELL_BYTES: &[u8] = include_bytes!("../testdata/lod-shell-seed42-step4-v2.bin");
