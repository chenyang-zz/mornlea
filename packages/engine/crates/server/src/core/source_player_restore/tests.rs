use super::*;
use crate::core::contracts::MAX_PLAYERS;
#[test]
fn bed_rounding_checks_half_away_edges_and_drops_invalid_records() {
    for (input, expected) in [
        (-1.5, -2),
        (-0.5, -1),
        (-0.49, 0),
        (0.49, 0),
        (0.5, 1),
        (1.5, 2),
        (-2147483648., i32::MIN),
        (2147483520., 2147483520),
    ] {
        assert_eq!(round_block(input), Some(expected));
    }
    for input in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        2147483648.,
        -2147483904.,
    ] {
        assert_eq!(round_block(input), None);
    }
    let mut save = storage::PlayerSave {
        player_id: storage::PlayerId::from_bytes([1; 16]),
        revision: 1,
        display_name: "Ada".into(),
        current: storage::PlayerLocation {
            dimension: 0,
            position: [0., 64., 0.],
        },
        yaw: 0.,
        pitch: 0.,
        safe: None,
        inventory: Default::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: true,
        respawn_position: [0.5, -0.5, 1.5],
        respawn_dimension: 1,
        armor: Default::default(),
    };
    assert_eq!(
        source_bed(&save),
        Some((Dimension::DEPTHS, BlockPos::new(1, -1, 2)))
    );
    save.respawn_dimension = 256;
    assert_eq!(source_bed(&save), None);
    save.respawn_dimension = 0;
    save.respawn_position[0] = f32::INFINITY;
    assert_eq!(source_bed(&save), None);
    save.respawn_position = [0.; 3];
    save.respawn_present = false;
    assert_eq!(source_bed(&save), None);
}

