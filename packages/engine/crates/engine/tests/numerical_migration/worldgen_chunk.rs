use engine::native::contracts::world::{Materials, WorldgenOp, WorldgenParams};
use engine::native::worldgen::NativeWorldgen;

unsafe extern "C" {
    fn mornlea_worldgen_chunk(
        input: *const u8,
        input_len: usize,
        output: *mut u8,
        output_len: usize,
    ) -> u32;
}

const CHUNK_CELLS: usize = 98304;
const CHUNK_HEADER_BYTES: usize = 566;
const CHUNK_INPUT_BYTES: usize = 574;
const CHUNK_OUTPUT_BYTES: usize = 196608;
const ABI_CANARY: u8 = 0xA5;

fn dummy_materials() -> Materials {
    Materials {
        air: 0,
        stone: 1,
        dirt: 2,
        grass: 3,
        bedrock: 4,
        snow: 5,
        sand: 6,
        clay: 7,
        gravel: 8,
        iron_ore: 9,
        coal_ore: 10,
        oak_log: 11,
        leaves: 12,
        water: 13,
        short_grass: 14,
    }
}

fn dummy_params() -> WorldgenParams {
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i % 256) as u8;
    }
    WorldgenParams::try_new(1, dummy_materials(), perm).unwrap()
}

fn release_abi_params(seed: i64, mutate_perm: bool) -> WorldgenParams {
    let materials = Materials {
        air: 1,
        stone: 2,
        dirt: 3,
        grass: 4,
        bedrock: 5,
        snow: 6,
        sand: 7,
        clay: 8,
        gravel: 9,
        iron_ore: 10,
        coal_ore: 11,
        oak_log: 12,
        leaves: 13,
        water: 14,
        short_grass: 15,
    };
    let mut perm = [0u8; 512];
    for (i, entry) in perm.iter_mut().enumerate() {
        *entry = (i % 256) as u8;
    }
    if mutate_perm {
        perm[1] = 0x20;
    }
    WorldgenParams::try_new(seed, materials, perm).unwrap()
}

