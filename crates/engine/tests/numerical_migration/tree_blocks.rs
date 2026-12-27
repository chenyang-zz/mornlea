use engine::native::contracts::world::{TreeBlock, TreeOp, TreeRequest};
use engine::native::tree::NativeTree;

fn frozen(tuples: &[(i8, i8, i8, u16)]) -> Vec<TreeBlock> {
    tuples
        .iter()
        .map(|&(dx, dy, dz, block)| TreeBlock {
            offset: [dx, dy, dz],
            block,
        })
        .collect()
}

fn records_at(seed: i64, x: i32, y: i32, z: i32) -> Vec<TreeBlock> {
    NativeTree
        .tree_blocks(&TreeRequest {
            seed,
            root: [x, y, z],
        })
        .unwrap()
        .records()
        .to_vec()
}

#[test]
fn trunk_height_five_ordered_records() {
    let want: [(i8, i8, i8, u16); 58] = [
        (0, 0, 0, 17),
        (0, 1, 0, 17),
        (-1, 2, -2, 19),
        (0, 2, -2, 19),
        (1, 2, -2, 19),
        (-2, 2, -1, 19),
        (-1, 2, -1, 19),
        (0, 2, -1, 19),
        (1, 2, -1, 19),
        (2, 2, -1, 19),
        (-2, 2, 0, 19),
        (-1, 2, 0, 19),
        (0, 2, 0, 17),
        (1, 2, 0, 19),
        (2, 2, 0, 19),
        (-2, 2, 1, 19),
        (-1, 2, 1, 19),
        (0, 2, 1, 19),
        (1, 2, 1, 19),
        (2, 2, 1, 19),
        (-1, 2, 2, 19),
        (0, 2, 2, 19),
        (1, 2, 2, 19),
        (-1, 3, -2, 19),
        (0, 3, -2, 19),
        (1, 3, -2, 19),
        (-2, 3, -1, 19),
        (-1, 3, -1, 19),
        (0, 3, -1, 19),
        (1, 3, -1, 19),
        (2, 3, -1, 19),
        (-2, 3, 0, 19),
        (-1, 3, 0, 19),
        (0, 3, 0, 17),
        (1, 3, 0, 19),
        (2, 3, 0, 19),
        (-2, 3, 1, 19),
        (-1, 3, 1, 19),
        (0, 3, 1, 19),
        (1, 3, 1, 19),
        (2, 3, 1, 19),
        (-1, 3, 2, 19),
        (0, 3, 2, 19),
        (1, 3, 2, 19),
        (-1, 4, -1, 19),
        (0, 4, -1, 19),
        (1, 4, -1, 19),
        (-1, 4, 0, 19),
        (0, 4, 0, 17),
        (1, 4, 0, 19),
        (-1, 4, 1, 19),
        (0, 4, 1, 19),
        (1, 4, 1, 19),
        (0, 5, -1, 19),
        (-1, 5, 0, 19),
        (0, 5, 0, 19),
        (1, 5, 0, 19),
        (0, 5, 1, 19),
    ];
    assert_eq!(records_at(0, 0, 0, 0), frozen(&want));
}

#[test]
fn trunk_height_six_ordered_records() {
    let want: [(i8, i8, i8, u16); 59] = [
        (0, 0, 0, 17),
        (0, 1, 0, 17),
        (0, 2, 0, 17),
        (-1, 3, -2, 19),
        (0, 3, -2, 19),
        (1, 3, -2, 19),
        (-2, 3, -1, 19),
        (-1, 3, -1, 19),
        (0, 3, -1, 19),
        (1, 3, -1, 19),
        (2, 3, -1, 19),
        (-2, 3, 0, 19),
        (-1, 3, 0, 19),
        (0, 3, 0, 17),
        (1, 3, 0, 19),
        (2, 3, 0, 19),
        (-2, 3, 1, 19),
        (-1, 3, 1, 19),
        (0, 3, 1, 19),
        (1, 3, 1, 19),
        (2, 3, 1, 19),
        (-1, 3, 2, 19),
        (0, 3, 2, 19),
        (1, 3, 2, 19),
        (-1, 4, -2, 19),
        (0, 4, -2, 19),
        (1, 4, -2, 19),
        (-2, 4, -1, 19),
        (-1, 4, -1, 19),
        (0, 4, -1, 19),
        (1, 4, -1, 19),
        (2, 4, -1, 19),
        (-2, 4, 0, 19),
        (-1, 4, 0, 19),
        (0, 4, 0, 17),
        (1, 4, 0, 19),
        (2, 4, 0, 19),
        (-2, 4, 1, 19),
        (-1, 4, 1, 19),
        (0, 4, 1, 19),
        (1, 4, 1, 19),
        (2, 4, 1, 19),
        (-1, 4, 2, 19),
        (0, 4, 2, 19),
        (1, 4, 2, 19),
        (-1, 5, -1, 19),
        (0, 5, -1, 19),
        (1, 5, -1, 19),
        (-1, 5, 0, 19),
        (0, 5, 0, 17),
        (1, 5, 0, 19),
        (-1, 5, 1, 19),
        (0, 5, 1, 19),
        (1, 5, 1, 19),
        (0, 6, -1, 19),
        (-1, 6, 0, 19),
        (0, 6, 0, 19),
        (1, 6, 0, 19),
        (0, 6, 1, 19),
    ];
    assert_eq!(records_at(1, 0, 0, 0), frozen(&want));
}

