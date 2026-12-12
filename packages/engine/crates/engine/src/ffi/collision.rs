use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_collision_resolve(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe {
        collision_resolve_with(
            abi_version,
            input,
            input_len,
            output,
            output_len,
            resolve_collision,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_physics_step(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    // SAFETY: C 调用方提供原始缓冲区；helper 会在解引用前验证指针、范围、长度与重叠。
    unsafe { physics_step_with(abi_version, input, input_len, output, output_len) }
}

// 输入长度校验委托给 step::step_input_is_valid（内部使用 STEP_HEADER_BYTES），此常量保留供 ABI 文档对齐。
#[allow(dead_code)]
pub(super) const PHYSICS_STEP_HEADER_BYTES: usize = STEP_HEADER_BYTES;

pub(super) const PHYSICS_STEP_OUTPUT_BYTES: usize = STEP_OUTPUT_BYTES;

pub(super) fn physics_step_input_is_valid(bytes: &[u8]) -> bool {
    crate::step::step_input_is_valid(bytes)
}

pub(super) const COLLISION_HEADER_BYTES: usize = 64;

pub(super) const COLLISION_CELL_BYTES: usize = 196;

pub(super) const COLLISION_OUTPUT_BYTES: usize = 16;

pub(super) const COLLISION_MAX_CELLS: usize = 4096;

pub(super) fn collision_input_is_valid(bytes: &[u8]) -> bool {
    if bytes.len() < COLLISION_HEADER_BYTES
        || &bytes[0..4] != b"MGC1"
        || read_u32(bytes, 4) != 1
        || !bytes[33..36].iter().all(|&value| value == 0)
        || bytes[32] > 1
    {
        return false;
    }
    for offset in [8, 12, 16, 20, 24, 28, COLLISION_STEP_HEIGHT_OFFSET] {
        if !read_f32(bytes, offset).is_finite() {
            return false;
        }
    }

    let dimensions = [
        read_u32(bytes, 52),
        read_u32(bytes, 56),
        read_u32(bytes, 60),
    ];
    if dimensions.contains(&0) {
        return false;
    }
    let Some(cell_count) = (dimensions[0] as usize)
        .checked_mul(dimensions[1] as usize)
        .and_then(|value| value.checked_mul(dimensions[2] as usize))
    else {
        return false;
    };
    if cell_count > COLLISION_MAX_CELLS {
        return false;
    }
    let Some(expected_length) = cell_count
        .checked_mul(COLLISION_CELL_BYTES)
        .and_then(|cell_bytes| COLLISION_HEADER_BYTES.checked_add(cell_bytes))
    else {
        return false;
    };
    if expected_length != bytes.len() {
        return false;
    }
    for (axis, dimension) in dimensions.into_iter().enumerate() {
        let origin = read_i32(bytes, 40 + axis * 4);
        if origin.checked_add((dimension - 1) as i32).is_none() {
            return false;
        }
    }
    if !collision_prism_covers_input(bytes, dimensions) {
        return false;
    }
    for cell in bytes[COLLISION_HEADER_BYTES..].chunks_exact(COLLISION_CELL_BYTES) {
        if cell[0] > 1 || cell[1] > 8 || cell[2] != 0 || cell[3] != 0 {
            return false;
        }
        for box_index in 0..cell[1] as usize {
            let box_offset = 4 + box_index * 24;
            for component in 0..6 {
                if !read_f32(cell, box_offset + component * 4).is_finite() {
                    return false;
                }
            }
        }
    }
    true
}

pub(super) fn collision_prism_covers_input(bytes: &[u8], dimensions: [u32; 3]) -> bool {
    const HALF_WIDTH: f32 = 0.3;
    const PLAYER_HEIGHT: f32 = 1.8;
    const EPSILON: f32 = 1e-5;
    const GROUND_PROBE: f32 = 1e-4;
    let position = [read_f32(bytes, 8), read_f32(bytes, 12), read_f32(bytes, 16)];
    let displacement = [
        read_f32(bytes, 20),
        read_f32(bytes, 24),
        read_f32(bytes, 28),
    ];
    let step_height = read_f32(bytes, COLLISION_STEP_HEIGHT_OFFSET);
    let minimum = [
        position[0].min(position[0] + displacement[0]) - HALF_WIDTH - EPSILON,
        position[1] + 0_f32.min(displacement[1]).min(step_height) - GROUND_PROBE - EPSILON,
        position[2].min(position[2] + displacement[2]) - HALF_WIDTH - EPSILON,
    ];
    let maximum = [
        position[0].max(position[0] + displacement[0]) + HALF_WIDTH + EPSILON,
        position[1] + 0_f32.max(displacement[1]).max(step_height) + PLAYER_HEIGHT + EPSILON,
        position[2].max(position[2] + displacement[2]) + HALF_WIDTH + EPSILON,
    ];
    for axis in 0..3 {
        if !minimum[axis].is_finite() || !maximum[axis].is_finite() {
            return false;
        }
        let required_minimum = minimum[axis].floor() as i64;
        let required_maximum = maximum[axis].floor() as i64;
        let prism_minimum = read_i32(bytes, 40 + axis * 4) as i64;
        let prism_maximum = prism_minimum + dimensions[axis] as i64 - 1;
        if required_minimum < i32::MIN as i64
            || required_maximum > i32::MAX as i64
            || prism_minimum > required_minimum
            || prism_maximum < required_maximum
        {
            return false;
        }
    }
    true
}

pub(super) fn catch_collision(
    operation: impl FnOnce() -> Result<[u8; COLLISION_OUTPUT_BYTES], u32>,
) -> Result<[u8; COLLISION_OUTPUT_BYTES], u32> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(result) => result,
        Err(_) => Err(MORNLEA_STATUS_PANIC),
    }
}

pub(super) unsafe fn collision_resolve_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
    resolver: impl FnOnce(&[u8]) -> [u8; COLLISION_OUTPUT_BYTES],
) -> u32 {
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < COLLISION_OUTPUT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if output_len != COLLISION_OUTPUT_BYTES
        || !byte_range_is_valid(input, input_len)
        || !byte_range_is_valid(output, output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = catch_collision(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX，地址加法不回绕且不与 output 重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        if !collision_input_is_valid(bytes) {
            return Err(MORNLEA_STATUS_INPUT);
        }
        // The resolver owns the single shared-core invocation. Publish its
        // complete result only after validation and panic containment.
        Ok(resolver(bytes))
    });
    match result {
        Ok(result) => {
            // SAFETY: output 非空、范围有效且与 input 不重叠；只在完整成功后一次发布。
            unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) };
            MORNLEA_STATUS_OK
        }
        Err(status) => status,
    }
}

pub(super) unsafe fn physics_step_with(
    abi_version: u32,
    input: *const u8,
    input_len: usize,
    output: *mut u8,
    output_len: usize,
) -> u32 {
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
    }
    if input.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if output_len < PHYSICS_STEP_OUTPUT_BYTES {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if output_len != PHYSICS_STEP_OUTPUT_BYTES
        || !byte_range_is_valid(input, input_len)
        || !byte_range_is_valid(output, output_len)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_len) {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: input 非空，范围不超过 isize::MAX，地址加法不回绕且不与 output 重叠。
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        if !physics_step_input_is_valid(bytes) {
            return Err(MORNLEA_STATUS_INPUT);
        }
        // Route the validated bytes through the shared physics/collision
        // core: `physics_step` runs `integrate` plus the collision parts
        // core and packs the local 32-byte result below.
        physics_step(bytes).map_err(|_| MORNLEA_STATUS_INPUT)
    }));
    match result {
        Ok(Ok(result)) => {
            // SAFETY: output 非空、范围有效且与 input 不重叠；只在完整成功后一次发布。
            unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) };
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}
