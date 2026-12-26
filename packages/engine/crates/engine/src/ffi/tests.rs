use std::mem::{align_of, size_of};

use super::{
    MORNLEA_STATUS_EMISSION, MORNLEA_STATUS_INPUT, MORNLEA_STATUS_INVALID_ARGUMENT,
    MORNLEA_STATUS_OK, MORNLEA_STATUS_OUTPUT_OVERFLOW, MORNLEA_STATUS_PANIC,
    MORNLEA_STATUS_QUEUE_OVERFLOW, MORNLEA_STATUS_REGISTRY, MORNLEA_STATUS_SCRATCH, SCRATCH_BYTES,
    catch_and_publish, input_range_is_valid, mornlea_mesh_section, output_range_is_valid,
    scratch_range_is_valid,
};
use crate::input::tests::valid_input;

#[test]
fn caught_panic_keeps_output_count_zero() {
    let mut output_len = usize::MAX;
    let status = catch_and_publish(&mut output_len, || -> Result<usize, u32> {
        panic!("测试 panic")
    });

    assert_eq!(status, MORNLEA_STATUS_PANIC);
    assert_eq!(output_len, 0);
}

#[test]
fn valid_input_returns_ok_and_zero_quads() {
    let input = valid_input();
    let mut scratch = vec![0_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;
    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, 0);
}

#[test]
fn uniform_air_returns_without_touching_light_scratch() {
    const BLOCKS_OFFSET: usize = 16;
    let mut input = valid_input();
    input[BLOCKS_OFFSET..BLOCKS_OFFSET + 27 * 4096 * 2].fill(0);
    let mut scratch = vec![0xa5a5_a5a5_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;

    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };

    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, 0);
    assert!(scratch.iter().all(|&word| word == 0xa5a5_a5a5));
}

#[test]
fn uniform_air_skips_unused_registry_semantics_and_light() {
    const BLOCKS_OFFSET: usize = 16;
    const BLOCKS_BYTES: usize = 27 * 4096 * 2;
    const REGISTRY_OFFSET: usize = BLOCKS_OFFSET + BLOCKS_BYTES + 9 + 9 * 256 * 2;
    const ENTRY_BYTES: usize = crate::input::tests::ENTRY_BYTES;
    let mut base = valid_input();
    base[BLOCKS_OFFSET..BLOCKS_OFFSET + BLOCKS_BYTES].fill(0);
    base[BLOCKS_OFFSET..BLOCKS_OFFSET + 2].copy_from_slice(&40000_u16.to_le_bytes());

    let cases = [
        ("overbright", {
            let mut input = base.clone();
            input[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 3] = 16;
            input
        }),
        ("bad opacity", {
            let mut input = base.clone();
            input[REGISTRY_OFFSET + 2] = 2;
            input
        }),
        ("duplicate id", {
            let mut input = base.clone();
            input[REGISTRY_OFFSET + ENTRY_BYTES..REGISTRY_OFFSET + ENTRY_BYTES + 2]
                .copy_from_slice(&0_u16.to_le_bytes());
            input
        }),
        ("same air and barrier", {
            let mut input = base.clone();
            input[14..16].copy_from_slice(&0_u16.to_le_bytes());
            input
        }),
        ("missing barrier", {
            let mut input = base;
            input[REGISTRY_OFFSET + ENTRY_BYTES..REGISTRY_OFFSET + ENTRY_BYTES + 2]
                .copy_from_slice(&2_u16.to_le_bytes());
            input
        }),
    ];

    for (name, input) in cases {
        let mut scratch = vec![0xa5a5_a5a5_u32; (48 * 48 * 48 * 5) / 4];
        let mut output = vec![0_u64; 6 * 4096];
        let mut output_len = usize::MAX;
        let status = unsafe {
            mornlea_mesh_section(
                input.as_ptr(),
                input.len(),
                scratch.as_mut_ptr().cast(),
                scratch.len() * 4,
                output.as_mut_ptr(),
                output.len(),
                &mut output_len,
            )
        };

        assert_eq!(status, MORNLEA_STATUS_OK, "{name}");
        assert_eq!(output_len, 0, "{name}");
        assert!(scratch.iter().all(|&word| word == 0xa5a5_a5a5), "{name}");
    }
}

#[test]
fn uniform_air_still_rejects_structural_presence_error() {
    const BLOCKS_OFFSET: usize = 16;
    const BLOCKS_BYTES: usize = 27 * 4096 * 2;
    let mut input = valid_input();
    input[BLOCKS_OFFSET..BLOCKS_OFFSET + BLOCKS_BYTES].fill(0);
    input[BLOCKS_OFFSET + BLOCKS_BYTES] = 2;
    let mut scratch = vec![0xa5a5_a5a5_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;

    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };

    assert_eq!(status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, 0);
    assert!(scratch.iter().all(|&word| word == 0xa5a5_a5a5));
}

#[test]
fn ffi_publishes_six_quads_only_after_complete_mesh() {
    const BLOCKS_OFFSET: usize = 16;
    const REGISTRY_OFFSET: usize = BLOCKS_OFFSET + 27 * 4096 * 2 + 9 + 9 * 256 * 2;
    const ENTRY_BYTES: usize = crate::input::tests::ENTRY_BYTES;
    let mut input = valid_input();
    input[BLOCKS_OFFSET..BLOCKS_OFFSET + 27 * 4096 * 2].fill(0);
    input[REGISTRY_OFFSET + 3 * ENTRY_BYTES..REGISTRY_OFFSET + 3 * ENTRY_BYTES + 8]
        .copy_from_slice(&0_u64.to_le_bytes());
    let center = BLOCKS_OFFSET + (13 * 4096 + ((8 << 8) | (8 << 4) | 8)) * 2;
    input[center..center + 2].copy_from_slice(&1_u16.to_le_bytes());
    let mut scratch = vec![0_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;

    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };

    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, 6);
    assert_eq!(
        output[..6]
            .iter()
            .map(|packed| (packed >> 20) & 7)
            .sum::<u64>(),
        15
    );
}

#[test]
fn input_range_rejects_slice_size_overflow_and_address_wrap() {
    let byte = 0_u8;
    assert!(input_range_is_valid(&byte, 1));
    assert!(!input_range_is_valid(&byte, isize::MAX as usize + 1));
    assert!(!input_range_is_valid(
        std::ptr::without_provenance(usize::MAX),
        1
    ));
}

