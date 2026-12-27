use super::*;

/// Production FFI entry point for full-chunk worldgen.
///
/// Input is an `MGW1` header plus chunk coordinates (574 bytes). Output is
/// 98304 little-endian `u16` block IDs (196608 bytes) in dense
/// `[y - min_y][lz][lx]` layout. Invalid inputs return an error without
/// modifying `output`; results publish once after full success.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_worldgen_chunk(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: the C caller supplies raw pointers; `worldgen_chunk_with`
    // validates pointers, ranges, lengths, and non-overlap before dereferencing.
    unsafe { worldgen_chunk_with(input, input_len, output, output_len) }
}

/// Production FFI entry point for batched point worldgen probes (up to 64 records).
///
/// Input is an `MGW1` header, record count, and 16-byte query records. Output
/// holds 8 bytes per record (`height`, `block`, reserved) and `output_len` must
/// match the exact record byte count; errors leave `output` untouched.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_worldgen_probe(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: the C caller supplies raw pointers; `worldgen_probe_with`
    // validates pointers, ranges, lengths, and non-overlap before dereferencing.
    unsafe { worldgen_probe_with(input, input_len, output, output_len) }
}

/// Production FFI entry point for stateless runtime tree geometry.
///
/// Input (28 bytes): `MTB1` magic (4), `layout: u32` LE (4, must be 1),
/// world seed `i64` LE (8), and root `x/y/z: i32` LE (12). Output is
/// `count: u32` LE followed by 8-byte records (`dx: i8`, `dy: i8`, `dz: i8`,
/// reserved `u8 = 0`, `block: u16` LE, reserved `u16 = 0`) relative to the
/// root cell (the zero-offset trunk base), capped at 128 records. Geometry is
/// derived deterministically from `(world_seed, root)` with a frozen salt for
/// normal oak variants only, independent of worldgen candidate grids.
///
/// `output_len` must be at least `4 + count * 8` (callers pre-allocate
/// `worldgen::TREE_BLOCKS_MAX_OUTPUT_BYTES`); insufficient capacity returns
/// `MORNLEA_STATUS_OUTPUT_OVERFLOW` without writing any bytes. All errors leave
/// `output` untouched and success publishes in one copy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_tree_blocks(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: the C caller supplies raw pointers; `tree_blocks_with` validates
    // pointers, ranges, lengths, and non-overlap before dereferencing.
    unsafe { tree_blocks_with(input, input_len, output, output_len) }
}

pub(super) unsafe fn worldgen_chunk_with(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < WORLDGEN_CHUNK_OUTPUT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if output_len != WORLDGEN_CHUNK_OUTPUT_BYTES
        || !byte_range_is_valid(input, input_len)
        || !byte_range_is_valid(output, output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `input` is non-null, within `isize::MAX`, does not wrap, and
        // is disjoint from `output`.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let (params, chunk_x, chunk_z) = parse_chunk_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the validated input through the shared sampler: `generate_chunk`
        // fills the native `stage` scratch and the adapter encodes from it, so
        // the ABI publishes the reviewed core's bytes with one copy on success.
        let mut stage = Box::new([0u16; CHUNK_VOLUME]);
        params.generate_chunk(chunk_x, chunk_z, &mut stage[..]);
        let mut encoded = vec![0u8; WORLDGEN_CHUNK_OUTPUT_BYTES];
        for (chunk, value) in encoded.chunks_exact_mut(2).zip(stage.iter()) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: `output` is non-null, range-valid, and disjoint from
            // `input`; publish once after full success.
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

pub(super) unsafe fn worldgen_probe_with(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if !byte_range_is_valid(input, input_len) || !byte_range_is_valid(output, output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `input` is non-null, within `isize::MAX`, does not wrap, and
        // is disjoint from `output`.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let (params, records) = parse_probe_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        let needed = records.len() * WORLDGEN_PROBE_OUTPUT_RECORD_BYTES;
        if output_len < needed {
            return Err(MORNLEA_STATUS_OUTPUT_OVERFLOW);
        }
        if output_len != needed {
            return Err(MORNLEA_STATUS_INVALID_ARGUMENT);
        }
        let mut encoded = vec![0u8; needed];
        // Route the parsed records through the shared native sampler: `run_probe`
        // stages the same per-mode heights/blocks the reviewed `NativeWorldProbe`
        // publishes via `as_legacy`, and the ABI encodes from the local staging.
        run_probe(&params, &records, &mut encoded);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: `output` is non-null, range-valid, and disjoint from
            // `input`; publish once after full success.
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

/// Validation and publish core for `mornlea_tree_blocks`, mirroring
/// `mornlea_worldgen_chunk` (null pointers -> minimum output size -> pointer
/// ranges -> pairwise overlap). Generation and encoding finish in a local
/// buffer before a single publish copy so failures leave `output` untouched.
pub(super) unsafe fn tree_blocks_with(
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < TREE_BLOCKS_COUNT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if !byte_range_is_valid(input, input_len) || !byte_range_is_valid(output, output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `input` is non-null, within `isize::MAX`, does not wrap, and
        // is disjoint from `output`.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let request = parse_tree_blocks_input(bytes).ok_or(MORNLEA_STATUS_INPUT)?;
        // Route the parsed request through the shared native tree geometry:
        // `tree_blocks` stages the same visitor the reviewed `NativeTree`
        // publishes, and the ABI encodes from the local staging.
        let records = tree_blocks(&request).ok_or(MORNLEA_STATUS_OUTPUT_OVERFLOW)?;
        let needed = TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES;
        // Callers pre-allocate up to the static upper bound; exceeding it or
        // the caller buffer fails via the overflow path without partial writes.
        if needed > TREE_BLOCKS_MAX_OUTPUT_BYTES || output_len < needed {
            return Err(MORNLEA_STATUS_OUTPUT_OVERFLOW);
        }
        // Encode into a local buffer first so failures never touch caller output.
        let mut encoded = vec![0u8; needed];
        encode_tree_blocks(&records, &mut encoded);
        Ok::<Vec<u8>, u32>(encoded)
    }));
    match result {
        Ok(Ok(encoded)) => {
            // SAFETY: `output` is non-null, range-valid, and disjoint from
            // `input`; publish once after full success.
            unsafe { std::ptr::copy_nonoverlapping(encoded.as_ptr(), output, encoded.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}
