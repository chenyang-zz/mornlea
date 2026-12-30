use super::*;
use domain::{ChunkPos, Dimension};
use protocol::{ChunkSnapshot as WireSnapshot, ServerPacket};

fn single(block: u16) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Single,
        bits: 0,
        single: block,
        palette: vec![],
        packed: vec![],
    }
}

fn indexed(bits: u8, palette: Vec<u16>) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits,
        single: 0,
        palette,
        packed: vec![0; 4096 / (64 / usize::from(bits))],
    }
}

fn direct() -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    }
}

fn ready(sections: Vec<ContainerSnapshot>) -> ReadyChunk {
    ReadyChunk::try_new(
        ChunkKey {
            dimension: Dimension::DEPTHS,
            pos: ChunkPos::new(-2, 3),
        },
        7,
        9,
        Chunk {
            sections,
            biomes: storage::uniform_biome_sections(0),
            drops: std::iter::repeat_with(Default::default).take(32).collect(),
            furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
            chests: std::iter::repeat_with(Default::default).take(16).collect(),
        },
    )
    .unwrap()
}

fn position(index: usize) -> BlockPos {
    BlockPos::new(
        -32 + (index % 16) as i32,
        -64 + (index / 256) as i32,
        48 + ((index % 256) / 16) as i32,
    )
}

fn commit(r: &mut ReadyChunk) {
    r.mark_blocks_dirty();
    r.finish_tick(false);
}

fn wire(view: &ChunkSaveView) -> (WireSnapshot, usize) {
    let (snapshot, bytes) = view.network_snapshot().unwrap();
    let ServerPacket::ChunkSnapshot(packet) =
        ServerPacket::try_from(domain::Event::ChunkSnapshot(snapshot)).unwrap()
    else {
        panic!("snapshot conversion changed packet family")
    };
    packet.validate().unwrap();
    assert_eq!(
        bytes,
        packet
            .sections
            .iter()
            .map(|s| s.payload_bytes())
            .sum::<usize>()
            + packet
                .biomes
                .iter()
                .map(|b| b.payload_bytes())
                .sum::<usize>()
    );
    let logical = packet.encode_logical_checked().unwrap();
    assert_eq!(WireSnapshot::decode_logical(&logical).unwrap(), packet);
    (packet, bytes)
}

#[test]
fn air_network_charge_excludes_disk_slots_and_envelope() {
    let r = ready(vec![single(0); 24]);
    let view = r.capture(None, None);
    let (snapshot, bytes) = wire(&view);
    assert_eq!(bytes, 96);
    assert_eq!(r.payload_estimate(), Some(4144));
    assert_eq!(snapshot.dimension, Dimension::DEPTHS);
    assert_eq!(
        (snapshot.chunk_x, snapshot.chunk_z, snapshot.revision),
        (-2, 3, 9)
    );
    assert!(snapshot.sections.iter().all(|s| s.single == 0));
    assert!(snapshot.logical_size() > bytes);
}

#[test]
fn untouched_loaded_storage_survives_equal_writes_and_slot_commits() {
    let mut sections = vec![single(0); 24];
    sections[0] = single(89);
    sections[1] = indexed(4, vec![2, 1, 0, 89]);
    sections[2] = indexed(8, (0..90).rev().collect());
    sections[3] = direct();
    sections[3].packed[0] = 1 | (17 << 15) | (89 << 45);
    let mut r = ready(sections.clone());
    let before = r.capture(None, None);
    for section in 0..24 {
        let p = position(section * 4096);
        r.set_block(p, r.block(p).unwrap());
    }
    r.finish_tick(true);
    let mut drops = DropState::new(r.key, std::array::from_fn(|_| Default::default()));
    drops.slots[31].generation = 19;
    drops.slots[31].age_ticks = 123;
    let after = r.capture(Some(&drops), None);
    let (initial, bytes) = wire(&before);
    let (current, current_bytes) = wire(&after);
    assert_eq!(initial.sections, current.sections);
    assert_eq!(bytes, current_bytes);
    assert_eq!((initial.revision, current.revision), (9, 10));
    for (i, source) in sections.iter().enumerate() {
        let section = &current.sections[i];
        assert_eq!(section.y, i as i32);
        assert_eq!(section.single, source.single);
        assert_eq!(section.bits, source.bits);
        assert_eq!(section.palette, source.palette);
        assert_eq!(section.packed, source.packed);
        assert_eq!(section.storage.wire(), source.kind as u8);
    }
    assert_eq!(after.materialize().chunk.drops[31].age_ticks, 123);
}