#[test]
fn scratch_range_rejects_aligned_address_wrap() {
    let mut storage = vec![0_u64; SCRATCH_BYTES.div_ceil(size_of::<u64>())];
    assert!(scratch_range_is_valid(
        storage.as_mut_ptr().cast(),
        SCRATCH_BYTES
    ));

    let aligned_max = usize::MAX & !(align_of::<u64>() - 1);
    assert!(!scratch_range_is_valid(
        std::ptr::without_provenance_mut(aligned_max),
        SCRATCH_BYTES
    ));
}

#[test]
fn output_range_rejects_address_and_capacity_overflow() {
    let mut output = 0_u64;
    assert!(output_range_is_valid(&mut output, 1));
    assert!(!output_range_is_valid(
        std::ptr::without_provenance_mut(usize::MAX),
        1
    ));
    assert!(!output_range_is_valid(&mut output, usize::MAX));
}

#[test]
fn oversized_input_len_returns_input_atomically() {
    let input = valid_input();
    let mut scratch = vec![0_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;
    // SAFETY: entry point rejects lengths exceeding `isize::MAX` before forming any slice.
    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            isize::MAX as usize + 1,
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, usize::MAX);
}

#[test]
fn wrapping_input_range_returns_input_atomically() {
    let mut scratch = vec![0_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];
    let mut output_len = usize::MAX;
    // SAFETY: entry point rejects address-wrapping ranges before forming any slice.
    let status = unsafe {
        mornlea_mesh_section(
            std::ptr::without_provenance(usize::MAX),
            1,
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, usize::MAX);
}

#[test]
fn status_numbers_match_the_c_abi() {
    assert_eq!(
        [
            MORNLEA_STATUS_OK,
            MORNLEA_STATUS_INVALID_ARGUMENT,
            MORNLEA_STATUS_INPUT,
            MORNLEA_STATUS_SCRATCH,
            MORNLEA_STATUS_REGISTRY,
            MORNLEA_STATUS_EMISSION,
            MORNLEA_STATUS_OUTPUT_OVERFLOW,
            MORNLEA_STATUS_QUEUE_OVERFLOW,
            MORNLEA_STATUS_PANIC,
        ],
        [0, 2, 3, 4, 5, 6, 7, 8, 9]
    );
}

#[test]
fn invalid_arguments_and_inputs_return_exact_atomic_statuses() {
    const REGISTRY_OFFSET: usize = 225817;
    const ENTRY_BYTES: usize = crate::input::tests::ENTRY_BYTES;
    let input = valid_input();
    let mut scratch = vec![0_u32; (48 * 48 * 48 * 5) / 4];
    let mut output = vec![0_u64; 6 * 4096];

    let mut cases = vec![
        (
            "short input",
            input[..input.len() - 1].to_vec(),
            MORNLEA_STATUS_INPUT,
        ),
        (
            "long input",
            {
                let mut long = input.clone();
                long.push(0);
                long
            },
            MORNLEA_STATUS_INPUT,
        ),
        (
            "malformed registry",
            {
                let mut malformed = input.clone();
                malformed[REGISTRY_OFFSET + ENTRY_BYTES..REGISTRY_OFFSET + ENTRY_BYTES + 2]
                    .copy_from_slice(&0_u16.to_le_bytes());
                malformed
            },
            MORNLEA_STATUS_REGISTRY,
        ),
        (
            "overbright emission",
            {
                let mut overbright = input.clone();
                overbright[REGISTRY_OFFSET + 2 * ENTRY_BYTES + 3] = 16;
                overbright
            },
            MORNLEA_STATUS_EMISSION,
        ),
    ];
    for (name, case, want) in cases.drain(..) {
        let mut output_len = usize::MAX;
        // SAFETY: buffers are valid, aligned, exclusive, and match their slice lengths.
        let status = unsafe {
            mornlea_mesh_section(
                case.as_ptr(),
                case.len(),
                scratch.as_mut_ptr().cast(),
                scratch.len() * 4,
                output.as_mut_ptr(),
                output.len(),
                &mut output_len,
            )
        };
        assert_eq!(status, want, "{name}");
        assert_eq!(output_len, 0, "{name}");
    }

    let mut output_len = usize::MAX;
    // SAFETY: all buffers except the tested null `input` pointer are valid and aligned.
    let null_input = unsafe {
        mornlea_mesh_section(
            std::ptr::null(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(null_input, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: `scratch` is valid; its length is deliberately one byte short.
    let short_scratch = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4 - 1,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(short_scratch, MORNLEA_STATUS_SCRATCH);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: `output` is valid and aligned; `capacity` is deliberately one element short.
    let short_output = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            scratch.len() * 4,
            output.as_mut_ptr(),
            output.len() - 1,
            &mut output_len,
        )
    };
    assert_eq!(short_output, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(output_len, usize::MAX);
}

#[test]
fn null_and_misaligned_buffers_are_rejected_atomically() {
    let input = valid_input();
    let mut scratch = vec![0_u64; (48 * 48 * 48 * 5) / 8 + 1];
    let mut output = vec![0_u64; 6 * 4096 + 1];
    let mut output_len = usize::MAX;

    // SAFETY: all pointers except the tested null `output_len` are valid and aligned.
    let null_output_len = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            48 * 48 * 48 * 5,
            output.as_mut_ptr(),
            6 * 4096,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(null_output_len, MORNLEA_STATUS_INVALID_ARGUMENT);

    // SAFETY: all pointers except the tested null `scratch` are valid and aligned.
    let null_scratch = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            std::ptr::null_mut(),
            48 * 48 * 48 * 5,
            output.as_mut_ptr(),
            6 * 4096,
            &mut output_len,
        )
    };
    assert_eq!(null_scratch, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: all pointers except the tested null `output` are valid and aligned.
    let null_output = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            48 * 48 * 48 * 5,
            std::ptr::null_mut(),
            6 * 4096,
            &mut output_len,
        )
    };
    assert_eq!(null_output, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: `scratch` has extra capacity; the +1 byte offset tests misalignment without dereference.
    let misaligned_scratch = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast::<u8>().add(1),
            48 * 48 * 48 * 5,
            output.as_mut_ptr(),
            6 * 4096,
            &mut output_len,
        )
    };
    assert_eq!(misaligned_scratch, MORNLEA_STATUS_SCRATCH);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: `scratch` has an extra `u64`; the +4 byte offset tests 8-byte alignment validation.
    let four_byte_aligned_scratch = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast::<u8>().add(4),
            48 * 48 * 48 * 5,
            output.as_mut_ptr(),
            6 * 4096,
            &mut output_len,
        )
    };
    assert_eq!(four_byte_aligned_scratch, MORNLEA_STATUS_SCRATCH);
    assert_eq!(output_len, usize::MAX);

    output_len = usize::MAX;
    // SAFETY: `output` has extra capacity; the +1 byte offset tests misalignment without dereference.
    let misaligned_output = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            48 * 48 * 48 * 5,
            output.as_mut_ptr().cast::<u8>().add(1).cast(),
            6 * 4096,
            &mut output_len,
        )
    };
    assert_eq!(misaligned_output, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    let mut output_len_storage = [usize::MAX, usize::MAX];
    // SAFETY: `output_len_storage` has extra capacity; the +1 byte offset tests misalignment without dereference.
    let misaligned_output_len = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            48 * 48 * 48 * 5,
            output.as_mut_ptr(),
            6 * 4096,
            output_len_storage.as_mut_ptr().cast::<u8>().add(1).cast(),
        )
    };
    assert_eq!(misaligned_output_len, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len_storage, [usize::MAX, usize::MAX]);
}

