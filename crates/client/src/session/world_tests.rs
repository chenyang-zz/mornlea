use super::*;
use crate::preparation::SectionKey;
use crate::runtime_data::mesh_registry;
use domain::{BlockChange, BlockChangesParts, ChunkPos, ChunkSnapshotParts};
use engine::native::contracts::{MeshOp, MeshQuad, MeshScratch};
use engine::native::mesh::NativeMesh;

fn snapshot(
    dimension: Dimension,
    chunk: ChunkPos,
    revision: u64,
    fills: [u16; 24],
) -> ChunkSnapshot {
    ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension,
        chunk,
        revision,
        sections: Box::new(std::array::from_fn(|si| {
            PalettedSection::single(fills[si]).unwrap()
        })),
        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
    })
    .unwrap()
}

fn delta(chunk: ChunkPos, base: u64, writes: &[(i32, i32, i32, u16)]) -> BlockChanges {
    let mut changes: Vec<_> = writes
        .iter()
        .map(|&(x, y, z, id)| {
            BlockChange::try_new(BlockPos::new(chunk.x() * 16 + x, y, chunk.z() * 16 + z), id)
                .unwrap()
        })
        .collect();
    changes.sort_by_key(|change| chunk_block_index(change.position()));
    BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::OVERWORLD,
        chunk,
        base_revision: base,
        new_revision: base + 1,
        changes: changes.into_boxed_slice(),
    })
    .unwrap()
}

fn byte_limit(bytes: usize) -> ClientLimits {
    let base = ClientLimits::try_new().unwrap();
    ClientLimits::try_new_with(
        base.queued_input_events(),
        base.inbound_observations(),
        bytes,
        base.outbound_commands(),
        base.outbound_bytes(),
        base.prediction_journal(),
        base.message_work(),
        base.mesh_work(),
        base.preparation_results(),
        base.preparation_bytes(),
        base.family_records(),
        base.frame_bytes(),
    )
    .unwrap()
}

#[test]
fn mesh_view_preserves_all_native_section_and_local_indexes_at_negative_coordinates() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let center = ChunkPos::new(-3, -7);
    let mut world = WorldConfirmed::default();
    for cx in 0..3 {
        for cz in 0..3 {
            let chunk = ChunkPos::new(center.x() + cx - 1, center.z() + cz - 1);
            let mut fills = [0; 24];
            for cy in 0..3 {
                fills[9 + cy] = 2 + (cx * 9 + cy as i32 * 3 + cz) as u16;
            }
            world
                .apply_snapshot(
                    &snapshot(Dimension::OVERWORLD, chunk, (cx * 3 + cz + 1) as u64, fills),
                    &limits,
                )
                .unwrap();
            let base = (cx * 3 + cz + 1) as u64;
            world
                .apply_changes(
                    &delta(
                        chunk,
                        base,
                        &[(3, 85, 11, 84), (5, 128 + cx * 3 + cz, 9, 27)],
                    ),
                    &limits,
                )
                .unwrap();
        }
    }
    let section = SectionKey::try_new(center, 10).unwrap();
    let (view, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(view.section_origin_y(), 96);
    assert!(Arc::ptr_eq(view.registry(), &registry));
    assert_eq!(view.heights_present(), &[true; 9]);
    for (row, top) in view.heights().iter().zip(128..=136) {
        assert_eq!(row[149], top);
        assert_eq!(row[0], 127);
    }
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, center).unwrap(),
        [
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            Some(8),
            Some(9),
            Some(10)
        ]
    );
    for cx in 0..3 {
        for cy in 0..3 {
            for cz in 0..3 {
                for local in 0..4096 {
                    let expected = if cy == 0 && local == 1459 {
                        84
                    } else {
                        2 + (cx * 9 + cy * 3 + cz) as u16
                    };
                    assert_eq!(
                        view.blocks()[((cx * 3 + cy) * 3 + cz) * 4096 + local],
                        expected,
                        "neighbor {cx}/{cy}/{cz}, local {local}"
                    );
                }
            }
        }
    }
}

