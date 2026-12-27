use super::*;

/// Builds a request with root Y in the middle of the world height range.
fn request(seed: i64, x: i32, z: i32) -> TreeBlocksRequest {
    TreeBlocksRequest { seed, x, y: 64, z }
}

/// Counts oak-log records in the root column, which equals trunk height (no branches).
fn trunk_height(records: &[TreeBlock]) -> i32 {
    records
        .iter()
        .filter(|record| record.dx == 0 && record.dz == 0 && record.block == TREE_BLOCKS_OAK_LOG)
        .count() as i32
}

/// Counts leaf records on layer `dy` matching `keep(dx, dz)`.
fn leaves_matching(records: &[TreeBlock], dy: i32, keep: impl Fn(i32, i32) -> bool) -> usize {
    records
        .iter()
        .filter(|record| {
            i32::from(record.dy) == dy
                && record.block == TREE_BLOCKS_LEAVES
                && keep(i32::from(record.dx), i32::from(record.dz))
        })
        .count()
}

#[test]
fn geometry_is_deterministic_and_bounded() {
    let mut fluffy_seen = false;
    let mut standard_seen = false;
    for seed in [1i64, 42, -7, 20_260_909] {
        for (x, z) in [
            (0i32, 0i32),
            (-137, 902),
            (15, -16),
            (1_000_003, -2_000_004),
        ] {
            let first = tree_blocks(&request(seed, x, z)).expect("合法请求必须成功");
            let second = tree_blocks(&request(seed, x, z)).expect("合法请求必须成功");
            assert_eq!(first, second, "同输入必须逐记录一致");

            assert!(first.len() <= TREE_BLOCKS_MAX_RECORDS);
            // The root cell is always the first record and is the trunk base.
            assert_eq!(
                (first[0].dx, first[0].dy, first[0].dz, first[0].block),
                (0, 0, 0, TREE_BLOCKS_OAK_LOG)
            );
            let height = trunk_height(&first);
            assert!((5..=7).contains(&height), "树高 {height} 超出 5..7");
            for record in &first {
                assert!(
                    record.dx.abs() <= 2 && record.dz.abs() <= 2,
                    "水平半径超出 2"
                );
                assert!((0..=height + 1).contains(&i32::from(record.dy)), "dy 越界");
                assert!(
                    record.block == TREE_BLOCKS_OAK_LOG || record.block == TREE_BLOCKS_LEAVES,
                    "几何只允许原木与树叶"
                );
                if record.block == TREE_BLOCKS_OAK_LOG {
                    // No branches: logs only appear in the root column.
                    assert_eq!((record.dx, record.dz), (0, 0), "原木偏离根列");
                }
            }
            if first
                .iter()
                .any(|record| i32::from(record.dy) == height + 1)
            {
                fluffy_seen = true;
            } else {
                standard_seen = true;
            }
        }
    }
    assert!(fluffy_seen && standard_seen, "样本必须覆盖蓬松与标准两档");
}

#[test]
fn geometry_reuses_normal_crown_tiers() {
    let mut fluffy_checked = false;
    let mut standard_checked = false;
    for seed in 0..64i64 {
        let records = tree_blocks(&request(seed, 8, -8)).expect("合法请求必须成功");
        let height = trunk_height(&records);
        let fluffy = records
            .iter()
            .any(|record| i32::from(record.dy) == height + 1);
        if fluffy && fluffy_checked || !fluffy && standard_checked {
            continue;
        }
        // Lower two canopy tiers: corner-clipped 5x5 (21 cells) minus center trunk = 20 leaves.
        for dy in [height - 3, height - 2] {
            assert_eq!(
                leaves_matching(&records, dy, |dx, dz| !(dx.abs() == 2 && dz.abs() == 2)),
                20,
                "层 dy={dy} 不是去角 5×5"
            );
        }
        // Upper tier: 3x3 minus center trunk = 8 leaves.
        assert_eq!(
            leaves_matching(&records, height - 1, |dx, dz| dx.abs() <= 1
                && dz.abs() <= 1),
            8,
            "顶下层不是 3×3"
        );
        // Crown top: 5-cell plus shape.
        assert_eq!(
            leaves_matching(&records, height, |dx, dz| dx.abs() + dz.abs() <= 1),
            5,
            "顶层不是十字"
        );
        // Fluffy variant adds one extra plus layer above the top; standard omits it.
        assert_eq!(
            leaves_matching(&records, height + 1, |dx, dz| dx.abs() + dz.abs() <= 1),
            if fluffy { 5 } else { 0 },
            "蓬松层不符"
        );
        // Total records = trunk + two clipped 5x5s + 3x3 + plus + optional fluffy plus.
        let expected = height as usize + 20 + 20 + 8 + 5 + if fluffy { 5 } else { 0 };
        assert_eq!(records.len(), expected, "记录条数与普通档层形不符");
        if fluffy {
            fluffy_checked = true;
        } else {
            standard_checked = true;
        }
        if fluffy_checked && standard_checked {
            return;
        }
    }
    panic!("样本未覆盖蓬松与标准两档");
}

#[test]
fn geometry_is_independent_of_worldgen_and_short_grass_salts() {
    // Independent frozen salt decouples runtime growth from worldgen placement.
    assert_ne!(TREE_BLOCKS_SALT, OAK_TREE_SALT);
    assert_ne!(TREE_BLOCKS_SALT, SHORT_GRASS_GENERATION_SALT);
    // The same coordinates hash differently under runtime vs. worldgen salts.
    assert_ne!(
        ore_hash(42, 3, 64, -5, TREE_BLOCKS_SALT),
        ore_hash(42, 3, 64, -5, OAK_TREE_SALT)
    );
}

