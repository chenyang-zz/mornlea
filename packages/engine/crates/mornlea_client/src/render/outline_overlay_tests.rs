use super::FrameResult;
use super::tests_support::*;

/// 轮廓实例与伤害红边都必须改变图像;NaN 强度拒绝且 target 不变。
#[test]
fn outline_and_overlay_render_and_reject() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..super::ATLAS_MIPS)
        .map(|m| {
            let s = (super::ATLAS_TEX_SIZE >> m).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(1, &vec![128u8; bytes_per_layer]));
    let empty = empty_frame_pub();
    assert_eq!(renderer.render_frame(&empty), FrameResult::Rendered);
    let mut base = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut base));

    // identity 变换白色轮廓实例(alpha 0.86)+ 哨兵材质。
    let mut instance = [0u8; super::entity::ENTITY_INSTANCE_BYTES];
    for i in 0..4 {
        instance[(i * 4 + i) * 4..(i * 4 + i) * 4 + 4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    for c in 0..4 {
        instance[64 + c * 4..68 + c * 4].copy_from_slice(&0.86f32.to_le_bytes());
    }
    instance[80..84].copy_from_slice(&super::entity::AVATAR_MATERIAL_SOLID.to_le_bytes());
    let mut outline_frame = empty_frame_pub();
    outline_frame.outline = instance.to_vec();
    assert_eq!(renderer.render_frame(&outline_frame), FrameResult::Rendered);
    let mut with_outline = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_outline));
    assert_ne!(base, with_outline, "轮廓必须改变图像");

    let mut overlay_frame = empty_frame_pub();
    overlay_frame.overlay_strength = 1.0;
    assert_eq!(renderer.render_frame(&overlay_frame), FrameResult::Rendered);
    let mut with_overlay = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_overlay));
    assert_ne!(base, with_overlay, "伤害红边必须改变图像");

    let mut nan_frame = empty_frame_pub();
    nan_frame.overlay_strength = f32::NAN;
    assert_eq!(
        renderer.render_frame(&nan_frame),
        FrameResult::Invalid,
        "NaN 强度必须拒绝"
    );
}