#[test]
fn changed_sections_pack_first_appearance_in_yzx_order_across_words() {
    let mut r = ready(vec![single(0); 24]);
    for (i, block) in [(0, 1), (15, 17), (16, 2), (255, 3), (256, 4), (4095, 89)] {
        r.set_block(position(i), block);
    }
    commit(&mut r);
    let view = r.capture(None, None);
    let (packet, bytes) = wire(&view);
    let s = &packet.sections[0];
    assert_eq!(
        (s.bits, s.palette.as_slice()),
        (4, &[1, 0, 17, 2, 3, 4, 89][..])
    );
    assert_eq!(s.packed.len(), 256);
    assert_eq!(s.packed[0], 0x2111_1111_1111_1110);
    assert_eq!(s.packed[1], 0x1111_1111_1111_1113);
    assert_eq!(s.packed[15], 0x4111_1111_1111_1111);
    assert_eq!(s.packed[16], 0x1111_1111_1111_1115);
    assert_eq!(s.packed[255], 0x6111_1111_1111_1111);
    assert_eq!(bytes, 2048 + 14 + 46 + 48);
    let disk = view.materialize();
    assert_eq!(disk.chunk.sections[0].kind, StorageKind::Direct);
    assert_eq!(disk.chunk.sections[0].bits, 15);
    let snapshot = view.network_snapshot().unwrap().0;
    for i in 0..4096 {
        assert_eq!(snapshot.sections()[0].block_at(i), r.block(position(i)));
    }
}

#[test]
fn palette_width_boundary_and_uniform_downgrade_keep_old_captures() {
    let mut r = ready(vec![single(0); 24]);
    for i in 0..15 {
        r.set_block(position(i), (i + 1) as u16);
    }
    commit(&mut r);
    let narrow = r.capture(None, None);
    r.set_block(position(15), 16);
    commit(&mut r);
    let wide = r.capture(None, None);
    for i in 0..4096 {
        r.set_block(position(i), 1);
    }
    commit(&mut r);
    let uniform = r.capture(None, None);
    assert_ne!(narrow, wide);
    assert_eq!(narrow, narrow.clone());
    let (narrow_packet, narrow_bytes) = wire(&narrow);
    let (wide_packet, wide_bytes) = wire(&wide);
    let (uniform_packet, uniform_bytes) = wire(&uniform);
    assert_eq!(narrow_packet.sections[0].bits, 4);
    assert_eq!(
        narrow_packet.sections[0].palette,
        (1..16).chain([0]).collect::<Vec<_>>()
    );
    assert_eq!(wide_packet.sections[0].bits, 8);
    assert_eq!(
        wide_packet.sections[0].palette,
        (1..17).chain([0]).collect::<Vec<_>>()
    );
    assert_eq!(wide_packet.sections[0].packed[0], 0x0706_0504_0302_0100);
    assert_eq!(wide_packet.sections[0].packed[1], 0x0f0e_0d0c_0b0a_0908);
    assert_eq!((narrow_bytes, wide_bytes, uniform_bytes), (2174, 4224, 96));
    assert_eq!(uniform_packet.sections[0].single, 1);
    assert_eq!(
        (
            narrow_packet.revision,
            wide_packet.revision,
            uniform_packet.revision
        ),
        (10, 11, 12)
    );
    assert_eq!(wire(&narrow).0, narrow_packet);
    assert_eq!(wire(&wide).0, wide_packet);
}