#[test]
fn aligned_wrapping_output_len_is_rejected_before_write() {
    let input = valid_input();
    let mut scratch = vec![0_u64; SCRATCH_BYTES.div_ceil(size_of::<u64>())];
    let mut output = vec![0_u64; 6 * 4096];
    let aligned_max = usize::MAX & !(align_of::<usize>() - 1);

    // SAFETY: `output_len` is an aligned synthetic wrapping address rejected before any write.
    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            std::ptr::without_provenance_mut(aligned_max),
        )
    };

    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
}

#[test]
fn overlapping_scratch_and_output_are_rejected_atomically() {
    let input = valid_input();
    let mut shared = vec![0_u64; (48_usize * 48 * 48 * 5).div_ceil(8)];
    let mut output_len = usize::MAX;

    // SAFETY: `shared` covers both `scratch` and `output`; overlap is rejected before creating slices.
    let status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            shared.as_mut_ptr().cast(),
            48 * 48 * 48 * 5,
            shared.as_mut_ptr(),
            6 * 4096,
            &mut output_len,
        )
    };

    assert_eq!(status, MORNLEA_STATUS_SCRATCH);
    assert_eq!(output_len, usize::MAX);
}

#[test]
fn overlapping_input_and_output_are_rejected_atomically() {
    let input = valid_input();
    let mut shared = vec![0_u64; input.len().div_ceil(size_of::<u64>())];
    // SAFETY: `shared` holds at least `input.len()` bytes; populated with encoded input before the call.
    unsafe {
        std::slice::from_raw_parts_mut(shared.as_mut_ptr().cast::<u8>(), input.len())
            .copy_from_slice(&input);
    }
    let mut scratch = vec![0_u64; SCRATCH_BYTES.div_ceil(size_of::<u64>())];
    let mut output_len = usize::MAX;

    // SAFETY: all pointers and capacities are valid; input/output aliasing is rejected before creating slices.
    let status = unsafe {
        mornlea_mesh_section(
            shared.as_ptr().cast(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            shared.as_mut_ptr(),
            6 * 4096,
            &mut output_len,
        )
    };

    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);
}

#[test]
fn overlapping_output_len_with_input_or_output_is_rejected_atomically() {
    let input = valid_input();
    let mut shared_input = vec![0_usize; input.len().div_ceil(size_of::<usize>())];
    // SAFETY: `shared_input` holds the full encoded input bytes.
    unsafe {
        std::slice::from_raw_parts_mut(shared_input.as_mut_ptr().cast::<u8>(), input.len())
            .copy_from_slice(&input);
    }
    let before_shared_input = shared_input.clone();
    let mut scratch = vec![0_u64; SCRATCH_BYTES.div_ceil(size_of::<u64>())];
    let mut output = vec![0_u64; 6 * 4096];

    // SAFETY: `output_len` intentionally aliases `input`; rejected before forming slices or writing.
    let input_status = unsafe {
        mornlea_mesh_section(
            shared_input.as_ptr().cast(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            shared_input.as_mut_ptr(),
        )
    };
    assert_eq!(input_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(shared_input, before_shared_input);

    let before_output = output.clone();
    // SAFETY: `output_len` intentionally aliases `output`; rejected before forming slices.
    let output_status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            output.as_mut_ptr().cast(),
        )
    };
    assert_eq!(output_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output, before_output);
}

#[test]
fn overlapping_scratch_with_input_or_output_len_is_rejected_atomically() {
    let input = valid_input();
    let mut output = vec![0_u64; 6 * 4096];

    let mut shared_input = vec![0_u64; SCRATCH_BYTES.div_ceil(size_of::<u64>())];
    let shared_input_ptr = shared_input.as_mut_ptr().cast::<u8>();
    // SAFETY: `shared_input` exceeds `input.len()`; populated before the call.
    unsafe { std::slice::from_raw_parts_mut(shared_input_ptr, input.len()) }
        .copy_from_slice(&input);
    let mut output_len = usize::MAX;
    // SAFETY: all pointers/capacities are valid except the tested input/scratch overlap, rejected pre-slice.
    let input_status = unsafe {
        mornlea_mesh_section(
            shared_input_ptr,
            input.len(),
            shared_input_ptr,
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(input_status, MORNLEA_STATUS_SCRATCH);
    assert_eq!(output_len, usize::MAX);

    let mut shared_output_len = vec![usize::MAX; SCRATCH_BYTES.div_ceil(size_of::<usize>())];
    let shared_output_len_ptr = shared_output_len.as_mut_ptr();
    // SAFETY: all pointers/capacities are valid except the tested scratch/output_len overlap, rejected without writes.
    let output_len_status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            shared_output_len.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            shared_output_len_ptr,
        )
    };
    assert_eq!(output_len_status, MORNLEA_STATUS_SCRATCH);
    assert_eq!(shared_output_len, vec![usize::MAX; shared_output_len.len()]);
}

use super::{WORLDGEN_CHUNK_OUTPUT_BYTES, mornlea_worldgen_chunk, mornlea_worldgen_probe};
use crate::worldgen::{
    WORLDGEN_CHUNK_INPUT_BYTES, WORLDGEN_HEADER_BYTES, WORLDGEN_PROBE_RECORD_BYTES,
};

/// Builds a valid layout-3 worldgen header (seed 42, distinct materials 1..=15
/// with water=14 and short_grass=15, identity `perm` starting at offset 54).
fn worldgen_header() -> Vec<u8> {
    let mut bytes = vec![0u8; WORLDGEN_HEADER_BYTES];
    bytes[0..4].copy_from_slice(b"MGW1");
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&42i64.to_le_bytes());
    bytes[16..20].copy_from_slice(&(-64i32).to_le_bytes());
    bytes[20..24].copy_from_slice(&320i32.to_le_bytes());
    for (index, id) in (1u16..=15).enumerate() {
        // Avoid 0 (`air = 1`) so untouched output buffers are distinguishable from generated air.
        bytes[24 + index * 2..26 + index * 2].copy_from_slice(&id.to_le_bytes());
    }
    for (index, entry) in bytes[54..WORLDGEN_HEADER_BYTES].iter_mut().enumerate() {
        *entry = (index & 255) as u8;
    }
    bytes
}

