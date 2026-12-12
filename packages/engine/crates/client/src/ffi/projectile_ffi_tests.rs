use super::*;

/// 构造 layout v2 帧:头 + 零可见 section + 给定 TLV 段字节。
fn projectile_v2_frame(passes: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; FRAME_HEADER_BYTES];
    frame[188..192].copy_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(passes);
    frame
}

fn projectile_tlv(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// 经 render_frame 入口驱动解析:解析成功但句柄未知返回 WINDOW——以此
/// 区分接受与拒绝,无需 GPU。
fn projectile_parse_status(frame: &[u8]) -> u32 {
    // SAFETY: 指针来自有效切片。
    unsafe { mornlea_client_render_frame(CLIENT_ABI_VERSION, 0xF00D, frame.as_ptr(), frame.len()) }
}

#[test]
fn projectile_tag_is_next_free_value() {
    // tag 1..13 已占用(tag 9 退役仍保留拒绝语义),投射物实例段取下一个
    // 空闲值 14;白名单上界同步覆盖到 14,client ABI 保持 v19 不变。
    assert_eq!(FRAME_TAG_PROJECTILE, 14);
    assert_eq!(FRAME_TAG_MAX, 14);
}

#[test]
fn projectile_segment_decodes_into_struct() {
    // 定长投射物实例流(96 字节/实例,与 avatar 同布局)原样解码入结构。
    let payload = vec![0x5Au8; 192];
    let frame = projectile_v2_frame(&projectile_tlv(FRAME_TAG_PROJECTILE, &payload));
    let input = parse_frame(&frame).expect("合法投射物段必须解析成功");
    assert_eq!(input.projectile_instances, payload);
    assert!(input.precip_instances.is_empty());
    assert!(input.avatar_instances.is_empty());
}

#[test]
fn projectile_segment_absent_leaves_struct_empty() {
    // 无段帧的结构字段为空:无投射物输入的帧与旧版本逐字节一致的前提。
    let mut passes = Vec::new();
    passes.extend(projectile_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(projectile_tlv(FRAME_TAG_PRECIP, &[0u8; 96]));
    let input = parse_frame(&projectile_v2_frame(&passes)).expect("既有段组合必须解析成功");
    assert!(input.projectile_instances.is_empty());
}

#[test]
fn projectile_segment_coexists_with_existing_segments() {
    let mut passes = Vec::new();
    passes.extend(projectile_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(projectile_tlv(FRAME_TAG_VIEWMODEL, &[0xA5u8; 96]));
    passes.extend(projectile_tlv(FRAME_TAG_WEATHER, &0.5f32.to_le_bytes()));
    passes.extend(projectile_tlv(FRAME_TAG_PRECIP, &[0xA5u8; 96]));
    passes.extend(projectile_tlv(FRAME_TAG_PROJECTILE, &[0xA5u8; 96]));
    assert_eq!(
        projectile_parse_status(&projectile_v2_frame(&passes)),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "合法投射物组合帧应通过解析并因句柄未知被拒"
    );
}

#[test]
fn projectile_segment_duplicate_and_unknown_tag_rejected() {
    // 每类段至多出现一次。
    let mut dup = projectile_tlv(FRAME_TAG_PROJECTILE, &[0u8; 96]);
    dup.extend(projectile_tlv(FRAME_TAG_PROJECTILE, &[0u8; 96]));
    assert_eq!(
        projectile_parse_status(&projectile_v2_frame(&dup)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 白名单上界之外(15)拒绝;tag 9 的退役拒绝语义保持不变。
    assert_eq!(
        projectile_parse_status(&projectile_v2_frame(&projectile_tlv(15, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        projectile_parse_status(&projectile_v2_frame(&projectile_tlv(9, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}
