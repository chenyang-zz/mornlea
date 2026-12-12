use super::*;

// 真实窗口不进自动测试(仓库纪律);这里只验证不依赖窗口系统的
// 校验拒绝路径:ABI 版本、参数校验与无效句柄。

#[test]
fn abi_version_is_nineteen() {
    // v15 在 v14 render world update 表面上叠加 avatar 贴图实例布局与
    // 相机可见性两段式出口；v16 与 v15 同表面，仅版本号提升；v17 在 v16
    // 表面上叠加帧 viewmodel TLV 段(tag 11)；v18 在 v17 表面上叠加帧天气
    // 状态段(tag 12)与降水实例段(tag 13)；v19 在 v18 表面上叠加桥下行
    // hud 分节的 armor 子分节(Rust 中继零行为，版本槽位随桥 schema 演进)；
    // identity 必须与完整 31 个 versioned exports 同步切换。
    assert_eq!(mornlea_client_abi_version(), 19);
}

#[test]
fn wrong_abi_version_is_rejected_everywhere() {
    let mut out_handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe {
        mornlea_client_window_create(
            CLIENT_ABI_VERSION + 1,
            100,
            100,
            b"t".as_ptr(),
            1,
            &mut out_handle,
        )
    };
    assert_eq!(create, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    assert_eq!(out_handle, 0);
    assert_eq!(
        mornlea_client_window_destroy(CLIENT_ABI_VERSION + 1, 1),
        MORNLEA_CLIENT_STATUS_ABI_VERSION
    );
    let mut snapshot = [0u8; SNAPSHOT_BYTES];
    // SAFETY: 同上。
    let poll = unsafe {
        mornlea_client_window_poll(
            CLIENT_ABI_VERSION + 1,
            1,
            snapshot.as_mut_ptr(),
            snapshot.len(),
        )
    };
    assert_eq!(poll, MORNLEA_CLIENT_STATUS_ABI_VERSION);
}

#[test]
fn invalid_arguments_are_rejected_without_writes() {
    let mut out_handle = 42u64;
    // SAFETY: 除被测的空 title 外其余指针有效。
    let create = unsafe {
        mornlea_client_window_create(
            CLIENT_ABI_VERSION,
            100,
            100,
            std::ptr::null(),
            0,
            &mut out_handle,
        )
    };
    assert_eq!(create, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    assert_eq!(out_handle, 42, "失败调用不得写 out_handle");

    let mut snapshot = [0xAAu8; SNAPSHOT_BYTES];
    // SAFETY: 长度刻意错一字节,入口必须在写入前拒绝。
    let poll = unsafe {
        mornlea_client_window_poll(
            CLIENT_ABI_VERSION,
            1,
            snapshot.as_mut_ptr(),
            snapshot.len() - 1,
        )
    };
    assert_eq!(poll, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    assert!(
        snapshot.iter().all(|&b| b == 0xAA),
        "失败调用不得写快照缓冲"
    );

    assert_eq!(
        mornlea_client_window_set_cursor_captured(CLIENT_ABI_VERSION, 1, 2),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_window_set_content_size(CLIENT_ABI_VERSION, 1, 0, 100),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
}

#[test]
fn unknown_handle_is_rejected_as_window_error() {
    let mut snapshot = [0u8; SNAPSHOT_BYTES];
    // SAFETY: 指针有效,句柄在本线程表中不存在。
    let poll = unsafe {
        mornlea_client_window_poll(
            CLIENT_ABI_VERSION,
            0xDEAD,
            snapshot.as_mut_ptr(),
            snapshot.len(),
        )
    };
    assert_eq!(poll, MORNLEA_CLIENT_STATUS_WINDOW);
    assert_eq!(
        mornlea_client_window_destroy(CLIENT_ABI_VERSION, 0xDEAD),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
    assert_eq!(
        mornlea_client_window_focus(CLIENT_ABI_VERSION, 0xDEAD),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
    let mut ns_window = 7usize;
    // SAFETY: 同上。
    let status =
        unsafe { mornlea_client_window_ns_window(CLIENT_ABI_VERSION, 0xDEAD, &mut ns_window) };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_WINDOW);
    assert_eq!(ns_window, 7, "失败调用不得写 ns_window 输出");
}