#[test]
fn reverted_loaded_section_remains_in_changed_union_across_commits() {
    let mut sections = vec![single(0); 24];
    sections[0] = direct();
    let mut r = ready(sections);
    let loaded = r.capture(None, None);
    r.set_block(position(0), 1);
    commit(&mut r);
    let changed = r.capture(None, None);
    r.set_block(position(0), 0);
    commit(&mut r);
    let reverted = r.capture(None, None);
    r.finish_tick(true);
    assert_eq!(wire(&loaded).0.sections[0].bits, 15);
    assert_eq!(wire(&changed).0.sections[0].palette, [1, 0]);
    assert_eq!(wire(&reverted).1, 96);
    assert_eq!(wire(&r.capture(None, None)).0.sections[0].single, 0);
    assert_eq!(wire(&reverted).0.revision, 11);
    assert_eq!(reverted.materialize().chunk.sections[0].bits, 15);
}

#[test]
fn invalid_private_captures_refuse_before_expansion_preserving_legacy_pages() {
    let mut r = ready(vec![single(0); 24]);
    let valid = r.capture(None, None);
    r.set_block(position(0), 32767);
    commit(&mut r);
    let invalid = r.capture(None, None);
    r.set_block(position(0), 1);
    commit(&mut r);
    let repaired = r.capture(None, None);
    let mut clean = ready(vec![single(0); 24]);
    clean.generation = 0;
    let zero_generation = clean.capture(None, None);
    clean.generation = 7;
    clean.revision = 0;
    let zero_revision = clean.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    reset_materializations();
    for capture in [&invalid, &repaired, &zero_generation, &zero_revision] {
        assert_eq!(
            capture.network_snapshot(),
            Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            })
        );
    }
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!(materializations(), 0);
    assert_eq!(invalid.revision(), 10);
    assert_eq!(
        section_block(&invalid.materialize().chunk.sections[0], 0),
        32767
    );
    assert_eq!(
        section_block(&repaired.materialize().chunk.sections[0], 0),
        1
    );
    assert_eq!(wire(&valid).1, 96);
}

#[test]
fn all_section_changes_and_ready_clones_preserve_network_union() {
    let mut r = ready(vec![single(0); 24]);
    for section in 0..24 {
        r.set_block(position(section * 4096 + 4095), 89);
    }
    commit(&mut r);
    let cloned = r.clone();
    let view = cloned.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    let (packet, bytes) = wire(&view);
    assert_eq!(bytes, 24 * 2052 + 48);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 24 * 4096);
    for section in &packet.sections {
        assert_eq!(section.palette, [0, 89]);
        assert_eq!(section.bits, 4);
        assert_eq!(&section.packed[..255], &[0; 255]);
        assert_eq!(section.packed[255], 1 << 60);
    }
    assert_eq!(wire(&r.capture(None, None)).0, packet);
}

#[test]
fn checked_section_validation_refuses_malformed_private_sources() {
    let r = ready(vec![single(0); 24]);
    let mut malformed_indexed = indexed(4, vec![0, 1]);
    malformed_indexed.packed[0] = 2;
    let mut malformed_direct = direct();
    malformed_direct.packed[0] = 1 << 60;
    for source in [
        single(domain::blocks::BLOCK_ID_MAX),
        indexed(8, vec![0, 0]),
        malformed_indexed,
        malformed_direct,
    ] {
        let mut capture = r.capture(None, None);
        let inner = Arc::get_mut(&mut capture.0).unwrap();
        Arc::make_mut(&mut inner.base).sections[0] = source;
        assert_eq!(
            capture.network_snapshot(),
            Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            })
        );
    }
}

#[test]
fn ordinary_writes_commits_and_captures_do_no_network_expansion() {
    let mut r = ready(vec![single(0); 24]);
    let pinned = r.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    PAGE_WORK.with(|count| count.set((0, 0, 0, 0)));
    reset_payload_work();
    reset_ready_clones();
    reset_materializations();
    r.set_block(position(0), 1);
    r.set_block(position(1), 1);
    r.set_block(position(1), 1);
    commit(&mut r);
    let view = r.capture(None, None);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!((ready_clones(), materializations()), (0, 0));
    assert_eq!(PAGE_WORK.with(std::cell::Cell::get), (10, 1, 128, 30));
    assert_eq!(payload_work(), (0, 2, 0, BLOCK_STATE_COUNT));
    assert_eq!(Arc::strong_count(&r.frequencies[0]), 1);
    assert_eq!(wire(&pinned).1, 96);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!(wire(&view).1, 2146);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 4096);
    assert_eq!((ready_clones(), materializations()), (0, 0));
    assert_eq!(payload_work(), (0, 2, 0, BLOCK_STATE_COUNT));
}

