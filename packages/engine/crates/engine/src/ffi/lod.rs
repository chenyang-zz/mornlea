use super::*;

/// Production FFI entry point for distant-ring LOD shell generation (two-phase
/// capacity probe).
///
/// Input (582 bytes): an `MGW1` header identical to `mornlea_worldgen_chunk`
/// (566 bytes) followed by `tile_x: i32`, `tile_z: i32`, `columns: u32` (must
/// be 64), and `lod_step: u32` (2, 4, or 8). Output is a stream of 20-byte LE
/// shell quads (layout defined by `lod::encode_shell` and documented in
/// `packages/engine/include/mornlea_engine.h`).
///
/// Generation completes in a local buffer before publishing. If
/// `output_capacity` is smaller than the encoded stream, returns
/// `MORNLEA_STATUS_OUTPUT_OVERFLOW`, writes the required byte count to
/// `*output_len`, and leaves `output` untouched; retrying with sufficient
/// capacity succeeds and writes the actual byte count to `*output_len`. All
/// other error paths zero `*output_len` without touching `output`; panics
/// converge to status 9.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_lod_shell(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    // SAFETY: the C caller supplies raw pointers; `lod_shell_with` validates
    // non-null, alignment, address bounds, and non-overlap before dereferencing.
    unsafe { lod_shell_with(input, input_len, output, output_capacity, output_len) }
}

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

pub(super) unsafe fn lod_shell_with(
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
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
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

    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `input` is non-null, `input_len <= isize::MAX`, address
        // arithmetic does not wrap, and the range is disjoint from `output` and `output_len`.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let request = parse_lod_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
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
                // SAFETY: `output_len` is non-null, aligned, and address-valid.
                unsafe { output_len.write(needed) };
                return MORNLEA_STATUS_OUTPUT_OVERFLOW;
            }
            // SAFETY: `output` is non-null, range-valid, and disjoint from
            // `input` and `output_len`; publish once after full success.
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
