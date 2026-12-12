use super::FrameResult;
use super::tests_support::*;

/// 文本段的结构校验:合法段(含零实例)通过,布局违约在渲染前拒绝。
/// 视觉正确性由 Go 侧双后端整帧对照保证。
#[test]
fn text_segments_validate_before_render() {
    let Some(mut renderer) = renderer_or_skip_pub(32, 32) else {
        return;
    };
    // 名牌:96B 相机 + 1 背景 + 0 字形。
    let mut name_tag = vec![0u8; 96];
    name_tag.extend_from_slice(&1u32.to_le_bytes());
    name_tag.extend_from_slice(&0u32.to_le_bytes());
    name_tag.extend_from_slice(&[0u8; 64]);
    let mut frame = empty_frame_pub();
    frame.name_tag_vertices = name_tag;
    assert_eq!(
        renderer.render_frame(&frame),
        FrameResult::Rendered,
        "合法名牌段必须通过"
    );

    // HUD:16B viewport + 1 quad + 1 glyph(HUD 图集未上传时跳过绘制,
    // 但解析必须通过)。
    let mut hud = vec![0u8; 16];
    hud.extend_from_slice(&1u32.to_le_bytes());
    hud.extend_from_slice(&1u32.to_le_bytes());
    hud.extend_from_slice(&[0u8; 96]);
    let mut hud_frame = empty_frame_pub();
    hud_frame.hud_vertices = hud;
    assert_eq!(
        renderer.render_frame(&hud_frame),
        FrameResult::Rendered,
        "合法 HUD 段必须通过"
    );

    // 面板:声明计数与字节不符必须拒绝。
    let mut bad_debug = vec![0u8; 16];
    bad_debug.extend_from_slice(&2u32.to_le_bytes());
    bad_debug.extend_from_slice(&0u32.to_le_bytes());
    bad_debug.extend_from_slice(&[0u8; 48]);
    let mut bad_frame = empty_frame_pub();
    bad_frame.debug_vertices = bad_debug;
    assert_eq!(
        renderer.render_frame(&bad_frame),
        FrameResult::Invalid,
        "计数与字节不符必须拒绝"
    );

    // 名牌段短于相机头必须拒绝。
    let mut short_frame = empty_frame_pub();
    short_frame.name_tag_vertices = vec![0u8; 40];
    assert_eq!(renderer.render_frame(&short_frame), FrameResult::Invalid);
}
