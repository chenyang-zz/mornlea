use super::*;

/// 构造 layout v2 帧:头 + 零可见 section + 给定 TLV 段字节。
fn weather_v2_frame(passes: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; FRAME_HEADER_BYTES];
    frame[188..192].copy_from_slice(&2u32.to_le_bytes());
    frame.extend_from_slice(passes);
    frame
}

fn weather_tlv(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn gray_bytes(gray: f32) -> [u8; 4] {
    gray.to_le_bytes()
}

/// 经 render_frame 入口驱动解析:解析成功但句柄未知返回 WINDOW——以此
/// 区分接受与拒绝,无需 GPU。
fn weather_parse_status(frame: &[u8]) -> u32 {
    // SAFETY: 指针来自有效切片。
    unsafe { mornlea_client_render_frame(CLIENT_ABI_VERSION, 0xF00D, frame.as_ptr(), frame.len()) }
}

#[test]
fn weather_tags_are_next_free_values() {
    // tag 1..11 已占用(tag 9 退役仍保留拒绝语义),天气状态取下一个空闲
    // 值 12,降水实例取 13,投射物实例跟进 14,白名单上界同步覆盖到 14。
    assert_eq!(FRAME_TAG_WEATHER, 12);
    assert_eq!(FRAME_TAG_PRECIP, 13);
    assert_eq!(FRAME_TAG_PROJECTILE, 14);
    assert_eq!(FRAME_TAG_MAX, 14);
}

#[test]
fn weather_state_decodes_gray_into_struct() {
    // 4 字节灰度 f32 原样解码入结构,降水段为空。
    let frame = weather_v2_frame(&weather_tlv(FRAME_TAG_WEATHER, &gray_bytes(0.5)));
    let input = parse_frame(&frame).expect("合法天气状态段必须解析成功");
    assert_eq!(input.weather_gray, 0.5);
    assert!(input.precip_instances.is_empty());
}

#[test]
fn precip_segment_decodes_into_struct() {
    // 定长降水实例流(96 字节/实例,与 avatar 同布局)原样解码入结构。
    let payload = vec![0x5Au8; 192];
    let frame = weather_v2_frame(&weather_tlv(FRAME_TAG_PRECIP, &payload));
    let input = parse_frame(&frame).expect("合法降水段必须解析成功");
    assert_eq!(input.precip_instances, payload);
    assert_eq!(input.weather_gray, 0.0);
}

#[test]
fn weather_segments_absent_leave_struct_default() {
    // 无段帧的结构字段为默认(灰度 0、降水空):晴天帧与旧版本逐字节一致的前提。
    let mut passes = Vec::new();
    passes.extend(weather_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(weather_tlv(FRAME_TAG_VIEWMODEL, &[0u8; 96]));
    let input = parse_frame(&weather_v2_frame(&passes)).expect("既有段组合必须解析成功");
    assert_eq!(input.weather_gray, 0.0);
    assert!(input.precip_instances.is_empty());
}

#[test]
fn weather_segments_coexist_with_existing_segments() {
    let mut passes = Vec::new();
    passes.extend(weather_tlv(FRAME_TAG_AVATAR, &[0u8; 8]));
    passes.extend(weather_tlv(FRAME_TAG_VIEWMODEL, &[0xA5u8; 96]));
    passes.extend(weather_tlv(FRAME_TAG_WEATHER, &gray_bytes(0.75)));
    passes.extend(weather_tlv(FRAME_TAG_PRECIP, &[0xA5u8; 96]));
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&passes)),
        MORNLEA_CLIENT_STATUS_WINDOW,
        "合法天气组合帧应通过解析并因句柄未知被拒"
    );
}

#[test]
fn weather_segments_duplicate_and_bad_content_rejected() {
    // 每类段至多出现一次。
    let mut dup = weather_tlv(FRAME_TAG_WEATHER, &gray_bytes(0.5));
    dup.extend(weather_tlv(FRAME_TAG_WEATHER, &gray_bytes(0.5)));
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&dup)),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 白名单上界之外(15)拒绝。
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&weather_tlv(15, &[0u8; 4]))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 状态段长度非 4、灰度非有限或越界拒绝。
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&weather_tlv(
            FRAME_TAG_WEATHER,
            &[0u8; 8]
        ))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&weather_tlv(
            FRAME_TAG_WEATHER,
            &gray_bytes(f32::NAN)
        ))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        weather_parse_status(&weather_v2_frame(&weather_tlv(
            FRAME_TAG_WEATHER,
            &gray_bytes(1.5)
        ))),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}

#[test]
fn weather_wrong_abi_wins_over_bad_content() {
    // 错误 ABI 优先于天气内容检查:版本错即回 ABI_VERSION,不读天气输入、
    // 不改变渲染器状态(此处负载长度非法也须先报版本错)。
    let old = CLIENT_ABI_VERSION - 1;
    assert_eq!(old, 18, "被测旧版本必须是 v19 的直接前代");
    let frame = weather_v2_frame(&weather_tlv(FRAME_TAG_WEATHER, &[0u8; 6]));
    // SAFETY: 指针来自有效切片;ABI 校验先于一切解析。
    let status = unsafe { mornlea_client_render_frame(old, 0xF00D, frame.as_ptr(), frame.len()) };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_ABI_VERSION);
}