#[test]
fn predicted_break_overrides_one_cell_of_a_uniform_section() {
    let chunk = ChunkPos::new(-1, -2);
    let section = SectionKey::try_new(chunk, 23).unwrap();
    let target = BlockPos::new(-1, 319, -17);
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(
            &snapshot(Dimension::OVERWORLD, chunk, 1, [2; 24]),
            &ClientLimits::try_new().unwrap(),
        )
        .unwrap();
    let registry = mesh_registry().unwrap();
    let (predicted, summary) = world
        .mesh_view(Dimension::OVERWORLD, section, Some(target), &registry)
        .unwrap();
    assert_eq!(summary.light.sky(), 15);
    let (_, restored) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(restored.light.sky(), 0);
    let center = &predicted.blocks()[13 * 4096..14 * 4096];
    assert!(center[..4095].iter().all(|&id| id == 2));
    assert_eq!(center[4095], registry.air());
    assert_eq!(predicted.heights()[4][255], 318);
    assert_eq!(world.block_at(Dimension::OVERWORLD, target), Some(2));
}

#[test]
fn predicted_break_on_waterlogged_block_leaves_water_source_and_preserves_column_height() {
    use crate::presentation::TerrainMaterial;
    use domain::blocks::{BlockId, BlockState, SlabType, WATER_SOURCE};

    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let chunk = ChunkPos::new(-1, -2);
    let section = SectionKey::try_new(chunk, 23).unwrap();
    let target = BlockPos::new(-1, 319, -17);
    let limits = ClientLimits::try_new().unwrap();
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 1, [0; 24]), &limits)
        .unwrap();
    world
        .apply_changes(
            &delta(chunk, 1, &[(15, 318, 15, 2), (15, 319, 15, wl_slab)]),
            &limits,
        )
        .unwrap();
    let registry = mesh_registry().unwrap();
    let (predicted, summary) = world
        .mesh_view(Dimension::OVERWORLD, section, Some(target), &registry)
        .unwrap();
    let center = &predicted.blocks()[13 * 4096..14 * 4096];
    assert_eq!(center[4095], WATER_SOURCE);
    assert_eq!(predicted.heights()[4][255], 319);
    assert_eq!(summary.material, TerrainMaterial::Water);
    assert_eq!(world.block_at(Dimension::OVERWORLD, target), Some(wl_slab));
}

#[test]
fn mesh_heights_count_non_air_and_recompute_only_the_changed_columns() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-1, -2);
    let section = SectionKey::try_new(chunk, 23).unwrap();
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 1, [0; 24]), &limits)
        .unwrap();
    let (empty, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(empty.heights()[4], [-65; 256]);
    world
        .apply_changes(
            &delta(
                chunk,
                1,
                &[
                    (2, 5, 3, 2),
                    (2, 319, 3, 27),
                    (7, 318, 11, 84),
                    (9, 317, 4, 25),
                ],
            ),
            &limits,
        )
        .unwrap();
    let (held, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(held.heights()[4][50], 319);
    assert_eq!(held.heights()[4][183], 318);
    assert_eq!(held.heights()[4][73], 317);
    assert_eq!(held.heights()[4][0], -65);
    let target = BlockPos::new(-14, 319, -29);
    let (predicted, _) = world
        .mesh_view(Dimension::OVERWORLD, section, Some(target), &registry)
        .unwrap();
    assert_eq!(predicted.heights()[4][50], 5);
    assert_eq!(predicted.heights()[4][183], 318);
    assert_eq!(world.block_at(Dimension::OVERWORLD, target), Some(27));
    world
        .apply_changes(
            &delta(chunk, 2, &[(2, 319, 3, 0), (7, 318, 11, 0)]),
            &limits,
        )
        .unwrap();
    let (current, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(current.heights()[4][50], 5);
    assert_eq!(current.heights()[4][183], -65);
    assert_eq!(current.heights()[4][73], 317);
    assert_eq!(held.heights()[4][50], 319);
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk).unwrap()[4],
        Some(3)
    );
}