#[test]
fn trample_batch_preserves_order_and_duplicates() {
    let mut batch = SourceTrampleBatch::default();
    let first = [
        BlockPos::new(2, 3, 4),
        BlockPos::ORIGIN,
        BlockPos::new(2, 3, 4),
        BlockPos::new(-1, 8, 9),
    ];
    let second = [BlockPos::new(5, 6, 7); 4];
    batch.append(Dimension::OVERWORLD, &first, 2.0).unwrap();
    batch.append(Dimension::DEPTHS, &second, 3.0).unwrap();
    assert_eq!(batch.len, 8);
    for (i, pos) in first.iter().chain(second.iter()).enumerate() {
        assert_eq!(
            batch.cells[i],
            crate::rules::crops::TrampleCandidate {
                cell: crate::rules::crops::FootprintCell {
                    dimension: if i < 4 {
                        Dimension::OVERWORLD
                    } else {
                        Dimension::DEPTHS
                    },
                    pos: *pos
                },
                fall_distance: if i < 4 { 2.0 } else { 3.0 },
            }
        );
    }
    assert_eq!(batch.cells[8..], SourceTrampleBatch::default().cells[8..]);
    assert!(
        std::mem::size_of::<SourceTrampleBatch>()
            <= SOURCE_TRAMPLE_CAPACITY
                * std::mem::size_of::<crate::rules::crops::TrampleCandidate>()
                + std::mem::size_of::<usize>()
    );
}
#[test]
fn trample_batch_capacity_is_atomic() {
    let mut batch = SourceTrampleBatch::default();
    for i in 0..i32::from(MAX_PLAYERS) {
        batch
            .append(
                Dimension::DEPTHS,
                &[BlockPos::new(i, 3, 4); TRAMPLE_CELLS_PER_PLAYER],
                2.0,
            )
            .unwrap();
    }
    assert_eq!(batch.len, SOURCE_TRAMPLE_CAPACITY);
    assert_eq!(SOURCE_TRAMPLE_CAPACITY, 32);
    let before = (batch.cells, batch.len);
    // Overflow is a typed cell-count capacity refusal, never an internal fault.
    assert_eq!(
        batch.append(Dimension::OVERWORLD, &[BlockPos::ORIGIN], 2.0),
        Err(ServerError::Capacity {
            resource: Resource::TrampleCells,
            limit: SOURCE_TRAMPLE_CAPACITY,
            observed: SOURCE_TRAMPLE_CAPACITY + 1,
        })
    );
    assert_eq!((batch.cells, batch.len), before);
    assert_eq!(
        batch.append(Dimension::OVERWORLD, &[BlockPos::ORIGIN; 3], 2.0),
        Err(ServerError::Capacity {
            resource: Resource::TrampleCells,
            limit: SOURCE_TRAMPLE_CAPACITY,
            observed: SOURCE_TRAMPLE_CAPACITY + 3,
        })
    );
    assert_eq!((batch.cells, batch.len), before);
    assert_eq!(batch.append(Dimension::OVERWORLD, &[], 2.0), Ok(()));
    assert_eq!((batch.cells, batch.len), before);
    assert_eq!(
        batch.append(Dimension::OVERWORLD, &[BlockPos::ORIGIN; 5], 2.0),
        Err(ServerError::Internal {
            invariant: "source player trample cells"
        })
    );
    assert_eq!((batch.cells, batch.len), before);
}
#[test]
fn snow_tracker_source_stride_and_memory() {
    let mut tracker = SourceSnowTracker::default();
    let mut x = 8.1f32;
    for tick in 1..=18 {
        let next = x + f32::from_bits(0x3d999980);
        let (updated, cell) = tracker.preview([x, 64., 8.5], [next, 64., 8.5]).unwrap();
        tracker = updated;
        x = next;
        if tick == 8 {
            assert_eq!(tracker.travel.to_bits(), 0x3f199980);
        }
        if tick == 9 || tick == 18 {
            assert_eq!(
                cell,
                Some(BlockPos::new(if tick == 9 { 8 } else { 9 }, 64, 8))
            );
            assert_eq!(tracker.travel, 0.);
        } else {
            assert_eq!(cell, None);
        }
    }
    let (next, cell) = tracker.preview([9., 64., 8.5], [9.7, 64., 8.5]).unwrap();
    assert_eq!(cell, None);
    assert_eq!(next.travel, 0.);
    let (next, cell) = next.preview([9.7, 64., 8.5], [10.4, 64., 8.5]).unwrap();
    assert_eq!(cell, Some(BlockPos::new(10, 64, 8)));
    assert_eq!(next.cell, cell.unwrap());
}
#[test]
fn snow_tracker_checked_preview_is_atomic() {
    let tracker = SourceSnowTracker {
        travel: 0.55,
        cell: BlockPos::new(4, 64, 8),
        cell_valid: true,
    };
    let before = tracker;
    assert_eq!(
        tracker.preview([8., 64., 8.], [f32::MAX, 64., 8.]),
        Err(ServerError::InvalidInput {
            field: "actor_geometry"
        })
    );
    assert_eq!(tracker, before);
    let (next, cell) = tracker.preview([8., 64., 8.], [8.1, 64., 8.]).unwrap();
    assert_eq!(cell, Some(BlockPos::new(8, 64, 8)));
    assert_eq!(next.travel, 0.);
    assert_eq!(next.cell, cell.unwrap());
    assert_eq!(tracker, before);
}
#[test]
fn snow_batch_order_and_capacity() {
    let mut batch = SourceSnowBatch::default();
    let cells: Vec<_> = (0..8)
        .map(|i| crate::rules::crops::FootprintCell {
            dimension: if i % 2 == 0 {
                Dimension::OVERWORLD
            } else {
                Dimension::DEPTHS
            },
            pos: BlockPos::new(i / 2, 64, 8),
        })
        .collect();
    for cell in &cells {
        batch.append(cell.dimension, cell.pos).unwrap();
    }
    assert_eq!(batch.len, 8);
    assert_eq!(batch.cells.as_slice(), cells.as_slice());
    assert!(
        std::mem::size_of::<SourceSnowBatch>()
            <= SOURCE_SNOW_CAPACITY * std::mem::size_of::<crate::rules::crops::FootprintCell>()
                + std::mem::size_of::<usize>()
    );
    let before = (batch.cells, batch.len);
    assert_eq!(SOURCE_SNOW_CAPACITY, usize::from(MAX_PLAYERS));
    assert_eq!(
        batch.append(Dimension::OVERWORLD, BlockPos::ORIGIN),
        Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: SOURCE_SNOW_CAPACITY,
            observed: SOURCE_SNOW_CAPACITY + 1,
        })
    );
    assert_eq!((batch.cells, batch.len), before);
}
