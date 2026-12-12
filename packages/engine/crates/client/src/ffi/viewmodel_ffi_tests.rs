use super::*;

/// 构造 layout v2 帧:头 + 零可见 section + 给定 TLV 段字节。
fn viewmodel_v2_frame(passes: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; FRAME_HEADER_BYTES];
    frame[188..192].copy_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(passes);
    frame
}

fn viewmodel_tlv(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// 经 render_frame 入口驱动解析:解析成功但句柄未知返回 WINDOW——以此
/// 区分接受与拒绝,无需 GPU。
fn viewmodel_parse_status(frame: &[u8]) -> u32 {
    // SAFETY: 指针来自有效切片。
    unsafe { mornlea_client_render_frame(CLIENT_ABI_VERSION, 0xF00D, frame.as_ptr(), frame.len()) }
}

#[test]
fn viewmodel_tag_is_next_free_value() {
    // tag 1..10 已占用(tag 9 退役仍保留拒绝语义),viewmodel 取下一个
    // 空闲值 11;其后天气状态 12、降水 13、投射物 14 跟进,白名单上界
    // 同步覆盖到 14。
    assert_eq!(FRAME_TAG_VIEWMODEL, 11);
    assert_eq!(FRAME_TAG_MAX, 14);
}

#[test]
fn viewmodel_segment_decodes_into_struct() {
    // 定长 viewmodel 实例流(96 字节/实例,与 avatar 同布局)原样解码入结构。
    let payload = vec![0x5Au8; 192];
    let frame = viewmodel_v2_frame(&viewmodel_tlv(FRAME_TAG_VIEWMODEL, &payload));
    let input = parse_frame(&frame).expect("合法 viewmodel 段必须解析成功");
    assert_eq!(input.viewmodel_instances, payload);
    assert!(input.avatar_instances.is_empty());
    assert!(input.crack_instances.is_empty());
}

#[test]
fn viewmodel_segment_absent_leaves_struct_empty() {
    // 无段帧的结构字段为空:无 viewmodel 输入的帧与旧版本逐字节一致的前提。
    let mut passes = Vec::new();
    passes.extend(viewmodel_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(viewmodel_tlv(FRAME_TAG_CRACK, &[0u8; 80]));
    let input = parse_frame(&viewmodel_v2_frame(&passes)).expect("既有段组合必须解析成功");
    assert!(input.viewmodel_instances.is_empty());
}

#[test]
fn viewmodel_segment_coexists_with_existing_segments() {
    let mut passes = Vec::new();
    passes.extend(viewmodel_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(viewmodel_tlv(FRAME_TAG_CRACK, &[0u8; 80]));
    passes.extend(viewmodel_tlv(FRAME_TAG_VIEWMODEL, &[0xA5u8; 96]));
    assert_eq!(
        viewmodel_parse_status(&viewmodel_v2_frame(&passes)),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "合法 viewmodel 组合帧应通过解析并因句柄未知被拒"
    );
}

#[test]
fn viewmodel_segment_duplicate_and_unknown_tag_rejected() {
    // 每类段至多出现一次。
    let mut dup = viewmodel_tlv(FRAME_TAG_VIEWMODEL, &[0u8; 96]);
    dup.extend(viewmodel_tlv(FRAME_TAG_VIEWMODEL, &[0u8; 96]));
    assert_eq!(
        viewmodel_parse_status(&viewmodel_v2_frame(&dup)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 白名单上界之外(15)拒绝。
    assert_eq!(
        viewmodel_parse_status(&viewmodel_v2_frame(&viewmodel_tlv(15, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}

#[test]
fn viewmodel_wrong_abi_wins_over_bad_content() {
    // 错误 ABI 优先于 viewmodel 内容检查:版本错即回 ABI_VERSION,不读
    // viewmodel 输入、不改变渲染器状态(此处负载长度非法也须先报版本错)。
    let v18 = CLIENT_ABI_VERSION - 1;
    assert_eq!(v18, 18, "被测旧版本必须是 v19 的直接前代");
    let frame = viewmodel_v2_frame(&viewmodel_tlv(FRAME_TAG_VIEWMODEL, &[0u8; 6]));
    // SAFETY: 指针来自有效切片;ABI 校验先于一切解析。
    let status = unsafe { mornlea_client_render_frame(v18, 0xF00D, frame.as_ptr(), frame.len()) };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_ABI_VERSION);
}