#[test]
fn mesh_view_treats_unloaded_metadata_and_vertical_boundaries_as_barriers() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-2, -5);
    let mut world = WorldConfirmed::default().with_chunk(Dimension::OVERWORLD, chunk, 1);
    assert!(matches!(
        world.mesh_view(
            Dimension::OVERWORLD,
            SectionKey::try_new(chunk, 0).unwrap(),
            None,
            &registry
        ),
        Err(ClientError::InvalidInput)
    ));
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk),
        Err(ClientError::InvalidInput)
    );
    world
        .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 2, [0; 24]), &limits)
        .unwrap();
    world = world.with_chunk(Dimension::OVERWORLD, ChunkPos::new(-3, -6), 8);
    for (si, barrier_cy) in [(0, 0), (23, 2)] {
        let (view, _) = world
            .mesh_view(
                Dimension::OVERWORLD,
                SectionKey::try_new(chunk, si).unwrap(),
                None,
                &registry,
            )
            .unwrap();
        assert_eq!(
            view.heights_present(),
            &[false, false, false, false, true, false, false, false, false]
        );
        for cx in 0..3 {
            for cy in 0..3 {
                for cz in 0..3 {
                    let expected = if cx == 1 && cz == 1 && cy != barrier_cy {
                        0
                    } else {
                        1
                    };
                    assert!(
                        view.blocks()
                            [((cx * 3 + cy) * 3 + cz) * 4096..((cx * 3 + cy) * 3 + cz + 1) * 4096]
                            .iter()
                            .all(|&id| id == expected)
                    );
                }
            }
        }
    }
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk).unwrap(),
        [None, None, None, None, Some(2), None, None, None, None]
    );
    assert!(matches!(
        world.mesh_view(
            Dimension::DEPTHS,
            SectionKey::try_new(chunk, 0).unwrap(),
            None,
            &registry
        ),
        Err(ClientError::InvalidInput)
    ));
    world
        .apply_snapshot(&snapshot(Dimension::DEPTHS, chunk, 1, [2; 24]), &limits)
        .unwrap();
    let (depth, _) = world
        .mesh_view(
            Dimension::DEPTHS,
            SectionKey::try_new(chunk, 0).unwrap(),
            None,
            &registry,
        )
        .unwrap();
    assert_eq!(depth.blocks()[13 * 4096], 2);
    assert_eq!(depth.heights()[4], [319; 256]);
    assert_eq!(
        world.mesh_stamps(Dimension::DEPTHS, chunk).unwrap()[4],
        Some(1)
    );
}

#[test]
fn mesh_coordinate_overflow_rejects_actual_content_without_wrapping() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    for chunk in [
        ChunkPos::new(i32::MAX, 0),
        ChunkPos::new(0, i32::MIN),
        ChunkPos::new(i32::MAX / 16, 0),
        ChunkPos::new(0, i32::MIN / 16),
    ] {
        let mut world = WorldConfirmed::default();
        world
            .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 1, [0; 24]), &limits)
            .unwrap();
        assert!(matches!(
            world.mesh_view(
                Dimension::OVERWORLD,
                SectionKey::try_new(chunk, 1).unwrap(),
                None,
                &registry
            ),
            Err(ClientError::InvalidInput)
        ));
        if chunk.x() == i32::MAX || chunk.z() == i32::MIN {
            assert_eq!(
                world.mesh_stamps(Dimension::OVERWORLD, chunk),
                Err(ClientError::InvalidInput)
            );
        }
    }
}

