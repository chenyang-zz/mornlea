use super::*;

#[test]
fn all_versioned_exports_reject_v13_before_other_validation() {
    let mut checked = 0;
    macro_rules! assert_bad_abi {
        ($call:expr) => {{
            checked += 1;
            assert_eq!($call, MORNLEA_CLIENT_STATUS_ABI_VERSION)
        }};
    }
    let bad = 18;
    assert_eq!(CLIENT_ABI_VERSION, bad + 1, "被测版本必须是 v19 的直接前代");

    assert_bad_abi!(unsafe {
        mornlea_client_window_create(bad, 0, 0, std::ptr::null(), 0, std::ptr::null_mut())
    });
    assert_bad_abi!(mornlea_client_window_destroy(bad, 0));
    assert_bad_abi!(unsafe { mornlea_client_window_poll(bad, 0, std::ptr::null_mut(), 0) });
    assert_bad_abi!(mornlea_client_window_set_cursor_captured(bad, 0, 2));
    assert_bad_abi!(mornlea_client_window_set_content_size(bad, 0, 0, 0));
    assert_bad_abi!(mornlea_client_window_set_floating(bad, 0, 2));
    assert_bad_abi!(mornlea_client_window_focus(bad, 0));
    assert_bad_abi!(mornlea_client_window_cancel_close(bad, 0));
    assert_bad_abi!(unsafe { mornlea_client_window_ns_window(bad, 0, std::ptr::null_mut()) });
    assert_bad_abi!(unsafe {
        mornlea_client_window_capture(
            bad,
            0,
            std::ptr::null_mut(),
            u64::MAX,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    });

    assert_bad_abi!(unsafe { mornlea_client_render_create(bad, 0, 0, std::ptr::null_mut()) });
    assert_bad_abi!(mornlea_client_render_destroy(bad, 0));
    assert_bad_abi!(unsafe { mornlea_client_render_upload_atlas(bad, 0, 0, std::ptr::null(), 0) });
    assert_bad_abi!(unsafe {
        mornlea_client_render_upload_section(
            bad,
            0,
            0,
            0,
            0,
            std::ptr::null(),
            1,
            std::ptr::null(),
            1,
        )
    });
    assert_bad_abi!(mornlea_client_render_drop_section(bad, 0, 0, 0, 0));
    assert_bad_abi!(unsafe {
        mornlea_client_render_apply_world_updates(bad, 0, std::ptr::null(), 0)
    });
    assert_bad_abi!(unsafe {
        mornlea_client_render_upload_lod_tile(bad, 0, 0, 0, std::ptr::null(), 1)
    });
    assert_bad_abi!(mornlea_client_render_drop_lod_tile(bad, 0, 0, 0));
    assert_bad_abi!(mornlea_client_render_set_lod_fog(
        bad,
        0,
        f32::NAN,
        f32::NAN
    ));
    assert_bad_abi!(unsafe { mornlea_client_ui_push_state(bad, 0, std::ptr::null(), 0) });
    assert_bad_abi!(unsafe {
        mornlea_client_render_drain_ui_events(bad, 0, std::ptr::null_mut(), 0, std::ptr::null_mut())
    });
    assert_bad_abi!(unsafe { mornlea_client_render_frame(bad, 0, std::ptr::null(), 0) });
    assert_bad_abi!(unsafe {
        mornlea_client_render_prepare_benchmark_batch(bad, 0, std::ptr::null(), 0, 0)
    });
    assert_bad_abi!(mornlea_client_render_submit_benchmark_batch(bad, 0));
    assert_bad_abi!(unsafe {
        mornlea_client_render_upload_glyph_rect(bad, 0, 0, 0, 0, 0, std::ptr::null(), 0)
    });
    assert_bad_abi!(unsafe {
        mornlea_client_render_upload_hud_atlas(bad, 0, 0, 0, std::ptr::null(), 0)
    });
    assert_bad_abi!(unsafe { mornlea_client_render_create_windowed(bad, 0, std::ptr::null_mut()) });
    assert_bad_abi!(mornlea_client_render_resize(bad, 0, 0, 0));
    assert_bad_abi!(unsafe { mornlea_client_render_readback(bad, 0, std::ptr::null_mut(), 0) });
    assert_bad_abi!(unsafe {
        mornlea_client_camera_viewproj(
            bad,
            std::ptr::null(),
            0.0,
            0.0,
            1.0,
            1.0,
            0.1,
            100.0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    });
    assert_eq!(checked, 30, "必须逐一覆盖全部 versioned exports");
}

fn reset_and_single_section_batch() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(96);
    bytes.extend_from_slice(b"MRW1");
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());

    bytes.push(5);
    bytes.extend_from_slice(&[0; 3]);
    bytes.extend_from_slice(&[0; 28]);

    bytes.push(1);
    bytes.extend_from_slice(&[0; 3]);
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&8u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

#[test]
fn apply_world_updates_rejects_wrong_abi_and_invalid_bytes() {
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION + 1,
                1,
                std::ptr::null(),
                0,
            )
        },
        MORNLEA_CLIENT_STATUS_ABI_VERSION,
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(CLIENT_ABI_VERSION, 1, std::ptr::null(), 0)
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION,
                1,
                std::ptr::null(),
                4 * 1024 * 1024 + 1,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(CLIENT_ABI_VERSION, 1, std::ptr::null(), 1)
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION,
                1,
                std::ptr::without_provenance(usize::MAX),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION,
                0xF00D,
                std::ptr::without_provenance(1),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_WINDOW,
        "未知句柄路径不得解引用 input",
    );

    let mut handle = 0u64;
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 16, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return;
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);

    let invalid = b"not-mrw1";
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION,
                handle,
                invalid.as_ptr(),
                invalid.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT,
    );
    let valid = reset_and_single_section_batch();
    assert_eq!(
        unsafe {
            mornlea_client_render_apply_world_updates(
                CLIENT_ABI_VERSION,
                handle,
                valid.as_ptr(),
                valid.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_OK,
    );
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK,
    );
}