#[test]
fn parse_rejects_bad_input() {
    let valid = {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"MTB1");
        bytes.extend_from_slice(&TREE_BLOCKS_LAYOUT.to_le_bytes());
        bytes.extend_from_slice(&42i64.to_le_bytes());
        bytes.extend_from_slice(&7i32.to_le_bytes());
        bytes.extend_from_slice(&64i32.to_le_bytes());
        bytes.extend_from_slice(&(-9i32).to_le_bytes());
        bytes
    };
    assert_eq!(valid.len(), TREE_BLOCKS_INPUT_BYTES);
    let parsed = parse_tree_blocks_input(&valid).expect("合法输入必须解析成功");
    assert_eq!((parsed.seed, parsed.x, parsed.y, parsed.z), (42, 7, 64, -9));

    let bad_magic = {
        let mut bytes = valid.clone();
        bytes[0] = b'X';
        bytes
    };
    let bad_layout = {
        let mut bytes = valid.clone();
        bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
        bytes
    };
    let mut too_short = valid.clone();
    too_short.pop();
    let mut too_long = valid.clone();
    too_long.push(0);
    // Out-of-bounds roots: below `WORLD_MIN_Y` or too high to fit a normal oak.
    let below_world = {
        let mut bytes = valid.clone();
        bytes[20..24].copy_from_slice(&(WORLD_MIN_Y - 1).to_le_bytes());
        bytes
    };
    let above_world = {
        let mut bytes = valid.clone();
        bytes[20..24].copy_from_slice(&(WORLD_MAX_Y - 8).to_le_bytes());
        bytes
    };
    // Horizontal neighborhood overflows `i32` at `root +/- 2`.
    let x_at_max = {
        let mut bytes = valid.clone();
        bytes[16..20].copy_from_slice(&i32::MAX.to_le_bytes());
        bytes
    };
    let z_at_min = {
        let mut bytes = valid.clone();
        bytes[24..28].copy_from_slice(&i32::MIN.to_le_bytes());
        bytes
    };
    for (name, bytes) in [
        ("magic", &bad_magic),
        ("layout", &bad_layout),
        ("too_short", &too_short),
        ("too_long", &too_long),
        ("below_world", &below_world),
        ("above_world", &above_world),
        ("x_at_max", &x_at_max),
        ("z_at_min", &z_at_min),
    ] {
        assert!(
            parse_tree_blocks_input(bytes).is_none(),
            "{name} 必须被拒绝"
        );
    }
    // Extreme roots whose `+/-2` neighborhood stays inside `i32` must be accepted.
    let mut edge = valid.clone();
    edge[16..20].copy_from_slice(&(i32::MAX - 2).to_le_bytes());
    edge[24..28].copy_from_slice(&(i32::MIN + 2).to_le_bytes());
    parse_tree_blocks_input(&edge).expect("i32 边界内 2 格的根坐标必须被接受");
    // Highest legal root Y: tallest normal oak (height 7) stays below `WORLD_MAX_Y`.
    let mut highest = valid.clone();
    highest[20..24].copy_from_slice(&(WORLD_MAX_Y - 9).to_le_bytes());
    let parsed = parse_tree_blocks_input(&highest).expect("最高合法根坐标必须被接受");
    let records = tree_blocks(&parsed).expect("最高合法根坐标必须能放下");
    let top = records
        .iter()
        .map(|record| parsed.y + i32::from(record.dy))
        .max()
        .expect("几何非空");
    assert!(top < WORLD_MAX_Y, "几何越出世界上界: {top}");
}

#[test]
fn encode_writes_count_and_fixed_records() {
    let records = vec![
        TreeBlock {
            dx: 0,
            dy: 0,
            dz: 0,
            block: TREE_BLOCKS_OAK_LOG,
        },
        TreeBlock {
            dx: -2,
            dy: 3,
            dz: 2,
            block: TREE_BLOCKS_LEAVES,
        },
    ];
    let mut out = vec![0xAAu8; TREE_BLOCKS_COUNT_BYTES + records.len() * TREE_BLOCKS_RECORD_BYTES];
    encode_tree_blocks(&records, &mut out);
    assert_eq!(&out[0..4], &2u32.to_le_bytes());
    assert_eq!(&out[4..12], &[0, 0, 0, 0, 17, 0, 0, 0]);
    assert_eq!(&out[12..20], &[0xFE, 3, 2, 0, 19, 0, 0, 0]);
}

#[test]
fn runtime_block_ids_match_go_core() {
    // Protocol-stable runtime block IDs: air = 0, oak_log = 17, leaves = 19.
    assert_eq!(Materials::RUNTIME_TREE.air, 0);
    assert_eq!(TREE_BLOCKS_OAK_LOG, 17);
    assert_eq!(TREE_BLOCKS_LEAVES, 19);
}

#[test]
fn visit_tree_blocks_matches_legacy_tree_blocks_and_handles_refusal() {
    for seed in [1i64, 42, -7, 20_260_909] {
        for (x, z) in [(0i32, 0i32), (-137, 902), (15, -16)] {
            let req = request(seed, x, z);
            let expected = tree_blocks(&req).expect("valid request succeeds");
            let mut collected = Vec::with_capacity(TREE_BLOCKS_MAX_RECORDS);
            let count = visit_tree_blocks(&req, |record| {
                collected.push(record);
                true
            });
            assert_eq!(count, Some(expected.len()));
            assert_eq!(collected, expected);

            let mut early_stopped = Vec::new();
            let mut emit_count = 0;
            let stopped_res = visit_tree_blocks(&req, |record| {
                early_stopped.push(record);
                emit_count += 1;
                emit_count < 2
            });
            assert_eq!(stopped_res, None);
            assert_eq!(early_stopped.len(), 2);
        }
    }
}
