use super::*;

/// 上传字形图集矩形(R8);越界/长度不符拒绝且不写纹理。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_upload_glyph_rect(
    abi_version: u32,
    handle: u64,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    pixels: *const u8,
    pixels_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if pixels.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // SAFETY: pixels 非空,调用方保证 pixels_len 字节可读。
            let data = unsafe { std::slice::from_raw_parts(pixels, pixels_len) };
            if renderer.upload_glyph_rect(x, y, width, height, data) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 上传 HUD 图集(RGBA,一次性;重复上传替换);长度不符拒绝。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_upload_hud_atlas(
    abi_version: u32,
    handle: u64,
    width: u32,
    height: u32,
    pixels: *const u8,
    pixels_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if pixels.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // SAFETY: pixels 非空,调用方保证 pixels_len 字节可读。
            let data = unsafe { std::slice::from_raw_parts(pixels, pixels_len) };
            if renderer.upload_hud_atlas(width, height, data) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 上传/替换一个远环 tile 的壳 quad 字节流(20 字节/quad 的 LE 编码,
/// 布局与 engine `mornlea_lod_shell` 输出逐字一致;空等价 drop)。
/// 整 tile 替换语义:重复上传同 tile 即整体替换。流非法返回
/// INVALID_ARGUMENT,tile 表容量耗尽返回 CAPACITY。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_upload_lod_tile(
    abi_version: u32,
    handle: u64,
    tile_x: i32,
    tile_z: i32,
    quads: *const u8,
    quads_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if !quads_len.is_multiple_of(crate::render::lod::LOD_QUAD_BYTES)
        || (quads.is_null() && quads_len != 0)
    {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            let data = if quads_len == 0 {
                &[][..]
            } else {
                // SAFETY: quads 非空,调用方保证 quads_len 字节可读。
                unsafe { std::slice::from_raw_parts(quads, quads_len) }
            };
            match renderer.upload_lod_tile((tile_x, tile_z), data) {
                Ok(()) => MORNLEA_CLIENT_STATUS_OK,
                Err(crate::render::lod::LodUploadError::Invalid) => {
                    MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
                }
                Err(crate::render::lod::LodUploadError::Capacity) => MORNLEA_CLIENT_STATUS_CAPACITY,
            }
        })
    })
}

/// 丢弃一个远环 tile;不存在时为幂等空操作。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_drop_lod_tile(
    abi_version: u32,
    handle: u64,
    tile_x: i32,
    tile_z: i32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            if renderer.drop_lod_tile((tile_x, tile_z)) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 设置远环距离雾参数(Ruling 14 参数化):`start` 起雾距离、`full`
/// 全雾距离(block)。入口校验 start > 0 且 full > start(NaN 天然被拒),
/// 违约返回 INVALID_ARGUMENT 且校验先于句柄查找(不触碰任何渲染器
/// 状态);渲染器内的默认值 768/1152 锚定 lodFarMultiplier=3 的默认
/// 几何,非默认倍率的推导接线由上层(5.2)按配置计算后调用本出口。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_set_lod_fog(
    abi_version: u32,
    handle: u64,
    start: f32,
    full: f32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if !(start > 0.0 && full > start) {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // 入口校验已通过;渲染器层同契约再校验一次(防御直连调用方),
            // 除 prepared batch 冻结外恒为 true。
            if renderer.set_lod_fog(start, full) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 创建窗口模式渲染器:`window_handle` 必须是本线程窗口表中的有效句柄
/// (winit 窗口与其表同线程);渲染器句柄写入 `out_handle` 并存入全局表。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_create_windowed(
    abi_version: u32,
    window_handle: u64,
    out_handle: *mut u64,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out_handle.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        let (window, width, height) = match WINDOWS.with(|windows| {
            windows.borrow().get(&window_handle).and_then(|entry| {
                entry.shared_window().map(|window| {
                    let size = window.inner_size();
                    (window, size.width.max(1), size.height.max(1))
                })
            })
        }) {
            Some(parts) => parts,
            None => return MORNLEA_CLIENT_STATUS_WINDOW,
        };
        let renderer = match OffscreenRenderer::new_windowed(window, width, height) {
            Ok(renderer) => renderer,
            Err(RenderCreateError::Adapter) => return MORNLEA_CLIENT_STATUS_ADAPTER,
            Err(RenderCreateError::Device) => return MORNLEA_CLIENT_STATUS_WINDOW,
        };
        let handle = NEXT_RENDER_HANDLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        RENDERERS
            .lock()
            .expect("渲染器表锁中毒")
            .get_or_insert_with(HashMap::new)
            .insert(handle, renderer);
        // SAFETY: out_handle 已判非空,只在完整成功后写一次。
        unsafe { out_handle.write(handle) };
        MORNLEA_CLIENT_STATUS_OK
    })
}

/// 调整渲染器输出尺寸:重建 color/depth/HiZ,窗口模式重配 surface。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_resize(
    abi_version: u32,
    handle: u64,
    width: u32,
    height: u32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if width == 0 || height == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            if renderer.resize(width, height) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}
/// 排空 client ABI v12 引入、v14 保留的版本化 JSON UI 事件信封:只有完整信封能装入 `out`
/// 时才写入并清空队列，把实际字节数写入 `*out_written`。容量不足返回
/// `MORNLEA_CLIENT_STATUS_CAPACITY`，三个对象均保持不变。
///
/// 入口校验(ABI 版本、`out` 与 `out_written` 非空)先于句柄查找；校验失败
/// 不触碰调用方对象。空队列写 0 字节(无 UI 状态的空结果);信封内容为
/// `{"v":1,"events":[...]}`,事件按 WebView 产生顺序出现,单批至多 64 条,
/// 深层校验(未知动作/越界字段)由 Go 消费侧执行。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_drain_ui_events(
    abi_version: u32,
    handle: u64,
    out: *mut u8,
    out_len: usize,
    out_written: *mut usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out.is_null() || out_written.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // SAFETY: out 非空，调用方保证 `out_len` 字节可写。
            let out = unsafe { std::slice::from_raw_parts_mut(out, out_len) };
            finish_ui_event_drain(renderer.drain_ui_events(out), out_written)
        })
    })
}

/// 把排空结果映射为 FFI 状态；只有成功才写 `out_written`，失败路径保持调用
/// 方 marker 不变。调用方必须先保证指针非空且可写。
pub(in crate::ffi) fn finish_ui_event_drain(
    result: Result<usize, crate::bridge::DrainError>,
    out_written: *mut usize,
) -> u32 {
    match result {
        Ok(written) => {
            // SAFETY:出口已校验指针；纯函数测试同样传入有效局部变量。
            unsafe { out_written.write(written) };
            MORNLEA_CLIENT_STATUS_OK
        }
        Err(crate::bridge::DrainError::Capacity) => MORNLEA_CLIENT_STATUS_CAPACITY,
    }
}
