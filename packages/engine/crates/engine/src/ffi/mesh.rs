use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mornlea_mesh_section(
    abi_version: u32,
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
    // The `output_len` pointer itself is validated above by address only; the
    // metadata word stays untouched through every check below, and the clear
    // runs only after the complete range and overlap preflight, so an aliased
    // `output_len` is never stored through.
    if input.is_null() || scratch.is_null() || output.is_null() {
        return MORNLEA_STATUS_INVALID_ARGUMENT;
    }
    if abi_version != ABI_VERSION {
        return MORNLEA_STATUS_ABI_VERSION;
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

    // The metadata word is cleared here: every range and overlap check above
    // passed, so `output_len` is exclusive for this call, and a valid
    // non-aliased pointer reads zero on every later error path.
    // SAFETY: `output_len` is non-null, aligned, address-valid, and disjoint
    // from every other buffer.
    unsafe { output_len.write(0) };

    // SAFETY: `output_len` is non-null, aligned, address-valid, exclusive
    // for this call, and disjoint from every other buffer; the exclusive
    // borrow below is sound.
    let published = unsafe { &mut *output_len };
    catch_and_publish(published, || {
        // SAFETY: input 非空，范围不超过 isize::MAX 且地址加法不回绕；调用方声明其可读。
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
        // SAFETY: scratch 在进入 catch_unwind 前已通过对齐、长度和地址范围检查。
        let mut scratch = unsafe { light_scratch_from_raw(scratch) };
        build_light(&input, &input.registry, &mut scratch).map_err(|error| match error {
            LightError::EmissionOutOfRange => MORNLEA_STATUS_EMISSION,
            LightError::QueueOverflow => MORNLEA_STATUS_QUEUE_OVERFLOW,
        })?;
        // Stage the complete quad stream in a separate owned `MeshScratch`
        // before touching the caller output: the typed access answers the
        // shared `mesh_geometry` core from a field-for-field decode of the
        // validated byte input, the fixed stage bounds the whole stream, and
        // the caller slice is written only after the staged count passes the
        // capacity check — so a short buffer reports status 7 with metadata
        // zero and every payload slot untouched instead of a partial prefix.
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
        let mut entries = Vec::with_capacity(registry_count);
        for record in bytes[entries_base..entries_end].chunks_exact(20) {
            let mut material = [0u16; 6];
            for (slot, pair) in material.iter_mut().zip(record[4..16].chunks_exact(2)) {
                *slot = u16::from_le_bytes([pair[0], pair[1]]);
            }
            let model = match record[19] {
                0 => MeshModel::Default,
                1 => MeshModel::StandingTorch,
                2 => MeshModel::WallTorchPosX,
                3 => MeshModel::WallTorchNegX,
                4 => MeshModel::WallTorchPosZ,
                5 => MeshModel::WallTorchNegZ,
                6 => MeshModel::Bed,
                _ => return Err(MORNLEA_STATUS_REGISTRY),
            };
            entries.push(MeshRegistryEntry {
                id: u16::from_le_bytes([record[0], record[1]]),
                opaque: record[2] != 0,
                emission: record[3],
                material,
                fluid_height: record[16],
                light_attenuation: record[17],
                block_top_raw: record[18],
                model,
            });
        }
        let mut visibility = Vec::with_capacity(registry_count * words_per_row);
        for word in bytes[entries_end..].chunks_exact(8) {
            let word: [u8; 8] = word.try_into().expect("exact-size chunk");
            visibility.push(u64::from_le_bytes(word));
        }
        // Rebuild the registry through the shared typed constructor: the byte
        // lane already accepted this exact table, so only an invariant breach
        // can fail here, converging to the mapped status below.
        let registry = try_new_registry(&entries, &visibility, input.air_id, input.barrier_id)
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
        // The 552960-byte legacy scratch above stays the light workspace; the
        // staged geometry lives in this separate owned `MeshScratch` (heap
        // boxes, so the two lanes never alias and no typed state is stuffed
        // into the legacy buffer).
        let mut typed = MeshScratch::try_new().map_err(|_| MORNLEA_STATUS_PANIC)?;
        let access = TypedMeshAccess::new(&view);
        let mut staged = MeshStage::new(&mut typed.stage[..]);
        // `MeshStage` fails only with `OutputInvariant`: the 40960-quad stage
        // bound covers every accepted registry, so exhaustion means the
        // geometry contract itself broke and converges to status 9 with the
        // caller output untouched.
        mesh_geometry(&access, &scratch, &mut staged).map_err(|_| MORNLEA_STATUS_PANIC)?;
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