fn generate(params: &WorldgenParams, chunk: [i32; 2]) -> Vec<u16> {
    let op = NativeWorldgen;
    let mut dst = vec![0u16; CHUNK_CELLS];
    let written = op.generate_chunk(params, chunk, &mut dst).unwrap();
    assert_eq!(written, CHUNK_CELLS);
    dst
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn dense_digest(cells: &[u16]) -> u64 {
    let mut hash: u64 = FNV_OFFSET_BASIS;
    for cell in cells {
        for byte in cell.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

const DIGEST_SEED0_CHUNK_ORIGIN: u64 = 0x6f67_4aa8_baa4_ea79;
const DIGEST_SEED0_CHUNK_NEG_ONE_TWO: u64 = 0xcfd0_4d93_2a54_cb6b;
const DIGEST_SEED0_EXTREME_LOW: u64 = 0x8d3e_20fa_7599_b5c6;
const DIGEST_SEED0_EXTREME_HIGH: u64 = 0x7f88_06f3_505d_fbce;
const DIGEST_SEED0_MUTATED_PERM: u64 = 0x072b_63b2_bdf3_922b;

#[test]
fn generates_extreme_coordinate_chunk_without_panic() {
    let params = dummy_params();
    let op = NativeWorldgen;
    let mut dst = vec![0u16; 98304];

    let res = op.generate_chunk(&params, [i32::MIN / 16, i32::MIN / 16], &mut dst);
    assert!(res.is_ok());

    let res = op.generate_chunk(
        &params,
        [(i32::MAX - 15) / 16, (i32::MAX - 15) / 16],
        &mut dst,
    );
    assert!(res.is_ok());
}

#[test]
fn chunk_cells_match_release_abi_observations() {
    let cells = generate(&release_abi_params(0, false), [0, 0]);
    for &cell in &cells[..256] {
        assert_eq!(cell, 5, "bottom layer must be entirely bedrock");
    }
    assert_eq!(cells[16467], 2);
    assert_eq!(cells[32768], 4);
    assert_eq!(cells[98303], 1);
    assert_eq!(dense_digest(&cells), DIGEST_SEED0_CHUNK_ORIGIN);
}

#[test]
fn extreme_coordinate_digest_matches_release_abi() {
    for (chunk, want) in [
        ([i32::MIN / 16, i32::MIN / 16], DIGEST_SEED0_EXTREME_LOW),
        (
            [(i32::MAX - 15) / 16, (i32::MAX - 15) / 16],
            DIGEST_SEED0_EXTREME_HIGH,
        ),
    ] {
        let params = release_abi_params(0, false);
        let first = generate(&params, chunk);
        let second = generate(&params, chunk);
        assert_eq!(first, second, "chunk {chunk:?} must be deterministic");
        assert_eq!(dense_digest(&first), want, "chunk {chunk:?}");
    }
}

#[test]
fn chunk_digests_match_release_abi_across_chunks_and_permutation() {
    assert_eq!(
        dense_digest(&generate(&release_abi_params(0, false), [-1, 2])),
        DIGEST_SEED0_CHUNK_NEG_ONE_TWO,
    );
    let mutated = generate(&release_abi_params(0, true), [0, 0]);
    assert_eq!(dense_digest(&mutated), DIGEST_SEED0_MUTATED_PERM);
    assert_ne!(
        dense_digest(&mutated),
        DIGEST_SEED0_CHUNK_ORIGIN,
        "permutation change must alter the generated chunk",
    );
}

fn chunk_abi_input(params: &WorldgenParams, chunk: [i32; 2]) -> Vec<u8> {
    assert_eq!(CHUNK_INPUT_BYTES, CHUNK_HEADER_BYTES + 8);
    let mut bytes = vec![0u8; CHUNK_INPUT_BYTES];
    bytes[0..4].copy_from_slice(b"MGW1");
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&params.seed().to_le_bytes());
    bytes[16..20].copy_from_slice(&(-64i32).to_le_bytes());
    bytes[20..24].copy_from_slice(&320i32.to_le_bytes());
    for (index, id) in params.materials().as_slice().into_iter().enumerate() {
        bytes[24 + index * 2..26 + index * 2].copy_from_slice(&id.to_le_bytes());
    }
    bytes[54..CHUNK_HEADER_BYTES].copy_from_slice(params.perm());
    bytes[CHUNK_HEADER_BYTES..CHUNK_HEADER_BYTES + 4].copy_from_slice(&chunk[0].to_le_bytes());
    bytes[CHUNK_HEADER_BYTES + 4..CHUNK_INPUT_BYTES].copy_from_slice(&chunk[1].to_le_bytes());
    bytes
}

fn abi_bytes_digest(bytes: &[u8]) -> u64 {
    let mut hash: u64 = FNV_OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn abi_bytes_cells(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect()
}

fn call_chunk_abi(input: &[u8], output_len: usize) -> (u32, Vec<u8>) {
    let mut output = vec![ABI_CANARY; output_len];
    let status = unsafe {
        mornlea_worldgen_chunk(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
        )
    };
    (status, output)
}

#[test]
fn worldgen_chunk_abi_bytes() {
    let params = release_abi_params(0, false);
    let input = chunk_abi_input(&params, [0, 0]);
    let (status, output) = call_chunk_abi(&input, CHUNK_OUTPUT_BYTES);
    assert_eq!(status, 0, "seed 0 chunk (0,0) status");
    assert_eq!(
        abi_bytes_digest(&output),
        DIGEST_SEED0_CHUNK_ORIGIN,
        "seed 0 chunk (0,0) full-output digest"
    );
    let expected = generate(&params, [0, 0]);
    let cells = abi_bytes_cells(&output);
    assert_eq!(cells, expected, "seed 0 chunk (0,0) full cell parity");
    for index in (0..8).chain(CHUNK_CELLS / 2..CHUNK_CELLS / 2 + 8) {
        assert_eq!(
            cells[index], expected[index],
            "seed 0 chunk (0,0) cell {index}"
        );
    }

    for (chunk, want) in [
        ([i32::MIN / 16, i32::MIN / 16], DIGEST_SEED0_EXTREME_LOW),
        (
            [(i32::MAX - 15) / 16, (i32::MAX - 15) / 16],
            DIGEST_SEED0_EXTREME_HIGH,
        ),
    ] {
        let input = chunk_abi_input(&release_abi_params(0, false), chunk);
        let (status, output) = call_chunk_abi(&input, CHUNK_OUTPUT_BYTES);
        assert_eq!(status, 0, "extreme chunk {chunk:?} status");
        assert_eq!(
            abi_bytes_digest(&output),
            want,
            "extreme chunk {chunk:?} digest"
        );
    }

    let mutated_input = chunk_abi_input(&release_abi_params(0, true), [0, 0]);
    let (status, mutated) = call_chunk_abi(&mutated_input, CHUNK_OUTPUT_BYTES);
    assert_eq!(status, 0, "mutated permutation status");
    assert_eq!(
        abi_bytes_digest(&mutated),
        DIGEST_SEED0_MUTATED_PERM,
        "mutated permutation digest"
    );
    assert_ne!(
        mutated, output,
        "permutation change must alter the ABI output"
    );

    let short_before = vec![ABI_CANARY; CHUNK_OUTPUT_BYTES - 1];
    let (status, short) = call_chunk_abi(&input, CHUNK_OUTPUT_BYTES - 1);
    assert_eq!(status, 7, "short output status");
    assert_eq!(
        short, short_before,
        "short output keeps the destination canary"
    );
}