#[test]
fn catch_maps_panic_to_status() {
    assert_eq!(
        catch(|| panic!("验证 client FFI panic catcher")),
        MORNLEA_CLIENT_STATUS_PANIC,
    );
}

#[test]
fn render_entries_reject_bad_abi_and_arguments() {
    let mut handle = 7u64;
    // SAFETY: 指针来自有效局部变量。
    let create =
        unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION + 1, 64, 64, &mut handle) };
    assert_eq!(create, MORNLEA_CLIENT_STATUS_ABI_VERSION);
    assert_eq!(handle, 7, "失败调用不得写句柄");
    // SAFETY: 同上;宽为零必须拒绝。
    let zero = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 0, 64, &mut handle) };
    assert_eq!(zero, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);

    // 任一条流的长度非 8 的倍数都必须拒绝(两条流各校验一次:
    // 只校验其中一条的实现会让另一条静默错位)。
    let quads = [0u8; 9];
    let aligned = [0u8; 8];
    // SAFETY: 同上。
    let misaligned = unsafe {
        mornlea_client_render_upload_section(
            CLIENT_ABI_VERSION,
            0xBEEF,
            0,
            0,
            0,
            quads.as_ptr(),
            quads.len(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(misaligned, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    // SAFETY: 同上。
    let misaligned_water = unsafe {
        mornlea_client_render_upload_section(
            CLIENT_ABI_VERSION,
            0xBEEF,
            0,
            0,
            0,
            aligned.as_ptr(),
            aligned.len(),
            quads.as_ptr(),
            quads.len(),
        )
    };
    assert_eq!(misaligned_water, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);

    // 未知句柄一律 WINDOW。
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, 0xBEEF),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
    let frame = [0u8; FRAME_HEADER_BYTES];
    // SAFETY: 同上。
    let status = unsafe {
        mornlea_client_render_frame(CLIENT_ABI_VERSION, 0xBEEF, frame.as_ptr(), frame.len())
    };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_WINDOW);
}

#[test]
fn prepare_benchmark_batch_validates_input_and_count_range() {
    let frame = [0u8; FRAME_HEADER_BYTES];
    let mut malformed = frame;
    malformed[188..192].copy_from_slice(&1u32.to_le_bytes());
    // SAFETY: 空指针、畸形帧和范围外次数均为入口必须在句柄查找前拒绝的非法输入。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                0xF00D,
                std::ptr::null(),
                0,
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // SAFETY: 指针来自有效局部数组；layout 1 不是合法帧布局。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                0xF00D,
                malformed.as_ptr(),
                malformed.len(),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // SAFETY: 指针来自有效局部数组；`0` 与 `257` 均在 ABI `1..=256` 范围外。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                0xF00D,
                frame.as_ptr(),
                frame.len(),
                0,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                0xF00D,
                frame.as_ptr(),
                frame.len(),
                257,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // SAFETY: 最大合法次数通过参数校验后才因未知句柄被拒绝。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                0xF00D,
                frame.as_ptr(),
                frame.len(),
                256,
            )
        },
        MORNLEA_CLIENT_STATUS_WINDOW
    );
}

