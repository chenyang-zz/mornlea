use engine::native::contracts::KernelError;
use engine::native::contracts::world::{
    SpeciesTreeBlocks, SpeciesTreeRequest, TreeBlock, TreeBlocks, TreeOp, TreeRequest, TreeSpecies,
};
use engine::native::tree::NativeTree;

fn tree_at(seed: i64, x: i32, y: i32, z: i32) -> Result<TreeBlocks, KernelError> {
    NativeTree.tree_blocks(&TreeRequest {
        seed,
        root: [x, y, z],
    })
}

fn offsets(blocks: &TreeBlocks) -> Vec<[i8; 3]> {
    blocks
        .records()
        .iter()
        .map(|record| record.offset)
        .collect()
}

#[test]
fn tree_order_and_edges() {
    for y in [-64, 311] {
        let blocks = tree_at(0, 3, y, 5).expect("edge root must be admitted");
        assert!(!blocks.records().is_empty());
    }
    for y in [-65, 312] {
        assert_eq!(tree_at(0, 3, y, 5), Err(KernelError::InvalidInput));
    }
}

#[test]
fn root_x_z_edges() {
    for edge in [i32::MIN + 2, i32::MAX - 2] {
        let by_x = tree_at(0, edge, 64, 5).expect("representable x neighborhood");
        assert!(!by_x.records().is_empty());
        let by_z = tree_at(0, 5, 64, edge).expect("representable z neighborhood");
        assert!(!by_z.records().is_empty());
    }
    for beyond in [i32::MIN + 1, i32::MAX - 1] {
        assert_eq!(tree_at(0, beyond, 64, 5), Err(KernelError::InvalidInput));
        assert_eq!(tree_at(0, 5, 64, beyond), Err(KernelError::InvalidInput));
    }
}

#[test]
fn ordered_records_match_dy_dz_dx() {
    let blocks = tree_at(0, 3, -64, 5).unwrap();
    let records = blocks.records();
    for pair in records.windows(2) {
        let first = pair[0].offset;
        let second = pair[1].offset;
        assert!(
            (first[1], first[2], first[0]) < (second[1], second[2], second[0]),
            "records must be strictly increasing in (dy, dz, dx)"
        );
    }
    for record in records {
        let [dx, dy, dz] = record.offset;
        assert!((-2..=2).contains(&dx), "dx outside the fringe: {dx}");
        assert!((-2..=2).contains(&dz), "dz outside the fringe: {dz}");
        assert!(
            (0..=8).contains(&dy),
            "dy outside trunk and crown span: {dy}"
        );
        assert!(
            matches!(record.block, 0 | 17 | 19),
            "unexpected block id {}",
            record.block
        );
    }
}

#[test]
fn seed_selects_geometry() {
    let height_five = tree_at(0, 0, 0, 0).unwrap();
    let height_six = tree_at(1, 0, 0, 0).unwrap();
    let height_seven = tree_at(12, 0, 0, 0).unwrap();
    for (label, blocks, want_logs) in [
        ("height five", &height_five, 5usize),
        ("height six", &height_six, 6),
        ("height seven", &height_seven, 7),
    ] {
        let logs = blocks
            .records()
            .iter()
            .filter(|record| record.block == 17)
            .count();
        assert_eq!(logs, want_logs, "{label} trunk log count");
    }
    for (a, b) in [(&height_five, &height_six), (&height_six, &height_seven)] {
        assert_ne!(a.records().len(), b.records().len());
        assert_ne!(offsets(a), offsets(b));
    }

    let plain_crown = &height_six;
    let fluffy_crown = tree_at(3, 0, 0, 0).unwrap();
    let fluffy_logs = fluffy_crown
        .records()
        .iter()
        .filter(|record| record.block == 17)
        .count();
    assert_eq!(fluffy_logs, 6);
    assert_ne!(plain_crown.records().len(), fluffy_crown.records().len());
    assert_ne!(offsets(plain_crown), offsets(&fluffy_crown));
}

#[test]
fn record_count_bounded() {
    for seed in 0..32i64 {
        for (x, y, z) in [
            (0, 0, 0),
            (3, -64, 5),
            (-7, 311, -13),
            (i32::MIN + 2, 64, i32::MIN + 2),
            (i32::MAX - 2, 64, i32::MAX - 2),
        ] {
            let blocks = tree_at(seed, x, y, z).unwrap();
            let count = blocks.records().len();
            assert!(
                (1..=128).contains(&count),
                "seed {seed} at ({x}, {y}, {z}) produced {count} records"
            );
        }
    }
}

#[test]
fn from_parts_rejects_oversize_len() {
    let records = [TreeBlock {
        offset: [0; 3],
        block: 0,
    }; 128];
    assert_eq!(
        TreeBlocks::from_parts(records, 129),
        Err(KernelError::InvalidInput)
    );
    let species_records = [TreeBlock {
        offset: [0; 3],
        block: 0,
    }; 256];
    assert_eq!(
        SpeciesTreeBlocks::from_parts(species_records, 257),
        Err(KernelError::InvalidInput)
    );
}