#[test]
fn trunk_height_seven_ordered_records() {
    let want: [(i8, i8, i8, u16); 60] = [
        (0, 0, 0, 17),
        (0, 1, 0, 17),
        (0, 2, 0, 17),
        (0, 3, 0, 17),
        (-1, 4, -2, 19),
        (0, 4, -2, 19),
        (1, 4, -2, 19),
        (-2, 4, -1, 19),
        (-1, 4, -1, 19),
        (0, 4, -1, 19),
        (1, 4, -1, 19),
        (2, 4, -1, 19),
        (-2, 4, 0, 19),
        (-1, 4, 0, 19),
        (0, 4, 0, 17),
        (1, 4, 0, 19),
        (2, 4, 0, 19),
        (-2, 4, 1, 19),
        (-1, 4, 1, 19),
        (0, 4, 1, 19),
        (1, 4, 1, 19),
        (2, 4, 1, 19),
        (-1, 4, 2, 19),
        (0, 4, 2, 19),
        (1, 4, 2, 19),
        (-1, 5, -2, 19),
        (0, 5, -2, 19),
        (1, 5, -2, 19),
        (-2, 5, -1, 19),
        (-1, 5, -1, 19),
        (0, 5, -1, 19),
        (1, 5, -1, 19),
        (2, 5, -1, 19),
        (-2, 5, 0, 19),
        (-1, 5, 0, 19),
        (0, 5, 0, 17),
        (1, 5, 0, 19),
        (2, 5, 0, 19),
        (-2, 5, 1, 19),
        (-1, 5, 1, 19),
        (0, 5, 1, 19),
        (1, 5, 1, 19),
        (2, 5, 1, 19),
        (-1, 5, 2, 19),
        (0, 5, 2, 19),
        (1, 5, 2, 19),
        (-1, 6, -1, 19),
        (0, 6, -1, 19),
        (1, 6, -1, 19),
        (-1, 6, 0, 19),
        (0, 6, 0, 17),
        (1, 6, 0, 19),
        (-1, 6, 1, 19),
        (0, 6, 1, 19),
        (1, 6, 1, 19),
        (0, 7, -1, 19),
        (-1, 7, 0, 19),
        (0, 7, 0, 19),
        (1, 7, 0, 19),
        (0, 7, 1, 19),
    ];
    assert_eq!(records_at(12, 0, 0, 0), frozen(&want));
}

#[test]
fn fluffy_crown_ordered_records() {
    let want: [(i8, i8, i8, u16); 64] = [
        (0, 0, 0, 17),
        (0, 1, 0, 17),
        (0, 2, 0, 17),
        (-1, 3, -2, 19),
        (0, 3, -2, 19),
        (1, 3, -2, 19),
        (-2, 3, -1, 19),
        (-1, 3, -1, 19),
        (0, 3, -1, 19),
        (1, 3, -1, 19),
        (2, 3, -1, 19),
        (-2, 3, 0, 19),
        (-1, 3, 0, 19),
        (0, 3, 0, 17),
        (1, 3, 0, 19),
        (2, 3, 0, 19),
        (-2, 3, 1, 19),
        (-1, 3, 1, 19),
        (0, 3, 1, 19),
        (1, 3, 1, 19),
        (2, 3, 1, 19),
        (-1, 3, 2, 19),
        (0, 3, 2, 19),
        (1, 3, 2, 19),
        (-1, 4, -2, 19),
        (0, 4, -2, 19),
        (1, 4, -2, 19),
        (-2, 4, -1, 19),
        (-1, 4, -1, 19),
        (0, 4, -1, 19),
        (1, 4, -1, 19),
        (2, 4, -1, 19),
        (-2, 4, 0, 19),
        (-1, 4, 0, 19),
        (0, 4, 0, 17),
        (1, 4, 0, 19),
        (2, 4, 0, 19),
        (-2, 4, 1, 19),
        (-1, 4, 1, 19),
        (0, 4, 1, 19),
        (1, 4, 1, 19),
        (2, 4, 1, 19),
        (-1, 4, 2, 19),
        (0, 4, 2, 19),
        (1, 4, 2, 19),
        (-1, 5, -1, 19),
        (0, 5, -1, 19),
        (1, 5, -1, 19),
        (-1, 5, 0, 19),
        (0, 5, 0, 17),
        (1, 5, 0, 19),
        (-1, 5, 1, 19),
        (0, 5, 1, 19),
        (1, 5, 1, 19),
        (0, 6, -1, 19),
        (-1, 6, 0, 19),
        (0, 6, 0, 19),
        (1, 6, 0, 19),
        (0, 6, 1, 19),
        (0, 7, -1, 19),
        (-1, 7, 0, 19),
        (0, 7, 0, 19),
        (1, 7, 0, 19),
        (0, 7, 1, 19),
    ];
    assert_eq!(records_at(3, 0, 0, 0), frozen(&want));
}

