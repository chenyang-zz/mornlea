use super::*;

/// 构造 layout v2 帧:头 + 0 个可见 section + 给定 TLV 段字节。
fn v2_frame(passes: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; FRAME_HEADER_BYTES];
    frame[188..192].copy_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(passes);
    frame
}

fn tlv(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// 经 render_frame 入口驱动解析:解析失败返回 INVALID_ARGUMENT,
/// 解析成功但句柄未知返回 WINDOW——以此区分接受与拒绝,无需 GPU。
fn parse_status(frame: &[u8]) -> u32 {
    // SAFETY: 指针来自有效切片。
    unsafe { mornlea_client_render_frame(CLIENT_ABI_VERSION, 0xF00D, frame.as_ptr(), frame.len()) }
}

#[test]
fn v2_pass_segments_parse_matrix() {
    // 合法:每类 tag 一次 + overlay 4 字节。
    let mut passes = Vec::new();
    passes.extend(tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(tlv(FRAME_TAG_DROP, &[0u8; 4]));
    passes.extend(tlv(FRAME_TAG_OUTLINE, &[0u8; 16]));
    passes.extend(tlv(FRAME_TAG_OVERLAY, &0.5f32.to_le_bytes()));
    passes.extend(tlv(FRAME_TAG_NAME_TAG, &[0u8; 32]));
    passes.extend(tlv(FRAME_TAG_HUD, &[0u8; 32]));
    passes.extend(tlv(FRAME_TAG_DEBUG, &[]));
    assert_eq!(
        parse_status(&v2_frame(&passes)),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "合法 v2 帧应通过解析并因句柄未知被拒"
    );

    // 空 pass 段序列同样合法(v2 允许零段)。
    assert_eq!(parse_status(&v2_frame(&[])), MORNLEA_CLIENT_STATUS_WINDOW);

    // 未知 tag(15 超出白名单 1..=14)。
    assert_eq!(
        parse_status(&v2_frame(&tlv(15, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 已退役 tag 9(v8–v11 的菜单 UI 段):与未知 tag 同路径拒绝,
    // 先于句柄查找、不触碰渲染器状态。
    assert_eq!(
        parse_status(&v2_frame(&tlv(9, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 退役 UI 段的真实形状(layout v1 菜单段字节,非 4 对齐)同样拒绝:
    // v12 起该段不再有任何合法形态。
    let mut retired_ui = Vec::new();
    retired_ui.extend_from_slice(&1u32.to_le_bytes());
    retired_ui.extend_from_slice(&1u32.to_le_bytes());
    retired_ui.extend_from_slice(&0u32.to_le_bytes());
    retired_ui.extend_from_slice(&[0u8; 2]);
    assert_eq!(
        parse_status(&v2_frame(&tlv(9, &retired_ui))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 重复段。
    let mut dup = tlv(FRAME_TAG_HUD, &[0u8; 4]);
    dup.extend(tlv(FRAME_TAG_HUD, &[0u8; 4]));
    assert_eq!(
        parse_status(&v2_frame(&dup)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 长度越界(声明超过剩余字节)。
    let mut overflow = Vec::new();
    overflow.extend_from_slice(&FRAME_TAG_AVATAR.to_le_bytes());
    overflow.extend_from_slice(&64u32.to_le_bytes());
    overflow.extend_from_slice(&[0u8; 8]);
    assert_eq!(
        parse_status(&v2_frame(&overflow)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 长度非 4 对齐。
    assert_eq!(
        parse_status(&v2_frame(&tlv(FRAME_TAG_NAME_TAG, &[0u8; 6]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // overlay 段长度必须为 4。
    assert_eq!(
        parse_status(&v2_frame(&tlv(FRAME_TAG_OVERLAY, &[0u8; 8]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 截断的 TLV 头。
    assert_eq!(
        parse_status(&v2_frame(&[1, 0, 0])),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 非法 layout version。
    let mut bad_layout = vec![0u8; FRAME_HEADER_BYTES];
    bad_layout[188..192].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(
        parse_status(&bad_layout),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // v1(layout 0)带尾随字节拒绝。
    let mut v1_trailing = vec![0u8; FRAME_HEADER_BYTES + 4];
    v1_trailing[188] = 0;
    assert_eq!(
        parse_status(&v1_trailing),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}

/// tag 10(采掘裂纹实例段)的解析矩阵:合法段、与其他 pass 段共存、
/// 重复段拒绝、长度非 4 对齐拒绝。tag 10 是 client ABI v14 内追加的
/// 段(不升 ABI):payload 为 80 字节/实例的定长数组,与其他实例段
/// 共用同一套 TLV 结构约束。
#[test]
fn crack_segment_parse_matrix() {
    // 合法:恰 1 个 80 字节实例(当前呈现容量上限)。
    assert_eq!(
        parse_status(&v2_frame(&tlv(FRAME_TAG_CRACK, &[0u8; 80]))),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "合法 crack 段应通过解析并因句柄未知被拒"
    );

    // 与既有段共存:avatar、outline 与 crack 三段同帧逐一解析。
    let mut passes = Vec::new();
    passes.extend(tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(tlv(FRAME_TAG_OUTLINE, &[0u8; 16]));
    passes.extend(tlv(FRAME_TAG_CRACK, &[0u8; 80]));
    assert_eq!(
        parse_status(&v2_frame(&passes)),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "crack 段应能与既有段共存解析"
    );

    // 重复 tag 10 段拒绝(每类段至多出现一次)。
    let mut dup = tlv(FRAME_TAG_CRACK, &[0u8; 80]);
    dup.extend(tlv(FRAME_TAG_CRACK, &[0u8; 80]));
    assert_eq!(
        parse_status(&v2_frame(&dup)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );

    // 长度非 4 对齐拒绝(统一对齐约束同样约束新段)。
    assert_eq!(
        parse_status(&v2_frame(&tlv(FRAME_TAG_CRACK, &[0u8; 6]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}
