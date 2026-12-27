use super::*;

pub(super) const SCRATCH_PADDING: usize =
    (align_of::<u32>() - LIGHT_VOLUME % align_of::<u32>()) % align_of::<u32>();

pub(super) const SCRATCH_BYTES: usize = LIGHT_VOLUME + SCRATCH_PADDING + LIGHT_VOLUME * 4;

pub(super) const OUTPUT_CAPACITY: usize = 6 * 4096;

pub(super) fn input_range_is_valid(input: *const u8, input_len: usize) -> bool {
    input_len <= isize::MAX as usize && input.addr().checked_add(input_len).is_some()
}

pub(super) fn scratch_range_is_valid(scratch: *mut u8, scratch_len: usize) -> bool {
    scratch_len >= SCRATCH_BYTES
        && SCRATCH_BYTES <= isize::MAX as usize
        && scratch.addr().checked_add(SCRATCH_BYTES).is_some()
        && (scratch as usize).is_multiple_of(align_of::<u64>())
}

pub(super) fn output_range_is_valid(output: *mut u64, output_capacity: usize) -> bool {
    output_capacity
        .checked_mul(size_of::<u64>())
        .is_some_and(|bytes| {
            bytes <= isize::MAX as usize && output.addr().checked_add(bytes).is_some()
        })
}

pub(super) fn ranges_overlap(left: usize, left_len: usize, right: usize, right_len: usize) -> bool {
    left < right + right_len && right < left + left_len
}

pub(super) fn byte_range_is_valid(pointer: *const u8, length: usize) -> bool {
    length <= isize::MAX as usize && pointer.addr().checked_add(length).is_some()
}

pub(super) fn catch_and_publish(
    output_len: &mut usize,
    operation: impl FnOnce() -> Result<usize, u32>,
) -> u32 {
    *output_len = 0;
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(Ok(count)) => {
            *output_len = count;
            MORNLEA_STATUS_OK
        }
        Ok(Err(status)) => status,
        Err(_) => MORNLEA_STATUS_PANIC,
    }
}

pub(super) unsafe fn light_scratch_from_raw<'a>(scratch: *mut u8) -> LightScratch<'a> {
    // SAFETY: caller validated the start address, exact layout length, and
    // writability; `split_at_mut` guarantees the two slices do not overlap.
    let bytes = unsafe { std::slice::from_raw_parts_mut(scratch, SCRATCH_BYTES) };
    let (levels, rest) = bytes.split_at_mut(LIGHT_VOLUME);
    let (_, queue_bytes) = rest.split_at_mut(SCRATCH_PADDING);
    let queue_ptr = queue_bytes.as_mut_ptr().cast::<u32>();
    debug_assert!((queue_ptr as usize).is_multiple_of(align_of::<u32>()));
    // SAFETY: `queue_ptr` is `u32`-aligned and the remaining tail holds
    // exactly `LIGHT_VOLUME` `u32` elements.
    let queue = unsafe { std::slice::from_raw_parts_mut(queue_ptr, LIGHT_VOLUME) };
    LightScratch::new(levels, queue)
}
