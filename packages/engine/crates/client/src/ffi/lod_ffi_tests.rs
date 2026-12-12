use super::*;

// 远环入口的无头校验:错误 ABI、非法 quad 流长度、空指针与未知句柄。
// tile 替换语义与图像路径在 render 模块的 GPU-or-skip 测试中覆盖。

#[test]
fn lod_entries_reject_bad_abi_and_arguments() {
    let quads = [0u8; 20];
    // SAFETY: 指针来自有效局部变量。
    let wrong_abi = unsafe {
        mornlea_client_render_upload_lod_tile(
            CLIENT_ABI_VERSION + 1,
            0xBEEF,
            0,
            0,
            quads.as_ptr(),
            quads.len(),
        )
    };
    assert_eq!(wrong_abi, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    assert_eq!(
        mornlea_client_render_drop_lod_tile(CLIENT_ABI_VERSION + 1, 0xBEEF, 0, 0),
        MORNLEA_CLIENT_STATUS_ABI_VERSION
    );

    // 长度非 20 的倍数必须在校验层拒绝。
    let odd = [0u8; 21];
    // SAFETY: 同上。
    let misaligned = unsafe {
        mornlea_client_render_upload_lod_tile(
            CLIENT_ABI_VERSION,
            0xBEEF,
            0,
            0,
            odd.as_ptr(),
            odd.len(),
        )
    };
    assert_eq!(misaligned, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);

    // 空指针 + 非零长度拒绝;空指针 + 零长度是合法的 drop 语义,
    // 只会因句柄未知停在 WINDOW。
    // SAFETY: 刻意的空指针,长度非零必须先于解引用被拒绝。
    let null = unsafe {
        mornlea_client_render_upload_lod_tile(CLIENT_ABI_VERSION, 0xBEEF, 0, 0, std::ptr::null(), 4)
    };
    assert_eq!(null, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);

    // 参数本身合法时,未知句柄一律 WINDOW。
    // SAFETY: 同上。
    let unknown = unsafe {
        mornlea_client_render_upload_lod_tile(
            CLIENT_ABI_VERSION,
            0xF00D,
            0,
            0,
            quads.as_ptr(),
            quads.len(),
        )
    };
    assert_eq!(unknown, MORNLEA_CLIENT_STATUS_WINDOW);
    assert_eq!(
        mornlea_client_render_drop_lod_tile(CLIENT_ABI_VERSION, 0xF00D, 0, 0),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
}

/// 雾参数化 setter(Ruling 14)的无头校验矩阵:入口校验(start > 0、
/// full > start,NaN 与任一违约都拒绝)必须先于句柄查找——非法参数
/// 配未知句柄仍报 INVALID_ARGUMENT;参数合法才因句柄未知停在 WINDOW。
#[test]
fn set_lod_fog_validates_arguments_before_handle_lookup() {
    // 错误 ABI 优先于一切参数校验。
    assert_eq!(
        mornlea_client_render_set_lod_fog(CLIENT_ABI_VERSION + 1, 0xF00D, 768.0, 1152.0),
        MORNLEA_CLIENT_STATUS_ABI_VERSION
    );
    for (name, start, full) in [
        ("start 为零", 0.0, 100.0),
        ("start 为负", -1.0, 100.0),
        ("start 为 NaN", f32::NAN, 100.0),
        ("full 等于 start", 100.0, 100.0),
        ("full 小于 start", 200.0, 100.0),
        ("full 为 NaN", 100.0, f32::NAN),
    ] {
        assert_eq!(
            mornlea_client_render_set_lod_fog(CLIENT_ABI_VERSION, 0xF00D, start, full),
            MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
            "{name}"
        );
    }
    // 参数合法 + 未知句柄 → WINDOW,证明校验通过后到达句柄查找。
    assert_eq!(
        mornlea_client_render_set_lod_fog(CLIENT_ABI_VERSION, 0xF00D, 768.0, 1152.0),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
}
