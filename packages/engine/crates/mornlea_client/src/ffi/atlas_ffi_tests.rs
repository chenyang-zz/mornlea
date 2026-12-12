use super::*;

#[test]
fn atlas_entries_reject_bad_abi_arguments_and_handles() {
    let pixels = [0u8; 16];
    // SAFETY: 指针来自有效局部变量。
    let wrong_abi = unsafe {
        mornlea_client_render_upload_glyph_rect(
            CLIENT_ABI_VERSION + 1,
            1,
            0,
            0,
            4,
            4,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(wrong_abi, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    // SAFETY: 同上;句柄未知(校验先于纹理写入,经 with_renderer)。
    let unknown = unsafe {
        mornlea_client_render_upload_glyph_rect(
            CLIENT_ABI_VERSION,
            0xF00D,
            0,
            0,
            4,
            4,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(unknown, MORNLEA_CLIENT_STATUS_WINDOW);
    // SAFETY: 同上。
    let hud_unknown = unsafe {
        mornlea_client_render_upload_hud_atlas(
            CLIENT_ABI_VERSION,
            0xF00D,
            2,
            2,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(hud_unknown, MORNLEA_CLIENT_STATUS_WINDOW);
}

#[test]
fn atlas_bounds_and_length_are_validated_on_live_renderer() {
    let mut handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 16, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return; // 无 GPU 环境跳过。
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);
    let pixels = [0u8; 16];
    // 越界矩形(x+w 超过 1024)。
    // SAFETY: 同上。
    let oob = unsafe {
        mornlea_client_render_upload_glyph_rect(
            CLIENT_ABI_VERSION,
            handle,
            1022,
            0,
            4,
            4,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(oob, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    // 长度不符。
    // SAFETY: 同上。
    let short = unsafe {
        mornlea_client_render_upload_glyph_rect(
            CLIENT_ABI_VERSION,
            handle,
            0,
            0,
            4,
            4,
            pixels.as_ptr(),
            8,
        )
    };
    assert_eq!(short, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    // 合法矩形与 HUD 图集。
    // SAFETY: 同上。
    let ok = unsafe {
        mornlea_client_render_upload_glyph_rect(
            CLIENT_ABI_VERSION,
            handle,
            0,
            0,
            4,
            4,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(ok, MORNLEA_CLIENT_STATUS_OK);
    // SAFETY: 同上。
    let hud = unsafe {
        mornlea_client_render_upload_hud_atlas(
            CLIENT_ABI_VERSION,
            handle,
            2,
            2,
            pixels.as_ptr(),
            pixels.len(),
        )
    };
    assert_eq!(hud, MORNLEA_CLIENT_STATUS_OK);
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
}
