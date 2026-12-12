use super::*;
use crate::render::tests_support::{empty_frame_pub, renderer_or_skip_pub};
use crate::render::{ATLAS_MIPS, ATLAS_TEX_SIZE, FrameResult};

/// 编码一个 20 字节壳 quad(LE,与 engine `encode_shell` 同布局)。
#[allow(clippy::too_many_arguments)]
fn encode_quad(
    x: i32,
    z: i32,
    y: i32,
    w: u16,
    d: u16,
    face: u8,
    material: u16,
    shade: u8,
) -> [u8; 20] {
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&x.to_le_bytes());
    out[4..8].copy_from_slice(&z.to_le_bytes());
    out[8..12].copy_from_slice(&y.to_le_bytes());
    out[12..14].copy_from_slice(&w.to_le_bytes());
    out[14..16].copy_from_slice(&d.to_le_bytes());
    out[16] = face;
    out[17..19].copy_from_slice(&material.to_le_bytes());
    out[19] = shade;
    out
}

fn read_f32(bytes: &[u8], index: usize) -> f32 {
    f32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap())
}

fn read_u32(bytes: &[u8], index: usize) -> u32 {
    u32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap())
}

/// 容量必须覆盖切比雪夫方环峰值(Ruling 13/18):Go 调度(internal/lod
/// QueueRing/DropOutside)按切比雪夫方环入队,最大合法配置
/// multiplier=8 × viewDistance=64 chunk = 512 chunk 半径 = 128 tile,
/// 全方环 (2×128+1)² = 66049。5.2 全方播种时第 66049 次上传必须仍
/// 在容量内,否则触发 CAPACITY → UploadLodTile 的 check panic。
#[test]
fn max_lod_tiles_covers_chebyshev_full_ring() {
    const MAX_MULTIPLIER: i32 = 8;
    const VIEW_DISTANCE_CHUNKS: i32 = 64;
    const TILE_CHUNKS: i32 = 4;
    let tile_radius = MAX_MULTIPLIER * VIEW_DISTANCE_CHUNKS / TILE_CHUNKS;
    let full_ring = (2 * tile_radius + 1).pow(2);
    assert_eq!(tile_radius, 128);
    assert_eq!(full_ring, 66049, "(2×128+1)² = 257²");
    assert!(
        MAX_LOD_TILES >= full_ring as usize,
        "容量 {MAX_LOD_TILES} 必须覆盖切比雪夫方环峰值 {full_ring}"
    );
}

#[test]
fn build_tile_vertices_locks_layout_and_bounds() {
    // 顶面:覆盖 [10,10] 起 8×8 列,y=70 → 可见平面 71。
    let top = encode_quad(10, 10, 70, 8, 8, 0, 3, 255);
    // PosX 侧裙:x=31(平面 32),y=64,d=6,w=4。
    let skirt = encode_quad(31, 20, 64, 4, 6, 2, 1, 153);
    let mut stream = Vec::new();
    stream.extend_from_slice(&top);
    stream.extend_from_slice(&skirt);
    let (vertices, bounds) = build_tile_vertices(&stream).expect("合法流必须可装配");
    // 每 quad 6 顶点 × 24 字节。
    assert_eq!(vertices.len(), 2 * 6 * LOD_VERTEX_BYTES);
    // 首顶点 = 顶面角 (10, 71, 10),layer 3、shade 255、axis 1(顶面)。
    assert_eq!(read_f32(&vertices, 0), 10.0);
    assert_eq!(read_f32(&vertices, 1), 71.0);
    assert_eq!(read_f32(&vertices, 2), 10.0);
    assert_eq!(read_u32(&vertices, 3), 3);
    assert_eq!(read_u32(&vertices, 4), 255);
    assert_eq!(read_u32(&vertices, 5), 1);
    // 第 7 顶点起是侧裙首角:(32, 64, 20),axis 0(X 面)。
    let offset = 6 * LOD_VERTEX_BYTES;
    assert_eq!(read_f32(&vertices[offset..], 0), 32.0);
    assert_eq!(read_f32(&vertices[offset..], 1), 64.0);
    assert_eq!(read_f32(&vertices[offset..], 2), 20.0);
    assert_eq!(read_u32(&vertices[offset..], 5), 0);
    // Y 界:顶面 71;侧裙 [64, 70]。
    assert_eq!(bounds, [64.0, 71.0]);
}

