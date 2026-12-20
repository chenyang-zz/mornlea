use super::FrameResult;
use super::entity;
use super::tests_support::*;

/// 单个红色 avatar 实例(identity 变换)在 identity 相机下必然覆盖
/// 画面中心:实体 pass 输出必须改变图像,且非法 instance 段被拒绝。
/// atlas 预热后纯色分支像素与变更前一致,哨兵材质走原纯色路径。
#[test]
fn avatar_instances_render_and_invalid_lengths_reject() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    // 实体 pass 与 terrain 同图集:预热上传单层不透明 atlas,纯色分支
    // 不采样但绑定必须存在。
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

    // identity mat4(列主序)+ 红色 + 哨兵材质 + 保留零填充。
    let mut instance = [0u8; entity::ENTITY_INSTANCE_BYTES];
    for i in 0..4 {
        instance[(i * 4 + i) * 4..(i * 4 + i) * 4 + 4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    instance[64..68].copy_from_slice(&1.0f32.to_le_bytes());
    instance[76..80].copy_from_slice(&1.0f32.to_le_bytes());
    instance[80..84].copy_from_slice(&entity::AVATAR_MATERIAL_SOLID.to_le_bytes());
    let mut frame = empty_frame_pub();
    frame.avatar_instances = instance.to_vec();
    assert_eq!(renderer.render_frame(&frame), FrameResult::Rendered);
    let mut with_avatar = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_avatar));
    assert_ne!(base, with_avatar, "avatar 实例必须改变图像");

    // 掉落物走同一路径:同一实例流经 drop 段也必须生效。
    let mut drop_frame = empty_frame_pub();
    drop_frame.drop_instances = instance.to_vec();
    assert_eq!(renderer.render_frame(&drop_frame), FrameResult::Rendered);
    let mut with_drop = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_drop));
    assert_ne!(base, with_drop, "掉落物实例必须改变图像");

    // 贴图分支:同变换、材质层号 0(已上传的不透明 atlas),必须同样
    // 改变图像且与纯色红输出不同(采样像素非纯色路径)。
    let mut textured = instance;
    textured[80..84].copy_from_slice(&0u32.to_le_bytes());
    let mut tex_frame = empty_frame_pub();
    tex_frame.avatar_instances = textured.to_vec();
    assert_eq!(renderer.render_frame(&tex_frame), FrameResult::Rendered);
    let mut with_tex = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut with_tex));
    assert_ne!(base, with_tex, "贴图实例必须改变图像");
    assert_ne!(with_avatar, with_tex, "贴图输出不得与纯色红输出逐字节相同");

    // 非 96 倍数与超容量拒绝,且 target 保持上一帧内容。
    let mut bad = empty_frame_pub();
    bad.avatar_instances = vec![0u8; 100];
    assert_eq!(renderer.render_frame(&bad), FrameResult::Invalid);
    let mut after_bad = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut after_bad));
    assert_eq!(with_tex, after_bad, "拒绝帧不得触碰 target");
    let mut oversized = empty_frame_pub();
    oversized.avatar_instances =
        vec![0u8; (entity::AVATAR_MAX_INSTANCES + 1) * entity::ENTITY_INSTANCE_BYTES];
    assert_eq!(renderer.render_frame(&oversized), FrameResult::Invalid);
}

/// 物品图层正视仍显示完整轮廓，侧视时四个窄面全丢弃；紧邻范围外的世界
/// 材质在同一侧视几何上仍可见，证明共享 shader 没有改变其他实体分支。
#[test]
fn item_icon_flake_renders_broad_faces_without_card_edges() {
    let Some(mut renderer) = renderer_or_skip_pub(64, 64) else {
        return;
    };
    let bytes_per_layer: usize = (0..super::ATLAS_MIPS)
        .map(|m| {
            let s = (super::ATLAS_TEX_SIZE >> m).max(1) as usize;
            s * s * 4
        })
        .sum();
    assert!(renderer.upload_atlas(112, &vec![192u8; bytes_per_layer * 112]));

    let empty = empty_frame_pub();
    assert_eq!(renderer.render_frame(&empty), FrameResult::Rendered);
    let mut base = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut base));

    let instance = |material: u32, side_view: bool| {
        let mut bytes = [0u8; entity::ENTITY_INSTANCE_BYTES];
        let matrix = if side_view {
            [
                0.0f32, 0.0, -0.8, 0.0, 0.0, 0.8, 0.0, 0.0, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0,
            ]
        } else {
            [
                0.8f32, 0.0, 0.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.0, 0.0, 0.2, 0.0, 0.0, 0.0, 0.5, 1.0,
            ]
        };
        for (index, value) in matrix.into_iter().enumerate() {
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[76..80].copy_from_slice(&1.0f32.to_le_bytes());
        bytes[80..84].copy_from_slice(&material.to_le_bytes());
        bytes
    };

    let mut front = empty_frame_pub();
    front.drop_instances = instance(81, false).to_vec();
    assert_eq!(renderer.render_frame(&front), FrameResult::Rendered);
    let mut front_pixels = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut front_pixels));
    assert_ne!(front_pixels, base, "物品图层的 ±Z 大面必须可见");

    let mut item_side = empty_frame_pub();
    item_side.drop_instances = instance(81, true).to_vec();
    assert_eq!(renderer.render_frame(&item_side), FrameResult::Rendered);
    let mut item_side_pixels = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut item_side_pixels));
    assert_eq!(item_side_pixels, base, "物品图层侧视不得留下卡片窄边");

    let mut world_side = empty_frame_pub();
    world_side.drop_instances = instance(0, true).to_vec();
    assert_eq!(renderer.render_frame(&world_side), FrameResult::Rendered);
    let mut world_side_pixels = vec![0u8; 64 * 64 * 4];
    assert!(renderer.readback(&mut world_side_pixels));
    assert_ne!(world_side_pixels, base, "范围外世界材质侧面必须保持可见");
}
