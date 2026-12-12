use super::*;

// 真实窗口捕获无法在无窗环境执行(仓库纪律);这里只覆盖不依赖窗口
// 系统的校验拒绝路径,以及「校验失败不触碰调用方对象」的契约。
// 溢出回填与不可用状态依赖真实合成图,由 Go 侧集成与人工验收覆盖。

#[test]
fn window_capture_rejects_bad_abi_and_arguments_without_writes() {
    let mut required = 0xA5A5A5A5u64;
    let mut width = 7u32;
    let mut height = 9u32;
    // 错误 ABI 优先于一切校验。
    // SAFETY: 指针来自有效局部变量。
    let wrong_abi = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION + 1,
            0xF00D,
            std::ptr::null_mut(),
            0,
            &mut required,
            &mut width,
            &mut height,
        )
    };
    assert_eq!(wrong_abi, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    assert_eq!(required, 0xA5A5A5A5, "失败调用不得写 out_required");

    // 三个出参缺一不可,缺任一个都在写回前拒绝。
    // SAFETY: 刻意的空出参指针。
    let null_required = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION,
            0xF00D,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut width,
            &mut height,
        )
    };
    assert_eq!(null_required, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    // SAFETY: 同上。
    let null_width = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION,
            0xF00D,
            std::ptr::null_mut(),
            0,
            &mut required,
            std::ptr::null_mut(),
            &mut height,
        )
    };
    assert_eq!(null_width, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    // SAFETY: 同上。
    let null_height = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION,
            0xF00D,
            std::ptr::null_mut(),
            0,
            &mut required,
            &mut width,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(null_height, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);

    // 两段式查询形态只允许「NULL 像素指针 + 零容量」组合。
    // SAFETY: 刻意的空像素指针配非零容量。
    let null_pixels_with_capacity = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION,
            0xF00D,
            std::ptr::null_mut(),
            16,
            &mut required,
            &mut width,
            &mut height,
        )
    };
    assert_eq!(
        null_pixels_with_capacity,
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(required, 0xA5A5A5A5);
    assert_eq!(width, 7);
    assert_eq!(height, 9, "参数违约路径不得写出参");
}

#[test]
fn window_capture_unknown_handle_preserves_out_params() {
    let mut required = 0xA5A5A5A5u64;
    let mut width = 7u32;
    let mut height = 9u32;
    // 参数全部合法(零容量查询形态),仅句柄未知:停在 WINDOW,不执行
    // 任何捕获,出参保持调用前内容。
    // SAFETY: 指针来自有效局部变量,句柄在本线程表中不存在。
    let status = unsafe {
        mornlea_client_window_capture(
            CLIENT_ABI_VERSION,
            0xDEAD,
            std::ptr::null_mut(),
            0,
            &mut required,
            &mut width,
            &mut height,
        )
    };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_WINDOW);
    assert_eq!(required, 0xA5A5A5A5);
    assert_eq!(width, 7);
    assert_eq!(height, 9, "句柄未知不得写任何出参");
}