#[test]
fn build_tile_vertices_rejects_bad_streams() {
    assert!(build_tile_vertices(&[0u8; 21]).is_none(), "长度非 20 倍数");
    let mut bad_face = encode_quad(0, 0, 0, 1, 1, 0, 0, 255);
    bad_face[16] = 5;
    assert!(build_tile_vertices(&bad_face).is_none(), "face 越界");
    assert!(build_tile_vertices(&[]).is_some(), "空流合法(等价 drop)");
}

#[test]
fn frustum_culls_tiles_outside_view() {
    // 恒等 view_proj:可见立方体 x/y ∈ [−1,1](near 面按 z ≥ −1 放宽)。
    let mut identity = [0f32; 16];
    for i in 0..4 {
        identity[i * 4 + i] = 1.0;
    }
    let frustum = Frustum::from_view_proj(&identity);
    assert!(frustum.intersects_aabb([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]));
    assert!(frustum.intersects_aabb([0.9, 0.9, 0.9], [2.0, 2.0, 2.0]));
    // 三轴各自完全在外侧的盒子都必须剔除。
    assert!(!frustum.intersects_aabb([2.0, 0.0, 0.0], [3.0, 1.0, 1.0]));
    assert!(!frustum.intersects_aabb([0.0, -3.0, 0.0], [1.0, -2.0, 1.0]));
    assert!(!frustum.intersects_aabb([0.0, 0.0, -3.0], [1.0, 1.0, -2.0]));
    // 缩放 0.05:可见立方体放大到 ±20。
    let mut scale = [0f32; 16];
    for i in 0..4 {
        scale[i * 4 + i] = 0.05;
    }
    let scaled = Frustum::from_view_proj(&scale);
    assert!(scaled.intersects_aabb([0.0, -10.0, 0.0], [30.0, 10.0, 60.0]));
    assert!(!scaled.intersects_aabb([30.0, -10.0, 0.0], [60.0, 10.0, 60.0]));
}

/// tile 生命周期:整 tile 替换、空流等价 drop、未知 tile drop 幂等、
/// 非法 face 拒绝且不改变既有 tile。
#[test]
fn lod_tile_lifecycle_mirrors_section_semantics() {
    let Some(mut renderer) = renderer_or_skip_pub(16, 16) else {
        return;
    };
    let top = encode_quad(0, 0, 70, 8, 8, 0, 0, 255);
    assert!(renderer.upload_lod_tile((0, 0), &top).is_ok());
    assert_eq!(renderer.lod_tile_count(), 1);
    // 重复上传同 tile = 整体替换,不新增条目。
    assert!(renderer.upload_lod_tile((0, 0), &top).is_ok());
    assert_eq!(renderer.lod_tile_count(), 1);
    assert!(renderer.upload_lod_tile((1, -2), &top).is_ok());
    assert_eq!(renderer.lod_tile_count(), 2);
    // 空流等价 drop;未知 tile drop 幂等。
    assert!(renderer.upload_lod_tile((0, 0), &[]).is_ok());
    assert_eq!(renderer.lod_tile_count(), 1);
    renderer.drop_lod_tile((9, 9));
    renderer.drop_lod_tile((1, -2));
    assert_eq!(renderer.lod_tile_count(), 0);
    // 非法 face 拒绝。
    let mut bad = top;
    bad[16] = 5;
    assert_eq!(
        renderer.upload_lod_tile((0, 0), &bad),
        Err(LodUploadError::Invalid)
    );
    assert_eq!(renderer.lod_tile_count(), 0);
}

