use super::*;

// 菜单桥出口(v12 引入、v14 保留)的无头校验:错误 ABI、非法参数先于句柄查找。

#[test]
fn ui_push_state_rejects_bad_arguments_before_handle_lookup() {
    let state = br#"{"phase":"game"}"#;
    // 错误 ABI 优先。
    assert_eq!(
        unsafe {
            mornlea_client_ui_push_state(
                CLIENT_ABI_VERSION + 1,
                0xF00D,
                state.as_ptr(),
                state.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_ABI_VERSION
    );
    // 空指针 -> INVALID_ARGUMENT(先于句柄查找)。
    assert_eq!(
        unsafe { mornlea_client_ui_push_state(CLIENT_ABI_VERSION, 0xF00D, std::ptr::null(), 4) },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 零长度 -> INVALID_ARGUMENT。
    assert_eq!(
        unsafe { mornlea_client_ui_push_state(CLIENT_ABI_VERSION, 0xF00D, state.as_ptr(), 0) },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 参数合法但句柄未知 -> WINDOW(不创建任何 WebView)。
    assert_eq!(
        unsafe {
            mornlea_client_ui_push_state(CLIENT_ABI_VERSION, 0xF00D, state.as_ptr(), state.len())
        },
        MORNLEA_CLIENT_STATUS_WINDOW
    );
}

#[test]
fn drain_ui_events_rejects_bad_arguments_before_handle_lookup() {
    // 错误 ABI 优先。
    assert_eq!(
        unsafe {
            mornlea_client_render_drain_ui_events(
                CLIENT_ABI_VERSION + 1,
                0xF00D,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
            )
        },
        MORNLEA_CLIENT_STATUS_ABI_VERSION
    );
    // out 为 null -> INVALID_ARGUMENT(先于句柄查找),且不触碰 out_written。
    let mut marker = 0xDEADBEEFusize;
    assert_eq!(
        unsafe {
            mornlea_client_render_drain_ui_events(
                CLIENT_ABI_VERSION,
                0xF00D,
                std::ptr::null_mut(),
                8,
                &mut marker,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(marker, 0xDEADBEEF);
    // 任意字节长度都合法；参数合法但句柄未知 -> WINDOW，输出对象不变。
    let mut out = [0u8; 8];
    marker = 0xDEADBEEFusize;
    assert_eq!(
        unsafe {
            mornlea_client_render_drain_ui_events(
                CLIENT_ABI_VERSION,
                0xF00D,
                out.as_mut_ptr(),
                7,
                &mut marker,
            )
        },
        MORNLEA_CLIENT_STATUS_WINDOW
    );
    assert_eq!(marker, 0xDEADBEEF);
    // out_written 为 null -> INVALID_ARGUMENT。
    assert_eq!(
        unsafe {
            mornlea_client_render_drain_ui_events(
                CLIENT_ABI_VERSION,
                0xF00D,
                out.as_mut_ptr(),
                8,
                std::ptr::null_mut(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // 参数全部合法但句柄未知 -> WINDOW,不触碰 out 与 out_written。
    let mut out = [0xAAu8; 8];
    let mut written = 0xBBBBBBBBusize;
    assert_eq!(
        unsafe {
            mornlea_client_render_drain_ui_events(
                CLIENT_ABI_VERSION,
                0xF00D,
                out.as_mut_ptr(),
                8,
                &mut written,
            )
        },
        MORNLEA_CLIENT_STATUS_WINDOW
    );
    assert!(out.iter().all(|&b| b == 0xAA));
    assert_eq!(written, 0xBBBBBBBB);
}

#[test]
fn drain_capacity_does_not_write_out_written() {
    let mut marker = 0xA5A5A5A5usize;
    assert_eq!(
        finish_ui_event_drain(Err(crate::bridge::DrainError::Capacity), &mut marker),
        MORNLEA_CLIENT_STATUS_CAPACITY
    );
    assert_eq!(marker, 0xA5A5A5A5);
    assert_eq!(
        finish_ui_event_drain(Ok(37), &mut marker),
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(marker, 37);
}