#[test]
fn submit_benchmark_batch_rejects_unprepared_renderer() {
    let mut handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 16, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return;
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);

    assert_eq!(
        mornlea_client_render_submit_benchmark_batch(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
}

#[test]
fn prepared_benchmark_batch_rejects_mutations_and_preserves_first_frame() {
    let mut handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 32, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return;
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);

    let mut first = [0u8; FRAME_HEADER_BYTES];
    let mut second = [0u8; FRAME_HEADER_BYTES];
    for i in 0..4 {
        let one = 1.0f32.to_le_bytes();
        first[i * 16 + i * 4..i * 16 + i * 4 + 4].copy_from_slice(&one);
        first[64 + i * 16 + i * 4..64 + i * 16 + i * 4 + 4].copy_from_slice(&one);
        second[i * 16 + i * 4..i * 16 + i * 4 + 4].copy_from_slice(&one);
        second[64 + i * 16 + i * 4..64 + i * 16 + i * 4 + 4].copy_from_slice(&one);
    }
    first[132..136].copy_from_slice(&192.0f32.to_le_bytes());
    first[140..144].copy_from_slice(&1.0f32.to_le_bytes());
    first[148..152].copy_from_slice(&1.0f32.to_le_bytes());
    first[160..176].copy_from_slice(&[1.0f32, 0.0, 0.0, 1.0].map(f32::to_le_bytes).concat());
    second.copy_from_slice(&first);
    second[140..144].copy_from_slice(&0.0f32.to_le_bytes());
    second[160..176].copy_from_slice(&[0.0f32, 0.0, 1.0, 1.0].map(f32::to_le_bytes).concat());

    let mut first_output = vec![0u8; 32 * 16 * 4];
    let mut second_output = vec![0u8; 32 * 16 * 4];
    // 两帧天空色不同；daylight 同时变化以确保全屏天空 pass 的回读可区分。
    // SAFETY: 帧和回读指针均来自有效局部数组。
    assert_eq!(
        unsafe {
            mornlea_client_render_frame(CLIENT_ABI_VERSION, handle, first.as_ptr(), first.len())
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_readback(
                CLIENT_ABI_VERSION,
                handle,
                first_output.as_mut_ptr(),
                first_output.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_frame(CLIENT_ABI_VERSION, handle, second.as_ptr(), second.len())
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_readback(
                CLIENT_ABI_VERSION,
                handle,
                second_output.as_mut_ptr(),
                second_output.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_ne!(first_output, second_output, "两份合法帧的回读必须可区分");

    // SAFETY: 帧指针来自有效局部数组。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                handle,
                first.as_ptr(),
                first.len(),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    let atlas = vec![
        0u8;
        (0..crate::render::ATLAS_MIPS)
            .map(|mip| {
                let size = (crate::render::ATLAS_TEX_SIZE >> mip).max(1) as usize;
                size * size * 4
            })
            .sum()
    ];
    let section = [0u8; 8];
    let lod_tile = [0u8; crate::render::lod::LOD_QUAD_BYTES];
    let glyph = [0u8; 1];
    let hud = [0u8; 4];
    // prepared batch 持有所有这些 GPU 资源的引用；它提交前每项变更都必须拒绝。
    // SAFETY: 所有指针均来自本测试的有效局部数组或静态字体字节。
    assert_eq!(
        unsafe {
            mornlea_client_render_frame(CLIENT_ABI_VERSION, handle, second.as_ptr(), second.len())
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_resize(CLIENT_ABI_VERSION, handle, 16, 32),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_upload_atlas(
                CLIENT_ABI_VERSION,
                handle,
                1,
                atlas.as_ptr(),
                atlas.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_upload_section(
                CLIENT_ABI_VERSION,
                handle,
                0,
                0,
                0,
                section.as_ptr(),
                section.len(),
                std::ptr::null(),
                0,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_drop_section(CLIENT_ABI_VERSION, handle, 0, 0, 0),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_upload_lod_tile(
                CLIENT_ABI_VERSION,
                handle,
                0,
                0,
                lod_tile.as_ptr(),
                lod_tile.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_drop_lod_tile(CLIENT_ABI_VERSION, handle, 0, 0),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_set_lod_fog(CLIENT_ABI_VERSION, handle, 768.0, 1152.0),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_upload_glyph_rect(
                CLIENT_ABI_VERSION,
                handle,
                0,
                0,
                1,
                1,
                glyph.as_ptr(),
                glyph.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe {
            mornlea_client_render_upload_hud_atlas(
                CLIENT_ABI_VERSION,
                handle,
                1,
                1,
                hud.as_ptr(),
                hud.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    // SAFETY: 同一 prepared batch 未 submit 前不得被第二帧覆盖。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                handle,
                second.as_ptr(),
                second.len(),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_submit_benchmark_batch(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
    let mut submitted = vec![0u8; 32 * 16 * 4];
    // SAFETY: 回读指针来自有效局部数组。
    assert_eq!(
        unsafe {
            mornlea_client_render_readback(
                CLIENT_ABI_VERSION,
                handle,
                submitted.as_mut_ptr(),
                submitted.len(),
            )
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(submitted, first_output, "拒绝重复 prepare 后必须提交首批帧");
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
}

#[test]
fn submit_benchmark_batch_consumes_prepared_batch_once() {
    let mut handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 16, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return;
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);

    let frame = [0u8; FRAME_HEADER_BYTES];
    // SAFETY: 帧指针来自有效局部数组。
    assert_eq!(
        unsafe {
            mornlea_client_render_prepare_benchmark_batch(
                CLIENT_ABI_VERSION,
                handle,
                frame.as_ptr(),
                frame.len(),
                1,
            )
        },
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        mornlea_client_render_submit_benchmark_batch(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        mornlea_client_render_submit_benchmark_batch(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
}

#[test]
fn render_roundtrip_or_skip_without_adapter() {
    let mut handle = 0u64;
    // SAFETY: 指针来自有效局部变量。
    let create = unsafe { mornlea_client_render_create(CLIENT_ABI_VERSION, 32, 16, &mut handle) };
    if create == MORNLEA_CLIENT_STATUS_ADAPTER {
        return; // 无 GPU 环境跳过。
    }
    assert_eq!(create, MORNLEA_CLIENT_STATUS_OK);

    let mut frame = [0u8; FRAME_HEADER_BYTES];
    // 恒等矩阵 + daylight=1。
    for i in 0..4 {
        let one = 1.0f32.to_le_bytes();
        frame[i * 16 + i * 4..i * 16 + i * 4 + 4].copy_from_slice(&one);
        frame[64 + i * 16 + i * 4..64 + i * 16 + i * 4 + 4].copy_from_slice(&one);
    }
    // SAFETY: 同上。
    let status = unsafe {
        mornlea_client_render_frame(CLIENT_ABI_VERSION, handle, frame.as_ptr(), frame.len())
    };
    assert_eq!(status, MORNLEA_CLIENT_STATUS_OK);

    let mut out = vec![0u8; 32 * 16 * 4];
    // SAFETY: 同上。
    let readback = unsafe {
        mornlea_client_render_readback(CLIENT_ABI_VERSION, handle, out.as_mut_ptr(), out.len())
    };
    assert_eq!(readback, MORNLEA_CLIENT_STATUS_OK);
    assert!(out.iter().any(|&b| b != 0));

    // 回读缓冲长度不符必须拒绝且不触碰缓冲。
    let mut short = vec![0xAAu8; 32 * 16 * 4 - 1];
    // SAFETY: 同上。
    let bad = unsafe {
        mornlea_client_render_readback(CLIENT_ABI_VERSION, handle, short.as_mut_ptr(), short.len())
    };
    assert_eq!(bad, MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT);
    assert!(short.iter().all(|&b| b == 0xAA));

    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_OK
    );
    assert_eq!(
        mornlea_client_render_destroy(CLIENT_ABI_VERSION, handle),
        MORNLEA_CLIENT_STATUS_WINDOW
    );
}
