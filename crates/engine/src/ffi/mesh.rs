use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_mesh_section(
    input: *const u8,
    input_len: usize,
    scratch: *mut u8,
    scratch_len: usize,
    output: *mut u64,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    if output_len.is_null()
        || !(output_len as usize).is_multiple_of(align_of::<usize>())
        || output_len.addr().checked_add(size_of::<usize>()).is_none()
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if input.is_null() || scratch.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if !input_range_is_valid(input, input_len) {
        return MORNLEA_STATUS_INPUT;
    }
    if !scratch_range_is_valid(scratch, scratch_len) {
        return MORNLEA_STATUS_SCRATCH;
    }
    if output_capacity < OUTPUT_CAPACITY {
        return MORNLEA_STATUS_OUTPUT_OVERFLOW;
    }
    if !(output as usize).is_multiple_of(align_of::<u64>())
        || !output_range_is_valid(output, output_capacity)
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    let output_bytes = output_capacity * size_of::<u64>();
    if ranges_overlap(scratch.addr(), SCRATCH_BYTES, input.addr(), input_len)
        || ranges_overlap(scratch.addr(), SCRATCH_BYTES, output.addr(), output_bytes)
        || ranges_overlap(
            scratch.addr(),
            SCRATCH_BYTES,
            output_len.addr(),
            size_of::<usize>(),
        )
    {
        return MORNLEA_STATUS_SCRATCH;
    }
    if ranges_overlap(input.addr(), input_len, output.addr(), output_bytes)
        || ranges_overlap(
            input.addr(),
            input_len,
            output_len.addr(),
            size_of::<usize>(),
        )
        || ranges_overlap(
            output.addr(),
            output_bytes,
            output_len.addr(),
            size_of::<usize>(),
        )
    {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }

    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    // SAFETY: `output_len` is non-null, aligned, address-valid, exclusive
    // for this call, and disjoint from every other buffer; the exclusive
    // borrow below is sound.
    let published = unsafe { &mut *output_len };
    catch_and_publish(published, || {
        // SAFETY: `input` is non-null, `input_len <= isize::MAX`, address
        // arithmetic does not wrap, and the caller guarantees read validity.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
        let input = MeshInput::parse_structural(bytes).map_err(|error| match error {
            InputError::Input => MORNLEA_STATUS_INPUT,
            InputError::Registry => MORNLEA_STATUS_REGISTRY,
            InputError::Emission => MORNLEA_STATUS_EMISSION,
        })?;
        if center_is_air(&input) {
            return Ok(0);
        }
        input.validate_registry(true).map_err(|error| match error {
            InputError::Input => MORNLEA_STATUS_INPUT,
            InputError::Registry => MORNLEA_STATUS_REGISTRY,
            InputError::Emission => MORNLEA_STATUS_EMISSION,
        })?;
        // SAFETY: `scratch` passed alignment, length, and address-range checks
        // before entering `catch_unwind`.
        let mut scratch = unsafe { light_scratch_from_raw(scratch) };
        build_light(&input, &mut scratch).map_err(|error| match error {
            LightError::EmissionOutOfRange => MORNLEA_STATUS_EMISSION,
            LightError::QueueOverflow => MORNLEA_STATUS_QUEUE_OVERFLOW,
        })?;
        let registry_count = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        let words_per_row = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
        let mut blocks = Box::new([0u16; 110592]);
        for (slot, pair) in blocks.iter_mut().zip(input.blocks.chunks_exact(2)) {
            *slot = u16::from_le_bytes([pair[0], pair[1]]);
        }
        let mut heights_present = Box::new([false; 9]);
        for (slot, &byte) in heights_present.iter_mut().zip(input.heights_present.iter()) {
            *slot = byte != 0;
        }
        let mut heights = Box::new([[0i16; 256]; 9]);
        for (column, stripe) in heights.iter_mut().zip(input.heights.chunks_exact(512)) {
            for (slot, pair) in column.iter_mut().zip(stripe.chunks_exact(2)) {
                *slot = i16::from_le_bytes([pair[0], pair[1]]);
            }
        }
        let entries_base =
            16 + input.blocks.len() + input.heights_present.len() + input.heights.len();
        let entries_end = entries_base + registry_count * 20;
        let entries: Vec<_> = input.registry.entries().collect();
        let mut visibility = Vec::with_capacity(registry_count * words_per_row);
        for word in bytes[entries_end..].chunks_exact(8) {
            let word: [u8; 8] = word.try_into().expect("exact-size chunk");
            visibility.push(u64::from_le_bytes(word));
        }
        let registry = MeshRegistry::try_new(&entries, &visibility, input.air_id, input.barrier_id)
            .map_err(|error| match error {
                KernelError::EmissionOutOfRange => MORNLEA_STATUS_EMISSION,
                KernelError::InvalidRegistry => MORNLEA_STATUS_REGISTRY,
                _ => MORNLEA_STATUS_PANIC,
            })?;
        let view = MeshView {
            blocks: &blocks,
            heights_present: &heights_present,
            heights: &heights,
            section_origin_y: input.section_origin_y,
            registry: &registry,
        };
        let mut typed = MeshScratch::try_new().map_err(|_| MORNLEA_STATUS_PANIC)?;
        let mut staged = MeshStage::new(&mut typed.stage[..]);
        mesh_typed(&view, &scratch, &mut staged).map_err(|_| MORNLEA_STATUS_PANIC)?;
        let staged = staged.output();
        // SAFETY: `output` is non-null, aligned, range-valid, and disjoint
        // from `input`, `scratch` and `output_len`; it is only written after
        // the staged count passed the capacity check below.
        let output = unsafe { std::slice::from_raw_parts_mut(output, output_capacity) };
        if staged.len() > output.len() {
            return Err(MORNLEA_STATUS_OUTPUT_OVERFLOW);
        }
        for (slot, quad) in output.iter_mut().zip(staged.iter()) {
            *slot = quad.packed();
        }
        Ok(staged.len())
    })
}