#[test]
fn mesh_stamps_follow_immutable_content_after_metadata_changes_and_forget() {
    let limits = ClientLimits::try_new().unwrap();
    let chunk = ChunkPos::new(-2, -7);
    let neighbor = ChunkPos::new(-1, -8);
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 1, [0; 24]), &limits)
        .unwrap();
    world
        .apply_snapshot(
            &snapshot(Dimension::OVERWORLD, neighbor, 5, [0; 24]),
            &limits,
        )
        .unwrap();
    world = world.with_chunk(Dimension::OVERWORLD, neighbor, 99);
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk).unwrap()[6],
        Some(5)
    );
    world.remove_chunk(Dimension::OVERWORLD, neighbor);
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk).unwrap()[6],
        None
    );
}

#[test]
fn refused_snapshot_and_delta_preserve_mesh_content_heights_stamps_and_charge() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-3, -4);
    let section = SectionKey::try_new(chunk, 4).unwrap();
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(&snapshot(Dimension::OVERWORLD, chunk, 1, [0; 24]), &limits)
        .unwrap();
    let before = world.clone();
    let (old, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(
        world.apply_snapshot(
            &snapshot(Dimension::OVERWORLD, chunk, 2, [2; 24]),
            &byte_limit(world.content_bytes() - 1)
        ),
        Err(ClientError::Capacity)
    );
    assert_eq!(
        world.apply_changes(
            &delta(chunk, 1, &[(1, 0, 2, 27)]),
            &byte_limit(world.content_bytes())
        ),
        Err(ClientError::Capacity)
    );
    assert_eq!(world, before);
    let (after, _) = world
        .mesh_view(Dimension::OVERWORLD, section, None, &registry)
        .unwrap();
    assert_eq!(after.blocks(), old.blocks());
    assert_eq!(after.heights(), old.heights());
    assert_eq!(
        world.mesh_stamps(Dimension::OVERWORLD, chunk).unwrap()[4],
        Some(1)
    );
    assert_eq!(world.content_bytes(), before.content_bytes());
}

#[test]
fn confirmed_mesh_view_runs_real_native_mesh_for_isolated_stone() {
    let limits = ClientLimits::try_new().unwrap();
    let registry = mesh_registry().unwrap();
    let chunk = ChunkPos::new(-2, -6);
    let mut world = WorldConfirmed::default();
    for dx in -1..=1 {
        for dz in -1..=1 {
            world
                .apply_snapshot(
                    &snapshot(
                        Dimension::OVERWORLD,
                        ChunkPos::new(chunk.x() + dx, chunk.z() + dz),
                        1,
                        [0; 24],
                    ),
                    &limits,
                )
                .unwrap();
        }
    }
    world
        .apply_changes(&delta(chunk, 1, &[(3, 8, 11, 2)]), &limits)
        .unwrap();
    let (view, _) = world
        .mesh_view(
            Dimension::OVERWORLD,
            SectionKey::try_new(chunk, 4).unwrap(),
            None,
            &registry,
        )
        .unwrap();
    assert_eq!(view.heights()[4][179], 8);
    assert_eq!(view.heights()[0][179], -65);
    let mut scratch = MeshScratch::try_new().unwrap();
    let mut quads = [MeshQuad::default(); 64];
    let count = NativeMesh
        .mesh(&view.as_mesh_view(), &mut scratch, &mut quads)
        .unwrap();
    assert_eq!(count, 6);
    assert!(quads[..count].iter().all(|quad| quad.material() == 0));
}

#[test]
fn packed_mesh_unpack_matches_every_validated_slot() {
    let mut cases = vec![PalettedSection::single(12).unwrap()];
    for bits in [4u8, 8] {
        let lanes = 64 / usize::from(bits);
        let palette = (0..16).collect::<Vec<u16>>();
        let words = (0..BLOCKS_PER_SECTION / lanes)
            .map(|index| {
                (index as u64).wrapping_mul(0x9e3779b97f4a7c15)
                    & if bits == 4 {
                        u64::MAX
                    } else {
                        0x0f0f0f0f0f0f0f0f
                    }
            })
            .collect::<Vec<_>>();
        cases.push(PalettedSection::indexed(bits, palette.into(), words.into()).unwrap());
    }
    let words = (0..1024)
        .map(|i| (i * 1789) % 16)
        .map(|v| v | v << 30 | v << 45)
        .collect::<Vec<u64>>();
    cases.push(PalettedSection::direct(words.into()).unwrap());
    let mut cells = [0; BLOCKS_PER_SECTION];
    for case in cases {
        unpack_section(&case, &mut cells);
        for (index, &cell) in cells.iter().enumerate() {
            assert_eq!(case.block_at(index), Some(cell));
        }
    }
}