#[test]
fn build_snapshot_matches_every_captured_stage() {
    let air = ready(vec![single(0); 24]);
    let mut sections = vec![single(0); 24];
    sections[1] = indexed(8, (0..90).collect());
    sections[2] = direct();
    let mut r = ready(sections);
    let mut captures = vec![air.capture(None, None), r.capture(None, None)];
    let mut disk_estimates = vec![
        air.payload_estimate().unwrap(),
        r.payload_estimate().unwrap(),
    ];
    let mut record = |r: &ReadyChunk| {
        captures.push(r.capture(None, None));
        disk_estimates.push(r.payload_estimate().unwrap());
    };
    r.set_block(position(0), 1);
    commit(&mut r);
    record(&r);
    r.set_block(position(1), 17);
    commit(&mut r);
    record(&r);
    for i in 0..90 {
        r.set_block(position(i), (89 - i) as u16);
    }
    commit(&mut r);
    record(&r);
    for i in 0..4096 {
        r.set_block(position(i), 1);
    }
    commit(&mut r);
    record(&r);
    r.set_block(position(4096), 1);
    commit(&mut r);
    record(&r);
    r.set_block(position(8192), 1);
    commit(&mut r);
    record(&r);

    let expected_stages: [(u64, usize, usize, u8, u8, u8); 8] = [
        (9, 96, 4144, 0, 0, 0),
        (9, 12560, 17332, 0, 8, 15),
        (10, 14610, 19400, 4, 8, 15),
        (11, 14612, 19410, 4, 8, 15),
        (12, 16834, 22328, 8, 8, 15),
        (13, 12560, 17332, 0, 8, 15),
        (14, 10336, 14404, 0, 4, 15),
        (15, 4196, 8280, 0, 4, 4),
    ];
    for (i, capture) in captures.iter().enumerate() {
        let (packet, bytes) = wire(capture);
        let (revision, wire_bytes, disk_bytes, b0, b1, b2) = expected_stages[i];
        assert_eq!(packet.dimension, Dimension::DEPTHS, "stage {i}");
        assert_eq!((packet.chunk_x, packet.chunk_z), (-2, 3), "stage {i}");
        assert_eq!(packet.revision, revision, "stage {i}");
        assert_eq!(bytes, wire_bytes, "stage {i} wire bytes");
        assert_eq!(disk_estimates[i], disk_bytes, "stage {i} disk estimate");
        assert_eq!(
            (
                packet.sections[0].bits,
                packet.sections[1].bits,
                packet.sections[2].bits,
            ),
            (b0, b1, b2),
            "stage {i} section bits"
        );
        assert!(
            packet.sections[3..]
                .iter()
                .all(|s| s.single == 0 && s.bits == 0),
            "stage {i} untouched tail sections"
        );
    }

    let (stone, _) = wire(&captures[2]);
    assert_eq!(stone.sections[0].palette, [1, 0]);
    let disk = captures[2].materialize();
    assert_eq!(
        (disk.chunk.sections[0].kind, disk.chunk.sections[0].bits),
        (StorageKind::Direct, 15)
    );
    let (three, _) = wire(&captures[3]);
    assert_eq!(three.sections[0].palette, [1, 17, 0]);
    let (ninety, _) = wire(&captures[4]);
    assert_eq!(ninety.sections[0].palette.len(), 90);
    let (uniform, _) = wire(&captures[5]);
    assert_eq!(uniform.sections[0].single, 1);
    let (s1, _) = wire(&captures[6]);
    assert_eq!(s1.sections[1].palette, [1, 0]);
    let (s2, _) = wire(&captures[7]);
    assert_eq!(s2.sections[2].palette, [1, 0]);
}