/// 远环必须真实参与渲染并保持确定性:近距无雾 tile 改变图像、两帧
/// 逐字节一致、相机拉远到全雾距离后 quad 区域呈现天空色、昼夜
/// 亮度改变 quad 区域颜色。
#[test]
fn lod_pass_renders_fog_and_daylight_deterministically() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..ATLAS_MIPS)
        .map(|mip| {
            let s = (ATLAS_TEX_SIZE >> mip).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![200u8; bytes_per_layer]));
    // NegZ 侧裙:x∈[0,8]、y∈[−4,4]、平面 z=0,在缩放 0.05 的视锥内
    // 投影为屏幕中央偏右的一块面积。
    let skirt = encode_quad(0, 0, -4, 8, 8, 3, 0, 153);
    assert!(renderer.upload_lod_tile((0, 0), &skirt).is_ok());

    let mut frame = empty_frame_pub();
    for i in 0..4 {
        frame.view_proj[i * 4 + i] = 0.05;
        frame.view_proj_inv[i * 4 + i] = 20.0;
    }
    frame.pos = [0.0, 80.0, 0.0]; // 距 quad ≈ 80,无雾。
    frame.daylight = 1.0;
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut near = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut near));

    // 同输入第二帧必须逐字节一致(tile 遍历序确定 + 无状态漂移)。
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut repeat = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut repeat));
    assert_eq!(near, repeat, "同输入两帧必须逐字节一致");

    // 昼夜 tint(同一 uniform 的 daylight)必须改变 quad 区域颜色。
    let mut night = frame.clone();
    night.daylight = 0.05;
    assert_eq!(renderer.render_frame(&night), FrameResult::Rendered);
    let mut night_img = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut night_img));

    // 相机沿 X 拉远到 >1152(全雾距离):view_proj 不变,唯一变化是
    // 雾距离,quad 区域应呈现天空色(0.25, 0.5, 1.0 的 sRGB 编码)。
    let mut far = frame.clone();
    far.pos = [1300.0, 80.0, 0.0];
    assert_eq!(renderer.render_frame(&far), FrameResult::Rendered);
    let mut far_img = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut far_img));

    // quad 投影区域:x_ndc ∈ [0, 0.4] → 列 32..58;y_ndc ∈ [−0.2, 0.2]
    // → 行 26..38;取严格内缩的采样窗。
    let region = |img: &[u8]| -> Vec<u8> {
        let mut out = Vec::new();
        for y in 28..36 {
            for x in 36..52 {
                out.extend_from_slice(&img[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4]);
            }
        }
        out
    };
    let near_region = region(&near);
    let night_region = region(&night_img);
    let far_region = region(&far_img);
    assert_ne!(near_region, night_region, "昼夜 tint 必须改变远环着色");
    assert_ne!(near_region, far_region, "距离雾必须改变远环着色");
    // 全雾区域 == 天空色:B=255(1.0),R/G 允许 ±2 的 sRGB 编码舍入。
    for px in far_region.chunks(4) {
        assert_eq!(px[0], 255, "全雾 B 分量应为 1.0");
        assert!((px[1] as i32 - 188).abs() <= 2, "全雾 G 分量应近 sRGB(0.5)");
        assert!(
            (px[2] as i32 - 137).abs() <= 2,
            "全雾 R 分量应近 sRGB(0.25)"
        );
        assert_eq!(px[3], 255);
    }
}

