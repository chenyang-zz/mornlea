use super::*;

// 相机视图投影是纯计算出口（无窗口句柄），校验前段（ABI→指针）不依赖
// 窗口系统；数值与 `crate::camera` 内核直调逐项一致（f32 同语义，位级
// 一致由跨语言 parity 测试覆盖）。

#[test]
fn camera_viewproj_rejects_bad_abi_first() {
    let mut vp = [0xCCu32; 16];
    let mut fr = [0xCCu32; 24];
    let pos = [0.0f32; 3];
    // SAFETY：除被测的错误 ABI 外指针全部有效；ABI 校验优先，不解引用。
    let status = unsafe {
        mornlea_client_camera_viewproj(
            CLIENT_ABI_VERSION + 1,
            pos.as_ptr(),
            0.0,
            0.0,
            1.0,
            1.0,
            0.1,
            100.0,
            vp.as_mut_ptr() as *mut f32,
            fr.as_mut_ptr() as *mut f32,
        )
    };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    assert!(vp.iter().all(|&v| v == 0xCCu32), "失败调用不得写输出");
    assert!(fr.iter().all(|&v| v == 0xCCu32), "失败调用不得写输出");
}

#[test]
fn camera_viewproj_rejects_null_pointers_without_writes() {
    let pos = [1.0f32, 2.0, 3.0];
    let mut vp = [0.0f32; 16];
    let mut fr = [0.0f32; 24];
    // 三个指针每次仅一个违约；失败路径不得写任何输出。
    // SAFETY：每次仅一个条件违约，其余指针有效。
    assert_eq!(
        unsafe {
            mornlea_client_camera_viewproj(
                CLIENT_ABI_VERSION,
                std::ptr::null(),
                0.0,
                0.0,
                1.0,
                1.0,
                0.1,
                100.0,
                vp.as_mut_ptr(),
                fr.as_mut_ptr(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_camera_viewproj(
                CLIENT_ABI_VERSION,
                pos.as_ptr(),
                0.0,
                0.0,
                1.0,
                1.0,
                0.1,
                100.0,
                std::ptr::null_mut(),
                fr.as_mut_ptr(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_camera_viewproj(
                CLIENT_ABI_VERSION,
                pos.as_ptr(),
                0.0,
                0.0,
                1.0,
                1.0,
                0.1,
                100.0,
                vp.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert!(vp.iter().all(|&v| v == 0.0));
    assert!(fr.iter().all(|&v| v == 0.0));
}

#[test]
fn camera_viewproj_roundtrip_matches_kernel() {
    let pos = [1.5f32, 65.25, -3.75];
    let mut vp = [0.0f32; 16];
    let mut fr = [0.0f32; 24];
    // SAFETY：指针来自有效局部变量。
    let status = unsafe {
        mornlea_client_camera_viewproj(
            CLIENT_ABI_VERSION,
            pos.as_ptr(),
            0.7,
            -0.25,
            1.22173,
            16.0 / 9.0,
            0.1,
            1536.0,
            vp.as_mut_ptr(),
            fr.as_mut_ptr(),
        )
    };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_OK);
    let want_vp = crate::camera::view_proj(pos, 0.7, -0.25, 1.22173, 16.0 / 9.0, 0.1, 1536.0);
    assert_eq!(vp, want_vp, "出口矩阵必须与内核直调逐项一致");
    let want_fr = crate::camera::frustum_from(want_vp);
    for (plane, want) in fr.chunks_exact(4).zip(want_fr.iter()) {
        assert_eq!(plane, want, "出口视锥必须与内核直调逐项一致");
    }
}
