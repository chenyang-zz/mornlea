use super::*;

/// frame v2 的 TLV pass 段 tag,每类至多出现一次。
pub(in crate::ffi) const FRAME_TAG_AVATAR: u32 = 1;
pub(in crate::ffi) const FRAME_TAG_DROP: u32 = 2;
pub(in crate::ffi) const FRAME_TAG_OUTLINE: u32 = 3;
pub(in crate::ffi) const FRAME_TAG_OVERLAY: u32 = 4;
pub(in crate::ffi) const FRAME_TAG_NAME_TAG: u32 = 5;
pub(in crate::ffi) const FRAME_TAG_HUD: u32 = 6;
pub(in crate::ffi) const FRAME_TAG_DEBUG: u32 = 7;
/// 水下水色叠加段(4 个 f32:RGBA)。client ABI v5 内的追加 tag,不升 ABI 版本。
pub(in crate::ffi) const FRAME_TAG_WATER: u32 = 8;
/// 采掘裂纹实例段(80 字节/实例:mat4 + atlas 层号 f32 + 零填充)。沿
/// client ABI v5 内追加 tag 8 的先例在帧内追加、不升 ABI 版本;tag 9 的
/// 退役语义(v8–v11 菜单 UI 段)被占用故跳过,取下一个空闲值 10。段按
/// 条件追加:流为空时帧字节与引入前逐位一致。
pub(in crate::ffi) const FRAME_TAG_CRACK: u32 = 10;
/// 第一人称双手 viewmodel 实例段(96 字节/实例:与 avatar 同布局,绘制由
/// 后续 change 的相机空间叠加 pass 承担,本版本只解码入结构)。tag 1..10
/// 已占用(tag 9 退役仍保留拒绝语义),取下一个空闲值 11;空流不编码,保证
/// 无 viewmodel 输入的帧与 v16 逐字节一致。client ABI v17 起新增。
pub(in crate::ffi) const FRAME_TAG_VIEWMODEL: u32 = 11;
/// 天气状态段(4 字节:灰度 f32 小端,经 sky uniform 预留位灰化天空与云)。
/// tag 1..11 已占用(tag 9 退役仍保留拒绝语义),取下一个空闲值 12;晴天恒
/// 为空(省略段表达),晴天帧与 v17 逐字节一致。client ABI v18 起新增。
pub(in crate::ffi) const FRAME_TAG_WEATHER: u32 = 12;
/// 降水实例段(96 字节/实例:与 avatar 同布局,形态已由 Go 侧按高度相对雪线
/// 选形)。取天气段之后的下一个空闲值 13;晴天恒为空,晴天帧与 v17 逐字节
/// 一致。client ABI v18 起新增。
pub(in crate::ffi) const FRAME_TAG_PRECIP: u32 = 13;
/// 权威投射物实例段(96 字节/实例:与 avatar 同布局,取向与配色已由 Go 侧
/// 按速度估计与弹种烘焙)。取降水段之后的下一个空闲值 14,帧内追加、不升
/// client ABI(先例 tag 10/11/12/13);无投射物时不编码该段,无段帧与引入
/// 前逐字节一致。
pub(in crate::ffi) const FRAME_TAG_PROJECTILE: u32 = 14;
/// 白名单内的最高 TLV tag。client ABI v12 退役了 v8–v11 的 tag 9 UI 段:
/// 白名单区间虽覆盖到 tag 14,携带 tag 9 段的帧仍由 match 分支与未知 tag
/// 同一路径拒绝,不触碰渲染器状态。
pub(in crate::ffi) const FRAME_TAG_MAX: u32 = 14;