#[test]
fn neighbor_stamps_cover_local_edits_and_remote_sky_changes() {
    let limits = ClientLimits::try_new().unwrap();
    let mut world = WorldConfirmed::default();
    let dim = Dimension::OVERWORLD;
    let center = ChunkPos::new(0, 0);
    let east = ChunkPos::new(1, 0);
    for chunk in [center, east] {
        world
            .apply_snapshot(&snapshot(dim, chunk, 1, [0; 24]), &limits)
            .unwrap();
    }
    let stamps = |world: &WorldConfirmed, si| {
        world
            .mesh_neighborhood(dim, center)
            .unwrap()
            .stamps(Some(si))[7]
            .unwrap()
    };
    world
        .apply_changes(&delta(east, 1, &[(2, 170, 3, 2)]), &limits)
        .unwrap();
    assert_eq!(stamps(&world, 1), 2);
    assert_eq!(stamps(&world, 14), 2);
    assert_eq!(stamps(&world, 16), 1);
    world
        .apply_changes(&delta(east, 2, &[(2, 0, 3, 2)]), &limits)
        .unwrap();
    for si in 0..24 {
        let expected = match si {
            3..=5 => 3,
            0..=15 => 2,
            _ => 1,
        };
        assert_eq!(stamps(&world, si), expected, "window {si}");
    }
    assert_eq!(
        world.mesh_neighborhood(dim, east).unwrap().stamps(Some(4))[4],
        Some(3)
    );
    assert_eq!(
        world.mesh_neighborhood(dim, east).unwrap().stamps(Some(23))[4],
        Some(1)
    );
    assert_eq!(
        world.mesh_neighborhood(dim, east).unwrap().stamps(None)[4],
        Some(3)
    );
    world
        .apply_changes(&delta(east, 3, &[(2, 170, 3, 0)]), &limits)
        .unwrap();
    assert_eq!(stamps(&world, 1), 2);
    assert_eq!(stamps(&world, 10), 4);
}

#[test]
fn opaque_same_optics_and_noop_edits_limit_invalidation_to_the_edited_section() {
    use domain::blocks::{DIRT, GRASS, STONE};
    let limits = ClientLimits::try_new().unwrap();
    let mut world = WorldConfirmed::default();
    let dim = Dimension::OVERWORLD;
    let center = ChunkPos::new(0, 0);
    let east = ChunkPos::new(1, 0);
    world
        .apply_snapshot(&snapshot(dim, center, 1, [STONE; 24]), &limits)
        .unwrap();
    world
        .apply_snapshot(&snapshot(dim, east, 1, [GRASS; 24]), &limits)
        .unwrap();

    world
        .apply_changes(&delta(east, 1, &[(0, 69, 0, DIRT)]), &limits)
        .unwrap();
    for si in 0..24u8 {
        let east_center = world.mesh_neighborhood(dim, east).unwrap().stamps(Some(si))[4];
        let seen_by_center = world
            .mesh_neighborhood(dim, center)
            .unwrap()
            .stamps(Some(si))[7];
        assert_eq!(
            east_center,
            Some(if si == 8 { 2 } else { 1 }),
            "center {si}"
        );
        assert_eq!(seen_by_center, Some(1), "neighbor {si}");
    }

    world
        .apply_changes(&delta(east, 2, &[(0, 69, 0, DIRT)]), &limits)
        .unwrap();
    assert_eq!(
        world.mesh_neighborhood(dim, east).unwrap().stamps(Some(8))[4],
        Some(2)
    );
    assert_eq!(
        world
            .mesh_neighborhood(dim, center)
            .unwrap()
            .stamps(Some(8))[7],
        Some(1)
    );
}

