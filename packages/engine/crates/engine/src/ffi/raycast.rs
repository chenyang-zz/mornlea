use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_raycast_batch(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    cursor: *mut u8,
    cursor_len: usize,
    output: *mut u8,
    output_len: usize,
    output_count: *mut usize,
    done: *mut u8,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证全部指针、范围、长度与重叠。
    unsafe {
        raycast_batch_with(
            abi_version,
            input,
            input_len,
            cursor,
            cursor_len,
            output,
            output_len,
            output_count,
            done,
        )
    }
}

pub(super) fn raycast_input_is_valid(bytes: &[u8]) -> bool {
    if bytes.len() != RAYCAST_INPUT_BYTES
        || &bytes[0..4] != b"MGR1"
        || read_u32(bytes, 4) != 1
        || !bytes[36..40].iter().all(|&value| value == 0)
    {
        return false;
    }
    let origin_and_direction_are_finite = (8..32)
        .step_by(4)
        .all(|offset| read_f32(bytes, offset).is_finite());
    let direction_is_nonzero = (20..32)
        .step_by(4)
        .any(|offset| read_f32(bytes, offset) != 0.0);
    let maximum = read_f32(bytes, 32);
    origin_and_direction_are_finite && direction_is_nonzero && maximum.is_finite() && maximum > 0.0
}

pub(super) fn raycast_cursor_is_valid(input: &[u8], bytes: &[u8]) -> bool {
    if bytes.len() != RAYCAST_CURSOR_BYTES
        || &bytes[0..4] != b"MRC1"
        || read_u32(bytes, 4) != 1
        || bytes[8] > 2
        || !bytes[9..12].iter().all(|&value| value == 0)
        || !bytes[60..64].iter().all(|&value| value == 0)
    {
        return false;
    }
    if bytes[8] == 0 {
        return bytes[12..].iter().all(|&value| value == 0);
    }
    for axis in 0..3 {
        let component = read_f32(input, 20 + axis * 4);
        let step = read_i32(bytes, 24 + axis * 4);
        let expected_step = if component > 0.0 {
            1
        } else if component < 0.0 {
            -1
        } else {
            0
        };
        let delta = read_f32(bytes, 36 + axis * 4);
        let expected_delta = if component == 0.0 {
            f32::INFINITY
        } else {
            1.0 / component.abs()
        };
        let maximum = read_f32(bytes, 48 + axis * 4);
        if step != expected_step
            || delta.to_bits() != expected_delta.to_bits()
            || (!maximum.is_finite()
                && maximum != f32::INFINITY
                && !raycast_cursor_overflow_is_valid(input, axis, maximum))
            || (component == 0.0 && (delta != f32::INFINITY || maximum != f32::INFINITY))
        {
            return false;
        }
    }
    true
}

pub(super) fn raycast_metadata_is_valid(output_count: *mut usize, done: *mut u8) -> bool {
    !output_count.is_null()
        && (output_count as usize).is_multiple_of(align_of::<usize>())
        && output_count
            .addr()
            .checked_add(size_of::<usize>())
            .is_some()
        && !done.is_null()
        && done.addr().checked_add(size_of::<u8>()).is_some()
        && !ranges_overlap(
            output_count.addr(),
            size_of::<usize>(),
            done.addr(),
            size_of::<u8>(),
        )
}

pub(super) fn raycast_metadata_overlaps_buffer(
    output_count: *mut usize,
    done: *mut u8,
    pointer: *const u8,
    length: usize,
) -> bool {
    !pointer.is_null()
        && byte_range_is_valid(pointer, length)
        && (ranges_overlap(
            output_count.addr(),
            size_of::<usize>(),
            pointer.addr(),
            length,
        ) || ranges_overlap(done.addr(), size_of::<u8>(), pointer.addr(), length))
}

pub(super) fn catch_raycast(
    operation: impl FnOnce() -> Result<RaycastBatch, u32>,
) -> Result<RaycastBatch, u32> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(result) => result,
        Err(_) => Err(MORNLEA_STATUS_PANIC),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn raycast_batch_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    cursor: *mut u8,
    cursor_len: usize,
    output: *mut u8,
    output_len: usize,
    output_count: *mut usize,
    done: *mut u8,
) -> u32 {
    if !raycast_metadata_is_valid(output_count, done) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    let input_fixed_range_is_valid =
        input.is_null() || byte_range_is_valid(input, RAYCAST_INPUT_BYTES);
    let cursor_fixed_range_is_valid =
        cursor.is_null() || byte_range_is_valid(cursor, RAYCAST_CURSOR_BYTES);
    let output_fixed_range_is_valid =
        output.is_null() || byte_range_is_valid(output, RAYCAST_OUTPUT_BYTES);
    if raycast_metadata_overlaps_buffer(output_count, done, input, RAYCAST_INPUT_BYTES)
        || raycast_metadata_overlaps_buffer(output_count, done, cursor, RAYCAST_CURSOR_BYTES)
        || raycast_metadata_overlaps_buffer(output_count, done, output, RAYCAST_OUTPUT_BYTES)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    // SAFETY: 两个 metadata 指针已验证非空、对齐、范围有效且彼此及与 caller buffer 不重叠。
    unsafe {
        output_count.write(0);
        done.write(0);
    }
    if !input_fixed_range_is_valid || !cursor_fixed_range_is_valid || !output_fixed_range_is_valid {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || cursor.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if input_len != RAYCAST_INPUT_BYTES || cursor_len != RAYCAST_CURSOR_BYTES {
        return MORNLEA_STATUS_INPUT;
    }
    if output_len < RAYCAST_OUTPUT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if output_len != RAYCAST_OUTPUT_BYTES
        || !byte_range_is_valid(input, input_len)
        || !byte_range_is_valid(cursor, cursor_len)
        || !byte_range_is_valid(output, output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, cursor.addr(), cursor_len)
        || ranges_overlap(input.addr(), input_len, output.addr(), output_len)
        || ranges_overlap(cursor.addr(), cursor_len, output.addr(), output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = catch_raycast(|| {
        // SAFETY: 三个 buffer 均非空、范围有效且互不重叠；这里只建立调用期借用。
        let input_bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        // SAFETY: cursor is non-null, range-valid, and disjoint from the other buffers; the core only reads the borrowed views.
        let cursor_bytes = unsafe { std::slice::from_raw_parts(cursor, cursor_len) };
        if !raycast_input_is_valid(input_bytes)
            || !raycast_cursor_is_valid(input_bytes, cursor_bytes)
        {
            return Err(MORNLEA_STATUS_INPUT);
        }
        // Route the validated slices through the shared native traversal
        // core: `raycast_batch` stages records plus the next cursor
        // locally, published together below only on success.
        Ok(raycast_batch(input_bytes, cursor_bytes))
    });
    match result {
        Ok(result) => {
            debug_assert!(result.count <= 64);
            // SAFETY: cursor/output 非空、范围有效且互不重叠；结果先完整位于 Rust local storage。
            unsafe {
                std::ptr::copy_nonoverlapping(result.cursor.as_ptr(), cursor, result.cursor.len());
                std::ptr::copy_nonoverlapping(result.output.as_ptr(), output, result.output.len());
                output_count.write(result.count);
                done.write(u8::from(result.done));
            }
            MORNLEA_STATUS_OK
        }
        Err(status) => status,
    }
}