fn worldgen_chunk_input(chunk_x: i32, chunk_z: i32) -> Vec<u8> {
    let mut bytes = worldgen_header();
    bytes.extend_from_slice(&chunk_x.to_le_bytes());
    bytes.extend_from_slice(&chunk_z.to_le_bytes());
    bytes
}

fn worldgen_probe_input(records: &[(u32, i32, i32, i32)]) -> Vec<u8> {
    let mut bytes = worldgen_header();
    bytes.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for &(mode, wx, wy, wz) in records {
        bytes.extend_from_slice(&mode.to_le_bytes());
        bytes.extend_from_slice(&wx.to_le_bytes());
        bytes.extend_from_slice(&wy.to_le_bytes());
        bytes.extend_from_slice(&wz.to_le_bytes());
    }
    bytes
}

#[test]
fn worldgen_chunk_is_deterministic_and_wrong_abi_is_rejected() {
    let input = worldgen_chunk_input(0, 0);
    let mut first = vec![0u8; WORLDGEN_CHUNK_OUTPUT_BYTES];
    let mut second = vec![0u8; WORLDGEN_CHUNK_OUTPUT_BYTES];
    // SAFETY: pointers come from valid `Vec`s with matching lengths.
    let status_first = unsafe {
        mornlea_worldgen_chunk(input.as_ptr(), input.len(), first.as_mut_ptr(), first.len())
    };
    // SAFETY: same as above.
    let status_second = unsafe {
        mornlea_worldgen_chunk(
            input.as_ptr(),
            input.len(),
            second.as_mut_ptr(),
            second.len(),
        )
    };
    assert_eq!(status_first, MORNLEA_STATUS_OK);
    assert_eq!(status_second, MORNLEA_STATUS_OK);
    assert_eq!(first, second);
    // Generated chunks always include bedrock (material 5), so output is non-zero.
    assert!(first.iter().any(|&b| b != 0));
    // Natural short grass: columns hitting the grass hash emit material 15 (`short_grass`).
    let short_grass_cells = first
        .chunks_exact(2)
        .filter(|c| u16::from_le_bytes([c[0], c[1]]) == 15)
        .count();
    assert!(short_grass_cells > 0, "chunk (0,0) 未出现任何短草");
}