#[test]
fn mesh_summary_uses_the_active_registry_for_both_blocks_and_barriers() {
    use crate::presentation::TerrainMaterial;
    let dim = Dimension::OVERWORLD;
    let chunk = ChunkPos::new(1, -2);
    let section = SectionKey::try_new(chunk, 0).unwrap();
    let mut world = WorldConfirmed::default();
    world
        .apply_snapshot(
            &snapshot(dim, chunk, 1, [2; 24]),
            &ClientLimits::try_new().unwrap(),
        )
        .unwrap();
    let registry = mesh_registry().unwrap();
    let mut entries = registry.entries().to_vec();
    entries
        .iter_mut()
        .find(|entry| entry.id == 2)
        .unwrap()
        .opaque = false;
    entries
        .iter_mut()
        .find(|entry| entry.id == registry.barrier())
        .unwrap()
        .emission = 11;
    let alternate = Arc::new(
        crate::runtime_data::rebuild_mesh_registry_with_entries(&registry, &entries).unwrap(),
    );
    let summary = |registry| {
        let (_, facts) = world.mesh_view(dim, section, None, registry).unwrap();
        (facts.material, facts.light.sky(), facts.light.block())
    };
    assert_eq!(summary(&registry), (TerrainMaterial::Opaque, 0, 0));
    assert_eq!(summary(&alternate), (TerrainMaterial::Cutout, 0, 11));
    assert_eq!(summary(&registry), (TerrainMaterial::Opaque, 0, 0));
}

#[test]
fn confirmed_biomes_store_single_and_dense_cells_and_survive_block_changes() {
    use domain::{BIOMES_PER_SECTION, BiomeId, BiomeSection, quart_cell_index};

    let limits = ClientLimits::try_new().unwrap();
    let chunk = ChunkPos::new(-1, 2);
    let mut biomes = domain::uniform_biome_column(BiomeId::FOREST);
    let mut dense = [BiomeId::PLAINS; BIOMES_PER_SECTION];
    dense[quart_cell_index(3, 1, 2)] = BiomeId::BIRCH_FOREST;
    dense[quart_cell_index(0, 0, 0)] = BiomeId::TAIGA;
    biomes[4] = BiomeSection::from_dense(dense);
    biomes[0] = BiomeSection::single(BiomeId::OCEAN);

    let snap = ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::OVERWORLD,
        chunk,
        revision: 1,
        sections: Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap())),
        biomes,
    })
    .unwrap();

    let mut world = WorldConfirmed::default();
    world.apply_snapshot(&snap, &limits).unwrap();

    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-1, -64, 32)),
        Some(BiomeId::OCEAN)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-4, 5, 41)),
        Some(BiomeId::BIRCH_FOREST)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-16, 0, 32)),
        Some(BiomeId::TAIGA)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-12, 0, 32)),
        Some(BiomeId::PLAINS)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-1, 20, 32)),
        Some(BiomeId::FOREST)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-1, MIN_Y - 1, 32)),
        None
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-1, MAX_Y, 32)),
        None
    );
    assert_eq!(
        world.biome_at(Dimension::DEPTHS, BlockPos::new(-4, 5, 41)),
        None
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(0, 5, 0)),
        None
    );

    world
        .apply_changes(&delta(chunk, 1, &[(12, 5, 9, 2)]), &limits)
        .unwrap();
    assert_eq!(
        world.block_at(Dimension::OVERWORLD, BlockPos::new(-4, 5, 41)),
        Some(2)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-4, 5, 41)),
        Some(BiomeId::BIRCH_FOREST)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-16, 0, 32)),
        Some(BiomeId::TAIGA)
    );
    assert_eq!(
        world.biome_at(Dimension::OVERWORLD, BlockPos::new(-1, -64, 32)),
        Some(BiomeId::OCEAN)
    );
}