#[test]
fn ordered_records_are_deterministic() {
    let first = records_at(12, 0, 0, 0);
    let second = records_at(12, 0, 0, 0);
    assert_eq!(first, second);
}

#[test]
fn different_seed_changes_ordered_records() {
    assert_ne!(records_at(0, 0, 0, 0), records_at(1, 0, 0, 0));
    assert_ne!(records_at(1, 0, 0, 0), records_at(3, 0, 0, 0));
}

unsafe extern "C" {
    fn mornlea_tree_blocks(
        input: *const u8,
        input_len: usize,
        output: *mut u8,
        output_len: usize,
    ) -> u32;
}

const ABI_CANARY: u8 = 0xA5;

const TREE_STATUS_OK: u32 = 0;
const TREE_STATUS_OUTPUT_OVERFLOW: u32 = 7;

fn tree_abi_input(seed: i64, x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut bytes = vec![0u8; 28];
    bytes[0..4].copy_from_slice(b"MTB1");
    bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&seed.to_le_bytes());
    bytes[16..20].copy_from_slice(&x.to_le_bytes());
    bytes[20..24].copy_from_slice(&y.to_le_bytes());
    bytes[24..28].copy_from_slice(&z.to_le_bytes());
    bytes
}

fn tree_encoded(records: &[TreeBlock]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + records.len() * 8);
    bytes.extend_from_slice(&u32::try_from(records.len()).unwrap().to_le_bytes());
    for record in records {
        bytes.push(record.offset[0] as u8);
        bytes.push(record.offset[1] as u8);
        bytes.push(record.offset[2] as u8);
        bytes.push(0);
        bytes.extend_from_slice(&record.block.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 2]);
    }
    bytes
}

fn call_tree_abi(input: &[u8], output_len: usize) -> (u32, Vec<u8>) {
    let mut output = vec![ABI_CANARY; output_len];
    let status = unsafe {
        mornlea_tree_blocks(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
        )
    };
    (status, output)
}

#[test]
fn tree_blocks_abi_order() {
    let input = tree_abi_input(0, 3, -64, 5);
    let expected = tree_encoded(&records_at(0, 3, -64, 5));
    let count = u32::from_le_bytes(expected[0..4].try_into().unwrap()) as usize;
    let needed = 4usize.checked_add(count.checked_mul(8).unwrap()).unwrap();
    assert_eq!(needed, expected.len(), "needed matches the encoded bytes");
    let (status, output) = call_tree_abi(&input, needed);
    assert_eq!(status, TREE_STATUS_OK, "seed 0 at (3,-64,5) status");
    assert_eq!(output, expected, "seed 0 at (3,-64,5) full output bytes");

    let high_input = tree_abi_input(1, -7, 311, -13);
    let high_expected = tree_encoded(&records_at(1, -7, 311, -13));
    let (status, high_output) = call_tree_abi(&high_input, high_expected.len());
    assert_eq!(status, TREE_STATUS_OK, "seed 1 at (-7,311,-13) status");
    assert_eq!(
        high_output, high_expected,
        "seed 1 at (-7,311,-13) full output bytes"
    );

    let short_before = vec![ABI_CANARY; needed - 1];
    let (status, short) = call_tree_abi(&input, needed - 1);
    assert_eq!(status, TREE_STATUS_OUTPUT_OVERFLOW, "short output status");
    assert_eq!(short, short_before, "short output keeps the canary");

    let (status, large) = call_tree_abi(&input, needed + 16);
    assert_eq!(status, TREE_STATUS_OK, "larger destination status");
    assert_eq!(
        large[..needed],
        expected[..],
        "larger destination prefix bytes"
    );
    assert_eq!(
        large[needed..],
        vec![ABI_CANARY; 16],
        "larger destination suffix untouched"
    );
}
