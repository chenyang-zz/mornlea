use super::*;

/// 远环 LOD 壳生成生产入口(两段式容量探测)。
///
/// 输入为与 `mornlea_worldgen_chunk` 完全一致的 `MGW1` header(566 字节),
/// 追加 tile_x i32、tile_z i32、columns u32(必须等于 64)与 lod_step u32
/// (合法值 2/4/8),共 582 字节;输出为壳 quad 字节流(单 quad 20 字节
/// LE,位布局见 `lod::encode_shell` 与 `packages/engine/include/mornlea_engine.h`
/// 的同步注释)。
///
/// 容量语义(两段式探测):生成先在本地缓冲完成,`output_capacity` 不足
/// 时返回 `MORNLEA_STATUS_OUTPUT_OVERFLOW` 并把所需字节数写入
/// `*output_len`(不触碰输出缓冲),调用方扩容后重试即成功;成功时
/// `*output_len` 为实际写入字节数。其余任何失败路径 `*output_len` 恒为
/// 0 且输出缓冲原样;Rust panic 一律收敛为 status 9。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_lod_shell(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe {
        lod_shell_with(
            abi_version,
            input,
            input_len,
            output,
            output_capacity,
            output_len,
        )
    }
}

/// Converts the validated shell request into the typed native request: the
/// legacy worldgen parameters rebuild contract materials verbatim and the
/// step maps 2/4/8 onto the contract step (already admitted by the parser).
pub(super) fn native_lod_request(
    params: &crate::worldgen::WorldgenParams,
    step: u32,
) -> Option<(NativeParams, LodStep)> {
    let legacy = &params.materials;
    let materials = NativeMaterials {
        air: legacy.air,
        stone: legacy.stone,
        dirt: legacy.dirt,
        grass: legacy.grass,
        bedrock: legacy.bedrock,
        snow: legacy.snow,
        sand: legacy.sand,
        clay: legacy.clay,
        gravel: legacy.gravel,
        iron_ore: legacy.iron_ore,
        coal_ore: legacy.coal_ore,
        oak_log: legacy.oak_log,
        leaves: legacy.leaves,
        water: legacy.water,
        short_grass: legacy.short_grass,
    };
    let native_params = NativeParams::try_new(params.seed, materials, params.perm).ok()?;
    let native_step = match step {
        2 => LodStep::Two,
        4 => LodStep::Four,
        8 => LodStep::Eight,
        _ => return None,
    };
    Some((native_params, native_step))
}

/// Maps one staged native quad onto the legacy quad record so the adapter
/// encodes through the existing `encode_shell` helper; both face enums
/// share discriminants 0..=4, and the native provider only emits those.
pub(super) fn native_quad_to_legacy(quad: &NativeQuad) -> LodQuad {
    let face = match quad.face() {
        crate::native::contracts::world::LodFace::Top => LodFace::Top,
        crate::native::contracts::world::LodFace::NegX => LodFace::NegX,
        crate::native::contracts::world::LodFace::PosX => LodFace::PosX,
        crate::native::contracts::world::LodFace::NegZ => LodFace::NegZ,
        crate::native::contracts::world::LodFace::PosZ => LodFace::PosZ,
    };
    LodQuad {
        x: quad.x(),
        z: quad.z(),
        y: quad.y(),
        w: quad.w(),
        d: quad.d(),
        face,
        material: quad.material(),
        shade: quad.shade(),
    }
}

/// `mornlea_lod_shell` validation and publish core: parses the request, then generates and encodes through the shared native shell.
///
/// Validation order mirrors `mornlea_mesh_section`: the `output_len` metadata
/// pointer is validated by address only, then null-pointer checks, the ABI
/// version handshake, and every range/overlap check run before the metadata
/// word is cleared; generation and encoding complete in a local buffer and
/// publish in one copy, so failure paths never touch caller output.
pub(super) unsafe fn lod_shell_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    if output_len.is_null()
        || !(output_len as usize).is_multiple_of(align_of::<usize>())
        || output_len.addr().checked_add(size_of::<usize>()).is_none()
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    // The `output_len` pointer itself is validated above by address only; the
    // metadata word stays untouched through every check below, and the clear
    // runs only after the complete range and overlap preflight, so an aliased
    // `output_len` is never stored through.
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if !input_range_is_valid(input, input_len) {
        return MORNLEA_STATUS_INPUT;
    }
    if !byte_range_is_valid(output, output_capacity) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_capacity)
        || ranges_overlap(
            input.addr(),
            input_len,
            output_len.addr(),
            size_of::<usize>(),
        )
        || ranges_overlap(
            output.addr(),
            output_capacity,
            output_len.addr(),
            size_of::<usize>(),
        )
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    // The metadata word is cleared here: every range and overlap check above
    // passed, so `output_len` is exclusive for this call, and a valid
    // non-aliased pointer reads zero on every later error path.
    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX 且地址加法不回绕；已验证与 output/output_len 不重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let request = parse_lod_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the validated request through the shared native shell:
        // `NativeLod::build` stages the reviewed aggregation/merge/skirt
        // order into the caller-owned scratch and the adapter encodes the
        // staged quads through the existing `encode_shell` helper, so the
        // ABI publishes the native core's bytes with one copy on success.
        let (native_params, native_step) =
            native_lod_request(&request.params, request.step).ok_or(MORNLEA_STATUS_INPUT)?;
        let mut scratch = LodScratch::try_new().map_err(|_| MORNLEA_STATUS_INPUT)?;
        let mut staged = vec![NativeQuad::default(); 3136];
        let count = match NativeLod.build(
            &LodRequest {
                params: &native_params,
                tile: [request.tile_x, request.tile_z],
                step: native_step,
            },
            &mut scratch,
            &mut staged,
        ) {
            Ok(count) => count,
            Err(KernelError::InvalidInput) => return Err(MORNLEA_STATUS_INPUT),
            Err(_) => return Err(MORNLEA_STATUS_INPUT),
        };
        // 先在本地缓冲生成并编码,成功后一次拷贝,保证失败路径不触碰调用方输出。
        let needed = count
            .checked_mul(LOD_SHELL_QUAD_BYTES)
            .ok_or(MORNLEA_STATUS_INPUT)?;
        let mut encoded = Vec::with_capacity(needed);
        let legacy: Vec<LodQuad> = staged[..count].iter().map(native_quad_to_legacy).collect();
        encode_shell(&legacy, &mut encoded);
        debug_assert_eq!(encoded.len(), needed);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            let needed = encoded.len();
            if output_capacity < needed {
                // 两段式探测第一段:所需容量只有生成完成后才可知,这里向调用方
                // 报告精确字节数(输出缓冲保持原样);扩容重试即进入第二段。
                // SAFETY: output_len 已验证非空、对齐且地址不回绕。
                unsafe { output_len.write(needed) };
                return MORNLEA_STATUS_OUTPUT_OVERFLOW;
            }
            // SAFETY: output 非空、范围有效且与 input/output_len 不重叠；只在完整成功后一次发布。
            unsafe {
                std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, needed);
                output_len.write(needed);
            }
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}