#[test]
fn species_tree_blocks_validates_bounds_and_materials() {
    let base = SpeciesTreeRequest {
        seed: 42,
        root: [0, 64, 0],
        species: TreeSpecies::Jungle,
        log_block: 101,
        leaves_block: 201,
    };
    for y in [-64, 305] {
        let mut req = base;
        req.root[1] = y;
        let blocks = NativeTree
            .species_tree_blocks(&req)
            .expect("edge Y admitted");
        for record in blocks.records() {
            let wy = y + i32::from(record.offset[1]);
            assert!((-64..320).contains(&wy), "block y={wy} out of world");
        }
    }
    for y in [-65, 306] {
        let mut req = base;
        req.root[1] = y;
        assert_eq!(
            NativeTree.species_tree_blocks(&req),
            Err(KernelError::InvalidInput)
        );
    }
    for edge in [i32::MIN + 4, i32::MAX - 4] {
        let mut req_x = base;
        req_x.root[0] = edge;
        assert!(NativeTree.species_tree_blocks(&req_x).is_ok());
        let mut req_z = base;
        req_z.root[2] = edge;
        assert!(NativeTree.species_tree_blocks(&req_z).is_ok());
    }
    for beyond in [i32::MIN + 3, i32::MAX - 3] {
        let mut req_x = base;
        req_x.root[0] = beyond;
        assert_eq!(
            NativeTree.species_tree_blocks(&req_x),
            Err(KernelError::InvalidInput)
        );
        let mut req_z = base;
        req_z.root[2] = beyond;
        assert_eq!(
            NativeTree.species_tree_blocks(&req_z),
            Err(KernelError::InvalidInput)
        );
    }
    for (log, leaves) in [(0, 201), (101, 0), (0, 0), (101, 101)] {
        let mut req = base;
        req.log_block = log;
        req.leaves_block = leaves;
        assert_eq!(
            NativeTree.species_tree_blocks(&req),
            Err(KernelError::InvalidInput)
        );
    }
}

#[test]
fn species_tree_blocks_generates_distinct_bounded_geometries_for_all_five_species() {
    let all_species = [
        TreeSpecies::Oak,
        TreeSpecies::Birch,
        TreeSpecies::Spruce,
        TreeSpecies::Jungle,
        TreeSpecies::Acacia,
    ];
    let mut footprints = Vec::new();
    for (idx, species) in all_species.into_iter().enumerate() {
        let log_block = 300 + idx as u16;
        let leaves_block = 400 + idx as u16;
        let req = SpeciesTreeRequest {
            seed: 17,
            root: [5, 70, -9],
            species,
            log_block,
            leaves_block,
        };
        let first = NativeTree
            .species_tree_blocks(&req)
            .expect("valid species tree");
        let second = NativeTree.species_tree_blocks(&req).expect("deterministic");
        assert_eq!(first, second);
        let records = first.records();
        assert!(!records.is_empty() && records.len() <= 256);
        assert_eq!(records[0].offset, [0, 0, 0]);
        assert_eq!(records[0].block, log_block);
        for pair in records.windows(2) {
            let a = pair[0].offset;
            let b = pair[1].offset;
            assert!(
                (a[1], a[2], a[0]) < (b[1], b[2], b[0]),
                "{species:?} records must be ordered in (dy, dz, dx)"
            );
        }
        let mut logs = 0usize;
        let mut leaves = 0usize;
        let mut shape = Vec::with_capacity(records.len());
        for record in records {
            let [dx, dy, dz] = record.offset;
            assert!((-4..=4).contains(&dx), "{species:?} dx out of bounds: {dx}");
            assert!((-4..=4).contains(&dz), "{species:?} dz out of bounds: {dz}");
            assert!((0..=14).contains(&dy), "{species:?} dy out of bounds: {dy}");
            let is_log = record.block == log_block;
            let is_leaves = record.block == leaves_block;
            assert!(
                is_log || is_leaves,
                "{species:?} emitted foreign block {}",
                record.block
            );
            logs += usize::from(is_log);
            leaves += usize::from(is_leaves);
            shape.push((record.offset, is_log));
        }
        assert!(
            logs >= 5 && leaves >= 15,
            "{species:?} logs={logs} leaves={leaves}"
        );
        if species == TreeSpecies::Acacia {
            assert!(
                records
                    .iter()
                    .any(|r| r.block == log_block && (r.offset[0] != 0 || r.offset[2] != 0)),
                "Acacia must lean diagonally off the root column"
            );
        }
        footprints.push((species, shape));
    }
    for i in 0..footprints.len() {
        for j in (i + 1)..footprints.len() {
            assert_ne!(
                footprints[i].1, footprints[j].1,
                "{:?} and {:?} must have distinct geometries",
                footprints[i].0, footprints[j].0
            );
        }
    }
}
