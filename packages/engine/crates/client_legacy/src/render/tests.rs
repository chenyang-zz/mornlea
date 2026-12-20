use super::*;

fn renderer_or_skip(width: u32, height: u32) -> Option<OffscreenRenderer> {
    // 与 Go NewHeadlessDevice 的约定一致:无适配器(CI 容器)跳过而非失败。
    OffscreenRenderer::new(width, height).ok()
}

fn empty_frame() -> FrameInput {
    let mut identity = [0.0f32; 16];
    for i in 0..4 {
        identity[i * 4 + i] = 1.0;
    }
    FrameInput {
        view_proj: identity,
        view_proj_inv: identity,
        pos: [0.0, 80.0, 0.0],
        daylight: 1.0,
        sun_direction: [0.0, 1.0, 0.0],
        star_visibility: 0.0,
        sky_color: [0.25, 0.5, 1.0, 1.0],
        cloud_macro_x: 0,
        cloud_local: 0.0,
        visible: Vec::new(),
        ..Default::default()
    }
}

/// 水面实例池必须覆盖"最大视距下全海世界的顶面"这一主导上界。
///
/// 这条断言承的重是**位置性**而非存在性:它不是在问"常量存在吗",而是把
/// 常量与一个独立算出的几何上界比大小。曾用的 512Ki 会让本测试变红——
/// fluidEnabled 默认打开后,默认世界的实测峰值就越过了它,抓帧在加载阶段
/// 以 STATUS_CAPACITY 崩溃。
#[test]
fn water_pool_covers_full_ocean_top_faces() {
    // 视距 32(config.Render.ViewDistance 默认值)→ 视半径 33 区块。
    const VIEW_RADIUS_CHUNKS: u32 = 33;
    const CHUNK_COLUMNS: u32 = 16 * 16;
    let chunks = (2 * VIEW_RADIUS_CHUNKS + 1).pow(2);
    let top_faces = chunks * CHUNK_COLUMNS;
    assert!(
        WATER_POOL_INSTANCES >= top_faces,
        "水面实例池 {} 条覆盖不了全海顶面上界 {} 条",
        WATER_POOL_INSTANCES,
        top_faces
    );
    // 同时钉住 wgpu 的 max_storage_buffer_binding_size(128 MiB)硬上限:
    // 实测超出会在 create_bind_group 阶段直接 validation error。
    assert!(
        u64::from(WATER_POOL_INSTANCES) * BYTES_PER_VISIBLE_FACE <= 128 * 1024 * 1024,
        "水面实例缓冲超出 128 MiB 绑定上限"
    );
}

/// 纯地形帧(v1 语义)判定不受裂纹字段引入的影响:全部 pass 段为空
/// (含空裂纹流)时 [`FrameInput::empty_passes`] 仍为真,非空裂纹流
/// 则构成 pass 段。
#[test]
fn pure_terrain_frame_stays_empty_passes_with_crack_field() {
    let frame = empty_frame();
    assert!(frame.empty_passes(), "纯地形帧必须是 empty_passes");
    let mut with_empty_crack = empty_frame();
    with_empty_crack.crack_instances = Vec::new();
    assert!(with_empty_crack.empty_passes(), "空裂纹流不构成 pass 段");
    let mut with_crack = empty_frame();
    with_crack.crack_instances = vec![0u8; 80];
    assert!(!with_crack.empty_passes(), "非空裂纹流构成 pass 段");
}

#[test]
fn offscreen_frame_and_readback_are_deterministic() {
    let Some(mut renderer) = renderer_or_skip(64, 32) else {
        return;
    };
    renderer.render_frame(&empty_frame());
    let mut first = vec![0u8; 64 * 32 * 4];
    assert!(renderer.readback(&mut first));
    assert!(first.iter().any(|&b| b != 0), "sky 渲染后回读不应全零");
    renderer.render_frame(&empty_frame());
    let mut second = vec![0u8; 64 * 32 * 4];
    assert!(renderer.readback(&mut second));
    assert_eq!(first, second, "同输入两帧必须逐字节一致");
}

#[test]
fn offscreen_resize_recreates_readback_target() {
    let Some(mut renderer) = renderer_or_skip(16, 16) else {
        return;
    };
    assert!(renderer.resize(32, 16));
    let mut pixels = vec![0; 32 * 16 * 4];
    assert!(renderer.readback(&mut pixels));
}

#[test]
fn section_upload_and_drop_mirror_pool_semantics() {
    let Some(mut renderer) = renderer_or_skip(16, 16) else {
        return;
    };
    assert!(renderer.upload_section((0, 4, 0), &[0u8; 16], &[]));
    assert!(renderer.upload_section((0, 5, 0), &[0u8; 8], &[]));
    assert_eq!(renderer.total_faces(), 3);
    // 覆盖上传复用旧槽。
    assert!(renderer.upload_section((0, 4, 0), &[0u8; 8], &[]));
    assert_eq!(renderer.total_faces(), 2);
    // 空数据等价 drop;未知位置 drop 幂等。
    assert!(renderer.upload_section((0, 5, 0), &[], &[]));
    renderer.drop_section((9, 9, 9));
    assert_eq!(renderer.total_faces(), 1);
}

#[test]
fn atlas_upload_validates_length() {
    let Some(mut renderer) = renderer_or_skip(16, 16) else {
        return;
    };
    assert!(!renderer.upload_atlas(0, &[]));
    assert!(!renderer.upload_atlas(2, &[0u8; 10]));
    let bytes_per_layer: usize = (0..ATLAS_MIPS)
        .map(|m| {
            let s = (ATLAS_TEX_SIZE >> m).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![0u8; bytes_per_layer]));
}

#[test]
fn frame_with_sections_and_hiz_second_frame_is_stable() {
    let Some(mut renderer) = renderer_or_skip(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..ATLAS_MIPS)
        .map(|m| {
            let s = (ATLAS_TEX_SIZE >> m).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![128u8; bytes_per_layer]));
    // 一个 section、若干 packed face(全零 face 也会经过 cull 与绘制
    // 路径,验证管线兼容性;图像正确性由 Go 侧双后端对照保证)。
    assert!(renderer.upload_section((0, 5, 0), &[0u8; 64], &[]));
    let mut frame = empty_frame();
    frame.visible = vec![(0, 5, 0), (9, 9, 9)];
    renderer.render_frame(&frame);
    let mut first = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut first));
    // 第二帧相机不动:走 HiZ 启用路径,图像必须稳定。
    renderer.render_frame(&frame);
    let mut second = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut second));
    assert_eq!(first, second, "HiZ 启用帧不得改变图像");
}