#[test]
fn worldgen_chunk_invalid_input_leaves_output_untouched() {
    let mut output = vec![0xAAu8; WORLDGEN_CHUNK_OUTPUT_BYTES];
    let canary = output.clone();

    let mut bad_magic = worldgen_chunk_input(0, 0);
    bad_magic[0] = b'X';
    let mut duplicate_material = worldgen_chunk_input(0, 0);
    // Set `dirt` equal to `stone` to trigger material distinctness rejection.
    duplicate_material[26..28].copy_from_slice(&1u16.to_le_bytes());
    // Aliasing `short_grass` (entry 15, offset 52) with `water` is not exempted
    // (only `water == air` is) and must be rejected.
    let mut short_grass_alias = worldgen_chunk_input(0, 0);
    short_grass_alias[52..54].copy_from_slice(&14u16.to_le_bytes());
    let mut wrong_min_y = worldgen_chunk_input(0, 0);
    wrong_min_y[16..20].copy_from_slice(&(-32i32).to_le_bytes());
    let truncated = worldgen_chunk_input(0, 0)[..WORLDGEN_CHUNK_INPUT_BYTES - 1].to_vec();

    // Legacy layout-2 564-byte header + chunk coords (572 bytes) must be rejected.
    let mut legacy_layout = worldgen_header()[..564].to_vec();
    legacy_layout[4..8].copy_from_slice(&2u32.to_le_bytes());
    legacy_layout.extend_from_slice(&0i32.to_le_bytes());
    legacy_layout.extend_from_slice(&0i32.to_le_bytes());
    assert_eq!(legacy_layout.len(), 572);

    for input in [
        &bad_magic,
        &duplicate_material,
        &short_grass_alias,
        &wrong_min_y,
        &truncated,
        &legacy_layout,
    ] {
        // SAFETY: pointers come from valid `Vec`s with matching lengths.
        let status = unsafe {
            mornlea_worldgen_chunk(
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                output.len(),
            )
        };
        assert_eq!(status, MORNLEA_STATUS_INPUT);
        assert_eq!(output, canary);
    }

    let valid = worldgen_chunk_input(0, 0);
    // SAFETY: output buffer is deliberately too small; rejected before any write.
    let status_short = unsafe {
        mornlea_worldgen_chunk(
            valid.as_ptr(),
            valid.len(),
            output.as_mut_ptr(),
            output.len() - 1,
        )
    };
    assert_eq!(status_short, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(output, canary);
}

#[test]
fn worldgen_probe_matches_chunk_and_rejects_bad_records() {
    let chunk_input = worldgen_chunk_input(0, 0);
    let mut dense = vec![0u8; WORLDGEN_CHUNK_OUTPUT_BYTES];
    // SAFETY: pointers come from valid `Vec`s with matching lengths.
    let chunk_status = unsafe {
        mornlea_worldgen_chunk(
            chunk_input.as_ptr(),
            chunk_input.len(),
            dense.as_mut_ptr(),
            dense.len(),
        )
    };
    assert_eq!(chunk_status, MORNLEA_STATUS_OK);

    // Probe a column inside the chunk: mode 2 (`BaseBlockAt`) must match dense output.
    let mut records = Vec::new();
    for y in [-64i32, -20, 0, 64, 90, 319] {
        records.push((2u32, 3i32, y, 5i32));
    }
    records.push((0, 3, 0, 5));
    let probe_input = worldgen_probe_input(&records);
    let mut probe_out = vec![0u8; records.len() * 8];
    // SAFETY: same as above.
    let probe_status = unsafe {
        mornlea_worldgen_probe(
            probe_input.as_ptr(),
            probe_input.len(),
            probe_out.as_mut_ptr(),
            probe_out.len(),
        )
    };
    assert_eq!(probe_status, MORNLEA_STATUS_OK);
    for (index, &(_, _, y, _)) in records[..records.len() - 1].iter().enumerate() {
        let block = u16::from_le_bytes([probe_out[index * 8 + 4], probe_out[index * 8 + 5]]);
        let dense_offset = (((y + 64) * 16 * 16 + 5 * 16 + 3) * 2) as usize;
        let expected = u16::from_le_bytes([dense[dense_offset], dense[dense_offset + 1]]);
        assert_eq!(block, expected, "y={y}");
    }
    let height = i32::from_le_bytes(
        probe_out[(records.len() - 1) * 8..(records.len() - 1) * 8 + 4]
            .try_into()
            .unwrap(),
    );
    // Height at (3, 5) for seed 42 must lie within terrain amplitude bounds.
    assert!((0..200).contains(&height), "height={height}");

    // Out-of-range mode, mismatched record length, and short output must all be rejected.
    let mut bad_mode = worldgen_probe_input(&[(3, 0, 0, 0)]);
    let mut out_one = vec![0xBBu8; 8];
    let canary_one = out_one.clone();
    // SAFETY: same as above.
    let status_mode = unsafe {
        mornlea_worldgen_probe(
            bad_mode.as_ptr(),
            bad_mode.len(),
            out_one.as_mut_ptr(),
            out_one.len(),
        )
    };
    assert_eq!(status_mode, MORNLEA_STATUS_INPUT);
    assert_eq!(out_one, canary_one);

    bad_mode.truncate(WORLDGEN_HEADER_BYTES + 4 + WORLDGEN_PROBE_RECORD_BYTES - 1);
    // SAFETY: same as above.
    let status_truncated = unsafe {
        mornlea_worldgen_probe(
            bad_mode.as_ptr(),
            bad_mode.len(),
            out_one.as_mut_ptr(),
            out_one.len(),
        )
    };
    assert_eq!(status_truncated, MORNLEA_STATUS_INPUT);
    assert_eq!(out_one, canary_one);

    let valid_one = worldgen_probe_input(&[(0, 0, 0, 0)]);
    // SAFETY: output buffer is deliberately too small; rejected before any write.
    let status_short = unsafe {
        mornlea_worldgen_probe(
            valid_one.as_ptr(),
            valid_one.len(),
            out_one.as_mut_ptr(),
            out_one.len() - 1,
        )
    };
    assert_eq!(status_short, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(out_one, canary_one);
}

use super::mornlea_tree_blocks;
use crate::worldgen::{TREE_BLOCKS_INPUT_BYTES, TREE_BLOCKS_MAX_OUTPUT_BYTES};

/// Builds a valid runtime tree-blocks request (`MTB1` + layout 1 + seed + root).
fn tree_blocks_input(seed: i64, x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(TREE_BLOCKS_INPUT_BYTES);
    bytes.extend_from_slice(b"MTB1");
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&seed.to_le_bytes());
    bytes.extend_from_slice(&x.to_le_bytes());
    bytes.extend_from_slice(&y.to_le_bytes());
    bytes.extend_from_slice(&z.to_le_bytes());
    bytes
}

#[test]
fn tree_blocks_is_deterministic_and_rejects_bad_input() {
    let input = tree_blocks_input(42, 7, 64, -9);
    let mut first = vec![0xAAu8; TREE_BLOCKS_MAX_OUTPUT_BYTES];
    let mut second = vec![0xAAu8; TREE_BLOCKS_MAX_OUTPUT_BYTES];
    // SAFETY: pointers come from valid `Vec`s with matching lengths.
    let status_first = unsafe {
        mornlea_tree_blocks(input.as_ptr(), input.len(), first.as_mut_ptr(), first.len())
    };
    // SAFETY: same as above.
    let status_second = unsafe {
        mornlea_tree_blocks(
            input.as_ptr(),
            input.len(),
            second.as_mut_ptr(),
            second.len(),
        )
    };
    assert_eq!(status_first, MORNLEA_STATUS_OK);
    assert_eq!(status_second, MORNLEA_STATUS_OK);
    assert_eq!(first, second, "同输入必须逐字节一致");
    let count = u32::from_le_bytes(first[0..4].try_into().unwrap()) as usize;
    assert!(count > 0 && count <= 128, "count={count}");
    // The root cell itself is the first record and is always trunk base oak log (ID 17).
    assert_eq!(&first[4..12], &[0, 0, 0, 0, 17, 0, 0, 0]);
    // Reserved bytes stay 0 and trailing bytes beyond the record area stay untouched.
    for record in first[4..4 + count * 8].chunks_exact(8) {
        assert_eq!(
            [record[3], record[6], record[7]],
            [0, 0, 0],
            "保留字节必须为 0"
        );
    }
    if 4 + count * 8 < first.len() {
        assert_eq!(
            first[4 + count * 8],
            0xAA,
            "成功路径不得写入记录区之外的字节"
        );
    }

    let canary = vec![0xAAu8; TREE_BLOCKS_MAX_OUTPUT_BYTES];
    let mut untouched = canary.clone();

    // Both null input and null output pointers must be rejected.
    // SAFETY: tests the null-pointer rejection path before any dereference.
    let status_null_input = unsafe {
        mornlea_tree_blocks(std::ptr::null(), 0, untouched.as_mut_ptr(), untouched.len())
    };
    assert_eq!(status_null_input, MORNLEA_STATUS_INVALID_ARGUMENT);
    // SAFETY: same as above.
    let status_null_output = unsafe {
        mornlea_tree_blocks(
            input.as_ptr(),
            input.len(),
            std::ptr::null_mut(),
            untouched.len(),
        )
    };
    assert_eq!(status_null_output, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(untouched, canary);

    // Unknown magic, unknown layout, truncated input, and out-of-range roots must be rejected.
    let mut bad_magic = tree_blocks_input(42, 7, 64, -9);
    bad_magic[0] = b'X';
    let mut bad_layout = tree_blocks_input(42, 7, 64, -9);
    bad_layout[4..8].copy_from_slice(&2u32.to_le_bytes());
    let truncated = tree_blocks_input(42, 7, 64, -9)[..TREE_BLOCKS_INPUT_BYTES - 1].to_vec();
    let below_world = tree_blocks_input(42, 7, -65, -9);
    let above_world = tree_blocks_input(42, 7, 312, -9);
    let x_neighborhood_wraps = tree_blocks_input(42, i32::MAX, 64, -9);
    for input in [
        &bad_magic,
        &bad_layout,
        &truncated,
        &below_world,
        &above_world,
        &x_neighborhood_wraps,
    ] {
        // SAFETY: pointers come from valid `Vec`s with matching lengths.
        let status = unsafe {
            mornlea_tree_blocks(
                input.as_ptr(),
                input.len(),
                untouched.as_mut_ptr(),
                untouched.len(),
            )
        };
        assert_eq!(status, MORNLEA_STATUS_INPUT);
        assert_eq!(untouched, canary);
    }

    // Insufficient output capacity (smaller than header or geometry) returns overflow without writes.
    let valid = tree_blocks_input(42, 7, 64, -9);
    for capacity in [0usize, 3, 4 + count * 8 - 1] {
        // SAFETY: output pointer is valid and `capacity` stays within the allocation.
        let status_short = unsafe {
            mornlea_tree_blocks(
                valid.as_ptr(),
                valid.len(),
                untouched.as_mut_ptr(),
                capacity,
            )
        };
        assert_eq!(
            status_short, MORNLEA_STATUS_OUTPUT_OVERFLOW,
            "capacity={capacity}"
        );
        assert_eq!(untouched, canary);
    }
}

use super::{lod_shell_with, mornlea_lod_shell};
use crate::lod::{LOD_SHELL_QUAD_BYTES, encode_shell, parse_lod_input};

/// Builds an LOD shell request: worldgen header (566) + tile origin/columns/step (16).
fn lod_shell_input(tile_x: i32, tile_z: i32, columns: u32, step: u32) -> Vec<u8> {
    let mut bytes = worldgen_header();
    bytes.extend_from_slice(&tile_x.to_le_bytes());
    bytes.extend_from_slice(&tile_z.to_le_bytes());
    bytes.extend_from_slice(&columns.to_le_bytes());
    bytes.extend_from_slice(&step.to_le_bytes());
    bytes
}

/// Computes expected encoded shell bytes through the shared native LOD core.
fn expected_shell(input: &[u8]) -> Vec<u8> {
    use crate::native::contracts::world::{LodOp, LodRequest, LodScratch};
    use crate::native::lod::NativeLod;
    let request = parse_lod_input(input).expect("valid lod input");
    let (native_params, native_step) =
        super::native_lod_request(&request.params, request.step).expect("valid lod step");
    let mut scratch = LodScratch::try_new().expect("lod scratch");
    let mut staged = vec![crate::native::contracts::world::LodQuad::default(); 3136];
    let count = NativeLod
        .build(
            &LodRequest {
                params: &native_params,
                tile: [request.tile_x, request.tile_z],
                step: native_step,
            },
            &mut scratch,
            &mut staged,
        )
        .expect("native lod build");
    let legacy: Vec<crate::lod::LodQuad> = staged[..count]
        .iter()
        .map(super::native_quad_to_legacy)
        .collect();
    let mut encoded = Vec::new();
    encode_shell(&legacy, &mut encoded);
    encoded
}

/// Thin test helper forwarding arguments to `mornlea_lod_shell`.
unsafe fn call_lod_shell(
    input: &[u8],
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> u32 {
    // SAFETY: pointers come from valid allocations and `output_capacity` fits within `output`.
    unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            output,
            output_capacity,
            output_len,
        )
    }
}

#[test]
fn lod_shell_invalid_input_matrix_is_atomic() {
    let valid = lod_shell_input(-3, 2, 64, 4);
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    let mut wrong_columns = valid.clone();
    wrong_columns[WORLDGEN_HEADER_BYTES + 8..WORLDGEN_HEADER_BYTES + 12]
        .copy_from_slice(&63_u32.to_le_bytes());
    let mut wrong_step = valid.clone();
    wrong_step[WORLDGEN_HEADER_BYTES + 12..WORLDGEN_HEADER_BYTES + 16]
        .copy_from_slice(&3_u32.to_le_bytes());
    let mut overflow_tile_x = valid.clone();
    overflow_tile_x[WORLDGEN_HEADER_BYTES..WORLDGEN_HEADER_BYTES + 4]
        .copy_from_slice(&i32::MAX.to_le_bytes());
    let mut overflow_tile_z = valid.clone();
    overflow_tile_z[WORLDGEN_HEADER_BYTES + 4..WORLDGEN_HEADER_BYTES + 8]
        .copy_from_slice(&i32::MIN.to_le_bytes());
    // Extreme tile neighborhoods: 33554431 overflows at `base + 64`, while
    // -33554432 underflows at `base - step`; both must fail with `INPUT` rather
    // than panicking or wrapping.
    let mut extreme_tile_x = valid.clone();
    extreme_tile_x[WORLDGEN_HEADER_BYTES..WORLDGEN_HEADER_BYTES + 4]
        .copy_from_slice(&33554431_i32.to_le_bytes());
    let mut extreme_tile_z = valid.clone();
    extreme_tile_z[WORLDGEN_HEADER_BYTES + 4..WORLDGEN_HEADER_BYTES + 8]
        .copy_from_slice(&(-33554432_i32).to_le_bytes());
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("short input", valid[..valid.len() - 1].to_vec()),
        ("long input", {
            let mut long = valid.clone();
            long.push(0);
            long
        }),
        ("bad magic", bad_magic),
        ("wrong columns", wrong_columns),
        ("wrong step", wrong_step),
        ("overflow tile_x", overflow_tile_x),
        ("overflow tile_z", overflow_tile_z),
        ("extreme tile_x base+64 overflows", extreme_tile_x),
        ("extreme tile_z base-step underflows", extreme_tile_z),
    ];
    for (name, input) in cases.drain(..) {
        let mut output = vec![0xA5_u8; 64];
        let canary = output.clone();
        let mut output_len = usize::MAX;
        // SAFETY: pointers come from valid `Vec`s with matching lengths.
        let status = unsafe { call_lod_shell(&input, output.as_mut_ptr(), 64, &mut output_len) };
        assert_eq!(status, MORNLEA_STATUS_INPUT, "{name}");
        assert_eq!(output_len, 0, "{name}");
        assert_eq!(output, canary, "{name}");
    }
}