/// 雾距离参数化(Ruling 14):默认状态保持 768/1152(距 80 的 quad
/// 无雾,既有行为锁);set_fog 把全雾距离移近后,同一相机距离的 quad
/// 区域整体呈天空色;非法参数被拒绝且不改变既有雾行为。
#[test]
fn lod_fog_distance_is_renderer_settable() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..ATLAS_MIPS)
        .map(|mip| {
            let s = (ATLAS_TEX_SIZE >> mip).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![200u8; bytes_per_layer]));
    // NegZ 侧裙:距相机(0,80,0)约 80——默认 FOG_START 768 之下无雾。
    let skirt = encode_quad(0, 0, -4, 8, 8, 3, 0, 153);
    assert!(renderer.upload_lod_tile((0, 0), &skirt).is_ok());

    let mut frame = empty_frame_pub();
    for i in 0..4 {
        frame.view_proj[i * 4 + i] = 0.05;
        frame.view_proj_inv[i * 4 + i] = 20.0;
    }
    frame.pos = [0.0, 80.0, 0.0];
    frame.daylight = 1.0;
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut near = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut near));

    // 非法参数被渲染器层拒绝(与 FFI 入口同一契约),状态不变:
    // 下一帧仍与拒绝前的近距帧逐字节一致。
    assert!(!renderer.set_lod_fog(0.0, 40.0), "start 必须大于 0");
    assert!(!renderer.set_lod_fog(40.0, 40.0), "full 必须大于 start");
    assert!(!renderer.set_lod_fog(f32::NAN, 40.0), "NaN 必须拒绝");
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut unchanged = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut unchanged));
    assert_eq!(near, unchanged, "拒绝非法参数不得改变雾行为");

    // (10, 40):dist 80 > 40 → 全雾,quad 区域应呈现天空色。
    assert!(renderer.set_lod_fog(10.0, 40.0));
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut fogged = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut fogged));

    // quad 投影区域采样窗(与 fog/daylight 行为锁测试同一窗口)。
    let region = |img: &[u8]| -> Vec<u8> {
        let mut out = Vec::new();
        for y in 28..36 {
            for x in 36..52 {
                out.extend_from_slice(&img[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4]);
            }
        }
        out
    };
    let near_region = region(&near);
    let fogged_region = region(&fogged);
    assert_ne!(near_region, fogged_region, "set_fog 后近距 quad 必须起雾");
    // 全雾区域 == 天空色:B=255(1.0),R/G 允许 ±2 的 sRGB 编码舍入。
    for px in fogged_region.chunks(4) {
        assert_eq!(px[0], 255, "全雾 B 分量应为 1.0");
        assert!((px[1] as i32 - 188).abs() <= 2, "全雾 G 分量应近 sRGB(0.5)");
        assert!(
            (px[2] as i32 - 137).abs() <= 2,
            "全雾 R 分量应近 sRGB(0.25)"
        );
        assert_eq!(px[3], 255);
    }
}

/// tile 级视锥剔除:视锥外的 tile 不得贡献像素。
#[test]
fn lod_tiles_outside_frustum_are_culled() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..ATLAS_MIPS)
        .map(|mip| {
            let s = (ATLAS_TEX_SIZE >> mip).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![200u8; bytes_per_layer]));
    // tile (0,0) 在缩放 0.05 的视锥内;tile (1000,0)(世界 x ≥ 64000)
    // 完全在视锥外,即使其 quad 几何被恶意放进视锥内也不得绘制——
    // 剔除以 tile 名义 AABB 为准。
    let skirt = encode_quad(0, 0, -4, 8, 8, 3, 0, 153);
    assert!(renderer.upload_lod_tile((0, 0), &skirt).is_ok());
    assert!(renderer.upload_lod_tile((1000, 0), &skirt).is_ok());

    let mut frame = empty_frame_pub();
    for i in 0..4 {
        frame.view_proj[i * 4 + i] = 0.05;
        frame.view_proj_inv[i * 4 + i] = 20.0;
    }
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut with_outside = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_outside));

    renderer.drop_lod_tile((1000, 0));
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut without_outside = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut without_outside));
    assert_eq!(
        with_outside, without_outside,
        "视锥外 tile 不得贡献任何像素"
    );
}