/// 解析 render_frame 输入;违约返回 None。
///
/// header@188 是 layout version:0 为 v1(纯地形,精确长度),2 为 v2
/// (可见列表之后跟 TLV pass 段序列:tag u32 + length u32 + bytes,
/// 各段 length 4 对齐,未知/已退役 tag、越界、重复段拒绝)。
pub(in crate::ffi) fn parse_frame(bytes: &[u8]) -> Option<FrameInput> {
    if bytes.len() < FRAME_HEADER_BYTES {
        return None;
    }
    let read_f32 =
        |offset: usize| f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let read_u32 =
        |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let mut view_proj = [0f32; 16];
    let mut view_proj_inv = [0f32; 16];
    for i in 0..16 {
        view_proj[i] = read_f32(i * 4);
        view_proj_inv[i] = read_f32(64 + i * 4);
    }
    let layout = read_u32(188);
    let visible_count = read_u32(184) as usize;
    if !(layout == 0 || layout == 2) || visible_count > 128 * 1024 {
        return None;
    }
    let sections_end = FRAME_HEADER_BYTES + visible_count * 12;
    if layout == 0 && bytes.len() != sections_end {
        return None;
    }
    if bytes.len() < sections_end {
        return None;
    }
    let mut visible = Vec::with_capacity(visible_count);
    for index in 0..visible_count {
        let offset = FRAME_HEADER_BYTES + index * 12;
        let read_i32 = |o: usize| i32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        visible.push((read_i32(offset), read_i32(offset + 4), read_i32(offset + 8)));
    }
    // v2:可见列表之后消费 TLV pass 段。
    let mut avatar_instances = Vec::new();
    let mut drop_instances = Vec::new();
    let mut outline = Vec::new();
    let mut overlay_strength = 0.0f32;
    let mut water_tint = [0.0f32; 4];
    let mut name_tag_vertices = Vec::new();
    let mut hud_vertices = Vec::new();
    let mut debug_vertices = Vec::new();
    let mut crack_instances = Vec::new();
    let mut viewmodel_instances = Vec::new();
    let mut weather_gray = 0.0f32;
    let mut precip_instances = Vec::new();
    let mut projectile_instances = Vec::new();
    if layout == 2 {
        let mut cursor = sections_end;
        // seen 以 tag 为下标,长度覆盖白名单 1..=14(tag 0 不存在,浪费一格)。
        let mut seen = [false; 15];
        while cursor < bytes.len() {
            if bytes.len() - cursor < 8 {
                return None;
            }
            let tag = read_u32(cursor);
            let length = read_u32(cursor + 4) as usize;
            cursor += 8;
            // 各 pass 段均为定长实例数组(长度天然 4 对齐),对齐检查统一;
            // tag 白名单 1..=14,已退役的 tag 9 与未知 tag 同路径拒绝。
            if !length.is_multiple_of(4) || bytes.len() - cursor < length {
                return None;
            }
            let payload = &bytes[cursor..cursor + length];
            cursor += length;
            let index = tag as usize;
            if !(1..=(FRAME_TAG_MAX as usize)).contains(&index) || seen[index] {
                return None;
            }
            seen[index] = true;
            // 天气内容门(长度、灰度有限 0..=1)见 `render::weather::state_valid`:
            // 4 字节灰度在此直接解码,降水流沿既有实例段纪律原样过境。
            match tag {
                FRAME_TAG_AVATAR => avatar_instances = payload.to_vec(),
                FRAME_TAG_DROP => drop_instances = payload.to_vec(),
                FRAME_TAG_OUTLINE => outline = payload.to_vec(),
                FRAME_TAG_OVERLAY => {
                    if length != 4 {
                        return None;
                    }
                    overlay_strength = f32::from_le_bytes(payload.try_into().unwrap());
                }
                FRAME_TAG_NAME_TAG => name_tag_vertices = payload.to_vec(),
                FRAME_TAG_HUD => hud_vertices = payload.to_vec(),
                FRAME_TAG_DEBUG => debug_vertices = payload.to_vec(),
                FRAME_TAG_WATER => {
                    if length != 16 {
                        return None;
                    }
                    for (index, slot) in water_tint.iter_mut().enumerate() {
                        *slot = f32::from_le_bytes(
                            payload[index * 4..index * 4 + 4].try_into().unwrap(),
                        );
                    }
                }
                FRAME_TAG_CRACK => crack_instances = payload.to_vec(),
                FRAME_TAG_VIEWMODEL => viewmodel_instances = payload.to_vec(),
                FRAME_TAG_WEATHER => {
                    if !weather::state_valid(payload) {
                        return None;
                    }
                    weather_gray = f32::from_le_bytes(payload.try_into().unwrap());
                }
                FRAME_TAG_PRECIP => precip_instances = payload.to_vec(),
                FRAME_TAG_PROJECTILE => projectile_instances = payload.to_vec(),
                _ => return None,
            }
        }
    }
    Some(FrameInput {
        view_proj,
        view_proj_inv,
        pos: [read_f32(128), read_f32(132), read_f32(136)],
        daylight: read_f32(140),
        sun_direction: [read_f32(144), read_f32(148), read_f32(152)],
        star_visibility: read_f32(156),
        sky_color: [read_f32(160), read_f32(164), read_f32(168), read_f32(172)],
        cloud_macro_x: read_u32(176),
        cloud_local: read_f32(180),
        visible,
        avatar_instances,
        drop_instances,
        outline,
        overlay_strength,
        water_tint,
        name_tag_vertices,
        hud_vertices,
        debug_vertices,
        crack_instances,
        viewmodel_instances,
        weather_gray,
        precip_instances,
        projectile_instances,
    })
}

