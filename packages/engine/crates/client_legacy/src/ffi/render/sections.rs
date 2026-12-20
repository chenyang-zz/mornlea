use super::*;

/// 创建离屏渲染器并写出句柄;无 GPU 适配器返回 ADAPTER 状态。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_create(
    abi_version: u32,
    width: u32,
    height: u32,
    out_handle: *mut u64,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if out_handle.is_null() || width == 0 || height == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        let renderer = match OffscreenRenderer::new(width, height) {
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

/// 销毁渲染器;重复销毁返回 WINDOW 状态。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_destroy(
    abi_version: u32,
    handle: u64,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        let removed = RENDERERS
            .lock()
            .expect("渲染器表锁中毒")
            .get_or_insert_with(HashMap::new)
            .remove(&handle);
        match removed {
            Some(renderer) => {
                drop(renderer);
                MORNLEA_CLIENT_STATUS_OK
            }
            None => MORNLEA_CLIENT_STATUS_WINDOW,
        }
    })
}

/// 上传材质 atlas(逐 layer、逐 mip 的 RGBA 字节,长度必须精确匹配)。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_upload_atlas(
    abi_version: u32,
    handle: u64,
    layers: u32,
    pixels: *const u8,
    pixels_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if pixels.is_null() || layers == 0 {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // SAFETY: pixels 非空,调用方保证 pixels_len 字节可读。
            let data = unsafe { std::slice::from_raw_parts(pixels, pixels_len) };
            if renderer.upload_atlas(layers, data) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 上传/替换一个 section 的两条 packed face 字节流(各自长度均为 8 的倍数;
/// 两条都空等价 drop)。
///
/// client ABI v5 起按 material 分流:`quads` 是不透明与 cutout 面,`water_quads`
/// 是水面。两条流的元素格式完全相同(8 字节 packed quad),分流只决定它们进
/// 哪条绘制路径——前者接 GPU culling 的单次 indirect draw,后者接半透明
/// water pass。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_upload_section(
    abi_version: u32,
    handle: u64,
    section_x: i32,
    section_y: i32,
    section_z: i32,
    quads: *const u8,
    quads_len: usize,
    water_quads: *const u8,
    water_quads_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if !quads_len.is_multiple_of(8)
        || !water_quads_len.is_multiple_of(8)
        || (quads.is_null() && quads_len != 0)
        || (water_quads.is_null() && water_quads_len != 0)
    {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            if renderer.has_prepared_benchmark_batch() {
                return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
            }
            let data = if quads_len == 0 {
                &[][..]
            } else {
                // SAFETY: quads 非空,调用方保证 quads_len 字节可读。
                unsafe { std::slice::from_raw_parts(quads, quads_len) }
            };
            let water = if water_quads_len == 0 {
                &[][..]
            } else {
                // SAFETY: water_quads 非空,调用方保证 water_quads_len 字节可读。
                unsafe { std::slice::from_raw_parts(water_quads, water_quads_len) }
            };
            if renderer.upload_section((section_x, section_y, section_z), data, water) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_CAPACITY
            }
        })
    })
}

/// 丢弃一个 section(幂等)。
#[unsafe(no_mangle)]
pub(in crate::ffi) extern "C" fn mornlea_client_render_drop_section(
    abi_version: u32,
    handle: u64,
    section_x: i32,
    section_y: i32,
    section_z: i32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            if renderer.drop_section((section_x, section_y, section_z)) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}

/// 更新尚未接管绘制的 MRW1 派生缓存。
///
/// 校验顺序固定为 ABI、非零且不超过 4 MiB 的长度、非空 pointer、无溢出
/// 地址范围、已有 renderer handle，最后才解析 MRW1。通过表示层检查后，
/// 调用方必须保证 `updates_len` 字节可读；Rust 只在同步调用期间借用该内存，
/// 不保存 pointer。失败不改变缓存，panic 映射为稳定状态码。
#[unsafe(no_mangle)]
pub(in crate::ffi) unsafe extern "C" fn mornlea_client_render_apply_world_updates(
    abi_version: u32,
    handle: u64,
    updates: *const u8,
    updates_len: usize,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if updates_len == 0 || updates_len > RENDER_WORLD_MAX_BATCH_BYTES {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    if updates.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    if updates.addr().checked_add(updates_len).is_none() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        with_renderer(handle, |renderer| {
            // SAFETY:表示层范围已校验，调用方保证这段输入可读；slice 不逸出闭包。
            let bytes = unsafe { std::slice::from_raw_parts(updates, updates_len) };
            if renderer.apply_render_world_updates(bytes) {
                MORNLEA_CLIENT_STATUS_OK
            } else {
                MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
            }
        })
    })
}