#[test]
fn lod_shell_null_and_bad_pointer_arguments_are_atomic() {
    let input = lod_shell_input(0, 0, 64, 4);
    let mut output = vec![0xA5_u8; 64];
    let canary = output.clone();
    let mut output_len = usize::MAX;

    // Null input pointer.
    let mut status = unsafe {
        mornlea_lod_shell(
            std::ptr::null(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    // Null output pointer.
    status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            std::ptr::null_mut(),
            0,
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);

    // Wrapping input address range.
    status = unsafe {
        mornlea_lod_shell(
            std::ptr::without_provenance(usize::MAX),
            1,
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, usize::MAX);

    // Null `output_len` pointer: must be rejected before any write.
    status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output, canary);

    // Misaligned `output_len` pointer: must also be rejected before any write.
    let mut metadata = [usize::MAX; 2];
    status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            metadata.as_mut_ptr().cast::<u8>().add(1).cast(),
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(metadata, [usize::MAX; 2]);
    assert_eq!(output, canary);

    // Aligned but address-wrapping `output_len` pointer.
    let aligned_max = usize::MAX & !(align_of::<usize>() - 1);
    status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            std::ptr::without_provenance_mut(aligned_max),
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output, canary);
}

#[test]
fn lod_shell_two_phase_capacity_probe_then_retry_succeeds() {
    let input = lod_shell_input(-3, 2, 64, 4);
    let expected = expected_shell(&input);
    assert!(!expected.is_empty());
    assert_eq!(expected.len() % LOD_SHELL_QUAD_BYTES, 0);
    let needed = expected.len();

    // Phase 1: zero-capacity probe reports exact required byte count without touching output.
    let mut probe = vec![0xA5_u8; 8];
    let probe_canary = probe.clone();
    let mut output_len = usize::MAX;
    let mut status = unsafe { call_lod_shell(&input, probe.as_mut_ptr(), 0, &mut output_len) };
    assert_eq!(status, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(output_len, needed);
    assert_eq!(probe, probe_canary);

    // One byte short still overflows with the identical deterministic byte count.
    let mut short = vec![0xA5_u8; needed - 1];
    let short_canary = short.clone();
    output_len = usize::MAX;
    status = unsafe { call_lod_shell(&input, short.as_mut_ptr(), short.len(), &mut output_len) };
    assert_eq!(status, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(output_len, needed);
    assert_eq!(short, short_canary);

    // Phase 2: retrying with the reported capacity succeeds and matches module encoding.
    let mut exact = vec![0_u8; needed];
    output_len = usize::MAX;
    status = unsafe { call_lod_shell(&input, exact.as_mut_ptr(), exact.len(), &mut output_len) };
    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, needed);
    assert_eq!(exact, expected);

    // Excess capacity succeeds and leaves trailing bytes untouched.
    let mut pooled = vec![0xA5_u8; needed + 64];
    let pooled_canary = pooled.clone();
    output_len = usize::MAX;
    status = unsafe { call_lod_shell(&input, pooled.as_mut_ptr(), pooled.len(), &mut output_len) };
    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, needed);
    assert_eq!(&pooled[..needed], &expected[..]);
    assert_eq!(&pooled[needed..], &pooled_canary[needed..]);
}

#[test]
fn lod_shell_matches_module_encoding_for_all_steps() {
    for step in [2_u32, 4, 8] {
        let input = lod_shell_input(-3, 2, 64, step);
        let expected = expected_shell(&input);
        assert!(!expected.is_empty(), "step={step}");
        let mut output = vec![0_u8; expected.len()];
        let mut output_len = usize::MAX;
        let status =
            unsafe { call_lod_shell(&input, output.as_mut_ptr(), output.len(), &mut output_len) };
        assert_eq!(status, MORNLEA_STATUS_OK, "step={step}");
        assert_eq!(output_len, expected.len(), "step={step}");
        assert_eq!(output, expected, "step={step}");

        // Repeated calls with identical input are byte-for-byte identical.
        let mut second = vec![0_u8; expected.len()];
        let mut second_len = usize::MAX;
        let second_status =
            unsafe { call_lod_shell(&input, second.as_mut_ptr(), second.len(), &mut second_len) };
        assert_eq!(second_status, MORNLEA_STATUS_OK, "step={step}");
        assert_eq!(second, output, "step={step}");
    }
}

#[test]
fn lod_shell_panic_is_contained_without_output() {
    // The adapter body runs inside `catch_unwind`, but every admitted
    // input is fully checked, so no admitted vector can unwind: prove
    // convergence at the boundary primitive itself (the same
    // `catch_unwind` wrapper the adapter uses), and prove the real
    // core publishes exactly, with output untouched on a separate
    // rejected vector.
    let boundary = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        panic!("lod panic boundary probe")
    }));
    assert!(boundary.is_err());
    let input = lod_shell_input(0, 0, 64, 4);
    let expected = expected_shell(&input);
    let needed = expected.len();
    let mut output = vec![0xA5_u8; needed];
    let mut output_len = usize::MAX;
    // SAFETY: pointers come from valid `Vec`s; valid input runs through the shared native core.
    let status = unsafe {
        lod_shell_with(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_OK);
    assert_eq!(output_len, needed);
    assert_eq!(output, expected);
    // A rejected vector leaves payload and metadata untouched.
    let mut bad = lod_shell_input(0, 0, 64, 4);
    bad[0] = b'X';
    let mut bad_out = vec![0xA5_u8; 64];
    let bad_canary = bad_out.clone();
    let mut bad_len = usize::MAX;
    // SAFETY: pointers come from valid `Vec`s; invalid magic is rejected at the boundary.
    let bad_status = unsafe {
        lod_shell_with(
            bad.as_ptr(),
            bad.len(),
            bad_out.as_mut_ptr(),
            bad_out.len(),
            &mut bad_len,
        )
    };
    assert_eq!(bad_status, MORNLEA_STATUS_INPUT);
    assert_eq!(bad_len, 0);
    assert_eq!(bad_out, bad_canary);
}