/// 渲染一帧(每帧一次;帧输入为固定头 + 可见 section 列表)。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_frame(
    abi_version: u32,
    handle: u64,
    frame: *const u8,
    frame_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if frame.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        // SAFETY: frame 非空,调用方保证 frame_len 字节可读。
        let bytes = unsafe { std::slice::from_raw_parts(frame, frame_len) };
        let Some(input) = parse_frame(bytes) else {
            return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
        };
        with_renderer(handle, |renderer| {
            frame_result_status(renderer.render_frame(&input))
        })
    })
}

/// 录制离屏 benchmark 批次但不提交。
///
/// `frame` 必须指向 `frame_len` 个可读字节，`repeat` 只接受
/// `1..=BENCHMARK_BATCH_MAX_REPETITIONS`。调用不保留 `frame` 指针；输入、
/// renderer 状态或离屏约束违约时返回 `INVALID_ARGUMENT`，不得替换已有批次。
/// 此入口与 header 的 client ABI v11 声明必须同步。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_prepare_benchmark_batch(
    abi_version: u32,
    handle: u64,
    frame: *const u8,
    frame_len: usize,
    repeat: u32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if frame.is_null() || !(1..=BENCHMARK_BATCH_MAX_REPETITIONS).contains(&repeat) {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        // SAFETY: frame 非空,调用方保证 frame_len 字节可读。
        let bytes = unsafe { std::slice::from_raw_parts(frame, frame_len) };
        let Some(input) = parse_frame(bytes) else {
            return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
        };
        with_renderer(handle, |renderer| {
            frame_result_status(renderer.prepare_benchmark_batch(&input, repeat))
        })
    })
}

/// 提交已录制的离屏 benchmark 批次并等待 GPU 完成。
///
/// 入口消费 renderer 持有的唯一 command buffer；不存在 prepared batch 时返回
/// `INVALID_ARGUMENT`。无裸指针，调用方不转移其他资源所有权；此入口与 header
/// 的 client ABI v11 声明必须同步。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_submit_benchmark_batch(
    abi_version: u32,
    handle: u64,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            frame_result_status(renderer.submit_benchmark_batch())
        })
    })
}

/// 阻塞回读离屏 BGRA 图像;`out_len` 必须恰为 width×height×4。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_readback(
    abi_version: u32,
    handle: u64,
    out: *mut u8,
    out_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            if out_len != renderer.output_bytes() {
                return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
            }
            // SAFETY: out 非空且长度已校验,调用方保证可写。
            let out = unsafe { std::slice::from_raw_parts_mut(out, out_len) };
            if renderer.readback(out) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                // 窗口模式不支持回读。
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}