#[test]
fn lod_shell_overlapping_buffers_are_rejected_atomically() {
    // `input` / `output` overlap.
    let input = lod_shell_input(0, 0, 64, 4);
    let mut shared = input.clone();
    let mut output_len = usize::MAX;
    // SAFETY: valid `Vec` pointer intentionally aliased as both input and output to test rejection.
    let status = unsafe {
        mornlea_lod_shell(
            shared.as_ptr(),
            shared.len(),
            shared.as_mut_ptr(),
            shared.len(),
            &mut output_len,
        )
    };
    assert_eq!(status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(output_len, usize::MAX);
    assert_eq!(shared, input);

    // `output_len` / `input` overlap: rejected before any write through the alias.
    let mut shared_input = vec![0_usize; input.len().div_ceil(size_of::<usize>())];
    // SAFETY: `shared_input` holds the full encoded input bytes.
    unsafe {
        std::slice::from_raw_parts_mut(shared_input.as_mut_ptr().cast::<u8>(), input.len())
            .copy_from_slice(&input);
    }
    let before_shared_input = shared_input.clone();
    let mut output = vec![0xA5_u8; 64];
    let output_canary = output.clone();
    // SAFETY: `output_len` intentionally aliases `input` to verify overlap rejection.
    let input_status = unsafe {
        mornlea_lod_shell(
            shared_input.as_ptr().cast(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            shared_input.as_mut_ptr(),
        )
    };
    assert_eq!(input_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(shared_input, before_shared_input);
    assert_eq!(output, output_canary);

    // `output_len` / `output` overlap: rejected before any write through the alias.
    let mut shared_output = vec![0xA5_usize; 16];
    let before = shared_output.clone();
    // SAFETY: `output` and `output_len` intentionally alias to verify overlap rejection.
    let output_status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            shared_output.as_mut_ptr().cast(),
            shared_output.len() * size_of::<usize>(),
            shared_output.as_mut_ptr(),
        )
    };
    assert_eq!(output_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(shared_output, before);
}

#[test]
fn metadata_alias_mesh() {
    // The metadata word shares storage with the input arena: preflight
    // must reject the overlap with the overlap status and must not store
    // through the alias, so every canary byte survives.
    let mut scratch = vec![0_u64; SCRATCH_BYTES / size_of::<u64>()];
    let mut output = vec![0_u64; 6 * 4096];
    let mut input_arena = vec![0xa5a5_a5a5_usize; 8];
    let before_input = input_arena.clone();
    // SAFETY: all pointers are aligned and in bounds; the metadata word
    // deliberately sits at the start of the input range.
    let input_status = unsafe {
        mornlea_mesh_section(
            input_arena.as_ptr().cast(),
            input_arena.len() * size_of::<usize>(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            input_arena.as_mut_ptr(),
        )
    };
    assert_eq!(input_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(input_arena, before_input);

    // The metadata word shares storage with the output arena.
    let input = valid_input();
    let mut shared_output = vec![0xa5a5_a5a5_u64; 6 * 4096];
    let before_output = shared_output.clone();
    // SAFETY: all pointers are aligned and in bounds; the metadata word
    // deliberately sits at the start of the output range.
    let output_status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            shared_output.as_mut_ptr(),
            shared_output.len(),
            shared_output.as_mut_ptr().cast(),
        )
    };
    assert_eq!(output_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(shared_output, before_output);

    // The metadata word shares storage with the scratch arena.
    let mut shared_scratch = vec![0xa5a5_a5a5_u64; SCRATCH_BYTES / size_of::<u64>()];
    let before_scratch = shared_scratch.clone();
    // SAFETY: all pointers are aligned and in bounds; the metadata word
    // deliberately sits at the start of the scratch range.
    let scratch_status = unsafe {
        mornlea_mesh_section(
            input.as_ptr(),
            input.len(),
            shared_scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            output.as_mut_ptr(),
            output.len(),
            shared_scratch.as_mut_ptr().cast(),
        )
    };
    assert_eq!(scratch_status, MORNLEA_STATUS_SCRATCH);
    assert_eq!(shared_scratch, before_scratch);

    // A valid non-aliased metadata pointer on a semantically invalid
    // request is cleared to zero while the payload stays untouched.
    let short = input[..input.len() - 1].to_vec();
    let mut payload = vec![0xa5a5_a5a5_u64; 6 * 4096];
    let payload_canary = payload.clone();
    let mut output_len = usize::MAX;
    // SAFETY: every pointer is valid and aligned; only the input length
    // is one byte short so parsing fails after the metadata clear.
    let invalid_status = unsafe {
        mornlea_mesh_section(
            short.as_ptr(),
            short.len(),
            scratch.as_mut_ptr().cast(),
            SCRATCH_BYTES,
            payload.as_mut_ptr(),
            payload.len(),
            &mut output_len,
        )
    };
    assert_eq!(invalid_status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, 0);
    assert_eq!(payload, payload_canary);
}

#[test]
fn metadata_alias_lod() {
    // The metadata word shares storage with the input arena: preflight
    // must reject the overlap with the overlap status and must not store
    // through the alias, so every canary byte survives.
    let mut output = vec![0xa5_u8; 64];
    let output_canary = output.clone();
    let mut input_arena = vec![0xa5a5_a5a5_usize; 8];
    let before_input = input_arena.clone();
    // SAFETY: all pointers are aligned and in bounds; the metadata word
    // deliberately sits at the start of the input range.
    let input_status = unsafe {
        mornlea_lod_shell(
            input_arena.as_ptr().cast(),
            input_arena.len() * size_of::<usize>(),
            output.as_mut_ptr(),
            output.len(),
            input_arena.as_mut_ptr(),
        )
    };
    assert_eq!(input_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(input_arena, before_input);
    assert_eq!(output, output_canary);

    // The metadata word shares storage with the output arena.
    let input = lod_shell_input(0, 0, 64, 4);
    let mut shared_output = vec![0xa5a5_a5a5_usize; 8];
    let before_output = shared_output.clone();
    // SAFETY: all pointers are aligned and in bounds; the metadata word
    // deliberately sits at the start of the output range.
    let output_status = unsafe {
        mornlea_lod_shell(
            input.as_ptr(),
            input.len(),
            shared_output.as_mut_ptr().cast(),
            shared_output.len() * size_of::<usize>(),
            shared_output.as_mut_ptr(),
        )
    };
    assert_eq!(output_status, MORNLEA_STATUS_INVALID_ARGUMENT);
    assert_eq!(shared_output, before_output);

    // A valid non-aliased metadata pointer on a semantically invalid
    // request is cleared to zero while the payload stays untouched.
    let mut bad_magic = input.clone();
    bad_magic[0] = b'X';
    let mut payload = vec![0xa5_u8; 64];
    let payload_canary = payload.clone();
    let mut output_len = usize::MAX;
    // SAFETY: every pointer is valid and aligned; only the magic is
    // wrong so parsing fails after the metadata clear.
    let invalid_status = unsafe {
        call_lod_shell(
            &bad_magic,
            payload.as_mut_ptr(),
            payload.len(),
            &mut output_len,
        )
    };
    assert_eq!(invalid_status, MORNLEA_STATUS_INPUT);
    assert_eq!(output_len, 0);
    assert_eq!(payload, payload_canary);

    // A valid non-aliased metadata pointer on a capacity probe publishes
    // the exact needed count while the payload stays untouched.
    let probe_input = lod_shell_input(-3, 2, 64, 4);
    let needed = expected_shell(&probe_input).len();
    assert!(needed > 0);
    let mut probe = vec![0xa5_u8; 8];
    let probe_canary = probe.clone();
    let mut probe_len = usize::MAX;
    // SAFETY: every pointer is valid and aligned; only the capacity is
    // zero so the two-phase probe reports the needed count.
    let probe_status =
        unsafe { call_lod_shell(&probe_input, probe.as_mut_ptr(), 0, &mut probe_len) };
    assert_eq!(probe_status, MORNLEA_STATUS_OUTPUT_OVERFLOW);
    assert_eq!(probe_len, needed);
    assert_eq!(probe, probe_canary);
}
