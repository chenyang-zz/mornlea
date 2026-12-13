use super::*;
use client_core::preparation::PreparedGeometry;
use engine::native::contracts::LodFace;

fn scene() -> Harness {
    let mut h = new_harness(1, 7, far_config(true, 2, 2, 8 * charge()), frozen_limits());
    h.registry =
        engine::native::mesh::try_new_registry(h.registry.entries(), &[0, 1, 0, 0, 0, 0], 0, 5)
            .unwrap()
            .into();
    h
}

fn admit_surface(h: &mut Harness, chunk: ChunkPos) -> PreparedResourceKey {
    let mut blocks = vec![0; 110592];
    blocks[13 * 4096..13 * 4096 + 256].fill(1);
    let view = OwnedMeshView::try_new(
        blocks.into_boxed_slice().try_into().unwrap(),
        [true; 9],
        Box::new([[64; 256]; 9]),
        64,
        h.registry.clone(),
    )
    .unwrap();
    let key = *near_job(h, chunk, 8, 5, 1).key();
    admit_near(
        h,
        PreparationJob::try_new(key, PreparationPayload::Near(view)).unwrap(),
    )
    .unwrap();
    key
}

fn tile(h: &Harness) -> Option<PreparedResourceKey> {
    let mut matching = h
        .publisher
        .published_resources()
        .iter()
        .copied()
        .filter(|key| *key.key() == TerrainKey::LodTile(TilePos::new(0, 0)));
    let first = matching.next();
    assert!(matching.next().is_none(), "multiple meshes for tile (0, 0)");
    first
}

fn assert_far_columns(
    h: &Harness,
    far: PreparedResourceKey,
    count: usize,
    visible: impl Fn(i32, i32) -> bool,
) {
    let geometry = h.queue.prepared_resource(&far).unwrap();
    let PreparedGeometry::Far(quads) = geometry.as_ref() else {
        panic!("expected far terrain")
    };
    let mut columns = [[false; 64]; 64];
    for quad in quads.iter().filter(|q| q.face() == LodFace::Top) {
        for x in quad.x()..quad.x() + i32::from(quad.w()) {
            for z in quad.z()..quad.z() + i32::from(quad.d()) {
                assert!(visible(x, z), "far mesh overlaps near at ({x}, {z})");
                let occupied = &mut columns[z as usize][x as usize];
                assert!(!*occupied, "duplicate far top at ({x}, {z})");
                *occupied = true;
            }
        }
    }
    assert_eq!(columns.iter().flatten().filter(|&&b| b).count(), count);
}

#[test]
fn partial_near_coverage_keeps_the_rest_of_the_tile_across_the_ring_boundary() {
    let mut h = scene();
    let origin = ChunkPos::new(0, 0);
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    let near = admit_surface(&mut h, origin);
    let outside = ChunkPos::new(-1, 0);
    publish(&mut h, outside, full_budget()).unwrap();
    publish(&mut h, outside, full_budget()).unwrap();
    let far = tile(&h).unwrap();
    let surface = h.queue.prepared_resource(&near).unwrap();
    let PreparedGeometry::Near(quads) = surface.as_ref() else {
        panic!("expected near terrain")
    };
    assert_eq!(
        quads
            .iter()
            .filter(|q| q.face() == 3)
            .map(|q| i32::from(q.w()) * i32::from(q.h()))
            .sum::<i32>(),
        256
    );
    assert_far_columns(&h, far, 3840, |x, z| x >= 16 || z >= 16);
    for center in [origin, origin, outside, outside] {
        publish(&mut h, center, full_budget()).unwrap();
        assert_eq!(tile(&h), Some(far));
        assert!(h.publisher.published_resources().contains(&near));
    }
}

#[test]
fn changing_coverage_commits_near_and_far_together_after_an_abandoned_frame() {
    let mut h = scene();
    let outside = ChunkPos::new(-1, 0);
    set_mirror(&mut h, &[]);
    publish(&mut h, outside, full_budget()).unwrap();
    publish(&mut h, outside, full_budget()).unwrap();
    let full = tile(&h).unwrap();
    let original = h.queue.prepared_resource(&full).unwrap();

    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    let near = admit_surface(&mut h, ChunkPos::new(0, 0));
    let proposal = prepare_publication(&mut h, outside, full_budget()).unwrap();
    let clipped = *proposal
        .records()
        .iter()
        .filter_map(TerrainRecord::resource)
        .find(|key| key.key() == full.key())
        .expect("replacement in the same frame");
    assert_far_columns(&h, clipped, 3840, |x, z| x >= 16 || z >= 16);
    drop(proposal);
    assert_eq!(tile(&h), Some(full));
    assert!(!h.publisher.published_resources().contains(&near));
    assert!(Arc::ptr_eq(
        &original,
        &h.queue.prepared_resource(&full).unwrap()
    ));

    publish(&mut h, outside, full_budget()).unwrap();
    assert_eq!(tile(&h), Some(clipped));
    assert!(h.publisher.published_resources().contains(&near));
    assert!(h.queue.prepared_resource(&full).is_err());
    set_mirror(&mut h, &[]);
    publish(&mut h, outside, full_budget()).unwrap();
    assert_eq!(
        h.queue.prepared_resource(&tile(&h).unwrap()).unwrap(),
        original
    );
    assert!(h.queue.prepared_resource(&near).is_err());
    assert!(h.queue.prepared_resource(&clipped).is_err());
    assert_eq!(h.queue.retained_resources(), 8);
}

#[test]
fn unrelated_far_results_cannot_retire_a_waiting_near_surface() {
    let mut h = scene();
    let origin = ChunkPos::new(0, 0);
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    let near = admit_surface(&mut h, origin);
    publish(&mut h, origin, full_budget()).unwrap();
    publish(&mut h, origin, full_budget()).unwrap();
    assert!(tile(&h).is_none());
    set_mirror(&mut h, &[]);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let mut unrelated = false;
    for _ in 0..=8 {
        let changes = publish(&mut h, ChunkPos::new(-1, 0), one).unwrap();
        if let Some(far) = tile(&h) {
            assert_far_columns(&h, far, 4096, |_, _| true);
            assert!(unrelated, "an unrelated tile should finish first");
            assert!(!h.publisher.published_resources().contains(&near));
            assert!(h.queue.prepared_resource(&near).is_err());
            return;
        }
        unrelated |= changes.iter().any(|r| r.resource().is_some());
        assert!(h.publisher.published_resources().contains(&near));
        assert!(h.queue.prepared_resource(&near).is_ok());
    }
    panic!("far replacement never arrived");
}

fn enclose_tile(h: &mut Harness) -> (Vec<(Dimension, i32, i32, u64)>, Arc<PreparedGeometry>) {
    set_mirror(h, &[]);
    let outside = ChunkPos::new(-1, 0);
    publish(h, outside, full_budget()).unwrap();
    publish(h, outside, full_budget()).unwrap();
    let chunks: Vec<_> = (0..4)
        .flat_map(|x| (0..4).map(move |z| (Dimension::OVERWORLD, x, z, 5)))
        .collect();
    set_mirror(h, &chunks);
    for &(_, x, z, _) in &chunks {
        admit_surface(h, ChunkPos::new(x, z));
    }
    let origin = ChunkPos::new(0, 0);
    publish(h, origin, ClientWorkBudget::try_new(0, 15).unwrap()).unwrap();
    let last = tile(h).expect("one near chunk still pending");
    assert_far_columns(h, last, 256, |x, z| x >= 48 && z >= 48);
    publish(h, origin, full_budget()).unwrap();
    let rim = tile(h).expect("the outer cliffs still face uncovered neighbors");
    let geometry = h.queue.prepared_resource(&rim).unwrap();
    let PreparedGeometry::Far(walls) = geometry.as_ref() else {
        panic!("expected far walls")
    };
    assert!(!walls.is_empty());
    assert!(walls.iter().all(|q| match q.face() {
        LodFace::Top => false,
        LodFace::NegX => q.x() == 0,
        LodFace::PosX => q.x() == 63,
        LodFace::NegZ => q.z() == 0,
        LodFace::PosZ => q.z() == 63,
    }));
    assert!(h.queue.prepared_resource(&last).is_err());
    assert_eq!(
        h.publisher
            .published_resources()
            .iter()
            .filter(|key| matches!(key.key(), TerrainKey::Section(_)))
            .count(),
        16
    );

    let mut enclosed = chunks;
    for i in 0..4 {
        for (x, z) in [(-1, i), (4, i), (i, -1), (i, 4)] {
            enclosed.push((Dimension::OVERWORLD, x, z, 5));
            admit_surface(h, ChunkPos::new(x, z));
        }
    }
    set_mirror(h, &enclosed);
    publish(h, origin, full_budget()).unwrap();
    assert!(h.queue.prepared_resource(&rim).is_err());
    (enclosed, geometry)
}

#[test]
fn a_tile_entering_the_near_square_retires_when_all_chunks_are_ready() {
    let mut h = scene();
    let origin = ChunkPos::new(0, 0);
    let (mut enclosed, geometry) = enclose_tile(&mut h);
    if let Some(hidden) = tile(&h) {
        assert_eq!(h.queue.prepared_resource(&hidden).unwrap().quads(), 0);
    }
    enclosed.truncate(16);
    set_mirror(&mut h, &enclosed);
    publish(&mut h, origin, full_budget()).unwrap();
    let restored = tile(&h).expect("a newly exposed edge needs its cliff walls again");
    assert_eq!(h.queue.prepared_resource(&restored).unwrap(), geometry);
    publish(&mut h, ChunkPos::new(12, 0), full_budget()).unwrap();
    assert!(tile(&h).is_none());
    assert!(h.queue.prepared_resource(&restored).is_err());
}

#[test]
fn rejected_cutout_preserves_the_original_and_releases_each_allocation_once() {
    let mut h = scene();
    let center = ChunkPos::new(-1, 0);
    publish(&mut h, center, full_budget()).unwrap();
    publish(&mut h, center, full_budget()).unwrap();
    let original = tile(&h).unwrap();
    let original_geometry = h.queue.prepared_resource(&original).unwrap();
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    admit_surface(&mut h, ChunkPos::new(0, 0));
    h.limits = limits_with(2, frozen_limits().frame_bytes());
    let mut charge = None;
    for _ in 0..3 {
        assert_eq!(
            publish(&mut h, center, full_budget()),
            Err(ClientError::Capacity)
        );
        assert_eq!(tile(&h), Some(original));
        assert_eq!(h.publisher.retry_owned(), 2);
        assert!(Arc::ptr_eq(
            &original_geometry,
            &h.queue.prepared_resource(&original).unwrap()
        ));
        assert_eq!(*charge.get_or_insert(h.queue.charge()), h.queue.charge());
    }
    h.limits = frozen_limits();
    publish(&mut h, center, full_budget()).unwrap();
    assert_far_columns(&h, tile(&h).unwrap(), 3840, |x, z| x >= 16 || z >= 16);
    assert_eq!(
        charge,
        Some(h.queue.charge()),
        "the uncut allocation is shared"
    );
    set_mirror(&mut h, &[]);
    let proposal = prepare_publication(&mut h, center, full_budget()).unwrap();
    drop(proposal);
    let charged = h.queue.charge();
    assert_eq!(h.queue.invalidate(h.epoch).bytes_released(), charged as u64);
    assert_eq!(h.queue.charge(), 0);
    assert_eq!(h.queue.invalidate(h.epoch).bytes_released(), 0);
}

fn limited_scene(slots: usize) -> Harness {
    let mut h = scene();
    let b = h.limits;
    h.limits = ClientLimits::try_new_with(
        b.queued_input_events(),
        b.inbound_observations(),
        b.inbound_bytes(),
        b.outbound_commands(),
        b.outbound_bytes(),
        b.prediction_journal(),
        b.message_work(),
        b.mesh_work(),
        slots,
        b.preparation_bytes(),
        b.family_records(),
        b.frame_bytes(),
    )
    .unwrap();
    h.queue = PreparationQueue::new(h.limits);
    h
}

#[test]
fn full_preparation_arena_keeps_published_keys_and_releases_a_stale_cutout_request() {
    let mut h = limited_scene(9);
    let center = ChunkPos::new(-1, 0);
    publish(&mut h, center, full_budget()).unwrap();
    publish(&mut h, center, full_budget()).unwrap();
    let original = tile(&h).unwrap();
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    let near = admit_surface(&mut h, ChunkPos::new(0, 0));
    h.limits = limits_with(2, frozen_limits().frame_bytes());
    assert_eq!(
        publish(&mut h, center, full_budget()),
        Err(ClientError::Capacity)
    );
    assert_eq!(h.queue.retained_resources(), 9);
    assert_eq!(h.publisher.retry_owned(), 2);
    assert_eq!(tile(&h), Some(original));
    assert_far_columns(&h, original, 4096, |_, _| true);
    set_mirror(&mut h, &[]);
    assert!(publish(&mut h, center, full_budget()).unwrap().is_empty());
    assert_eq!(h.queue.retained_resources(), 8);
    assert!(h.queue.prepared_resource(&near).is_err());
    assert_eq!(tile(&h), Some(original));
}

#[test]
fn full_arena_can_publish_a_cutout_without_forgetting_the_near_chunk() {
    let mut h = limited_scene(9);
    let center = ChunkPos::new(-1, 0);
    publish(&mut h, center, full_budget()).unwrap();
    publish(&mut h, center, full_budget()).unwrap();
    let original = tile(&h).unwrap();
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 0, 0, 5)]);
    let near = admit_surface(&mut h, ChunkPos::new(0, 0));
    let proposal = prepare_publication(&mut h, center, full_budget()).unwrap();
    assert_far_columns(&h, original, 4096, |_, _| true);
    assert_eq!(h.queue.retained_resources(), 9);
    drop(proposal);
    let retry = ClientWorkBudget::try_new(0, 0).unwrap();
    publish(&mut h, center, retry).unwrap();
    assert!(h.publisher.published_resources().contains(&near));
    assert_far_columns(&h, tile(&h).unwrap(), 3840, |x, z| x >= 16 || z >= 16);
    assert!(h.queue.prepared_resource(&original).is_err());
    assert_eq!(h.queue.retained_resources(), 9);
    assert_eq!(h.publisher.retry_owned(), 0);
    assert!(publish(&mut h, center, retry).unwrap().is_empty());
}

#[test]
fn full_arena_replaces_a_forgotten_near_mesh_at_a_stationary_camera() {
    let mut h = limited_scene(2);
    let origin = ChunkPos::new(0, 0);
    set_mirror(
        &mut h,
        &[
            (Dimension::OVERWORLD, 0, 0, 5),
            (Dimension::OVERWORLD, -1, 0, 5),
        ],
    );
    let forgotten = admit_surface(&mut h, origin);
    let current = admit_surface(&mut h, ChunkPos::new(-1, 0));
    publish(&mut h, origin, full_budget()).unwrap();
    assert_eq!(h.queue.retained_resources(), 2);
    set_mirror(&mut h, &[(Dimension::OVERWORLD, -1, 0, 5)]);
    let center = ChunkPos::new(-1, 0);
    let paused = ClientWorkBudget::try_new(0, 0).unwrap();
    assert!(publish(&mut h, center, paused).unwrap().is_empty());
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    for _ in 0..=8 {
        publish(&mut h, center, one).unwrap();
        assert!(h.queue.prepared_resource(&current).is_ok());
        assert!(
            h.queue.retained_resources() + h.queue.pending_jobs() + h.queue.completed_results()
                <= 2
        );
        if let Some(key) = tile(&h) {
            assert_far_columns(&h, key, 4096, |_, _| true);
            assert!(h.queue.prepared_resource(&forgotten).is_err());
            return;
        }
    }
    panic!("full arena still blocked after a complete ring budget");
}

#[test]
fn abandoned_full_slot_replacement_rolls_back_if_the_near_chunk_returns() {
    let mut h = limited_scene(1);
    let origin = ChunkPos::new(0, 0);
    let loaded = [(Dimension::OVERWORLD, 0, 0, 5)];
    set_mirror(&mut h, &loaded);
    let near = admit_surface(&mut h, origin);
    publish(&mut h, origin, full_budget()).unwrap();
    let before = h.queue.prepared_resource(&near).unwrap();
    let center = ChunkPos::new(-1, 0);
    set_mirror(&mut h, &[]);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let proposal = prepare_publication(&mut h, center, one).unwrap();
    assert_eq!(proposal.processed_meshes(), 1);
    let far = *proposal
        .records()
        .iter()
        .find_map(TerrainRecord::resource)
        .unwrap();
    assert_far_columns(&h, far, 4096, |_, _| true);
    assert_eq!(h.queue.retained_resources(), 1);
    assert!(Arc::ptr_eq(
        &before,
        &h.queue.prepared_resource(&near).unwrap()
    ));
    drop(proposal);

    set_mirror(&mut h, &loaded);
    assert!(publish(&mut h, center, one).unwrap().is_empty());
    assert!(h.queue.prepared_resource(&far).is_err());
    assert_eq!(h.publisher.published_resources(), &[near]);
    assert!(Arc::ptr_eq(
        &before,
        &h.queue.prepared_resource(&near).unwrap()
    ));
    set_mirror(&mut h, &[]);
    publish(&mut h, center, one).unwrap();
    assert_ne!(tile(&h).unwrap(), far);
    assert!(h.queue.prepared_resource(&near).is_err());
    assert_eq!(h.queue.retained_resources(), 1);
    let charge = h.queue.charge();
    assert_eq!(h.queue.invalidate(h.epoch).bytes_released(), charge as u64);
    assert_eq!(h.queue.charge(), 0);
}

#[test]
fn an_unloaded_chunk_cannot_cull_both_sides_of_the_same_cliff() {
    let mut h = scene();
    let plateau = ChunkPos::new(1, 0);
    set_mirror(&mut h, &[(Dimension::OVERWORLD, 1, 0, 5)]);
    let mut blocks = vec![h.registry.barrier(); 110592];
    let center = &mut blocks[13 * 4096..14 * 4096];
    center[..12 * 256].fill(1);
    center[12 * 256..].fill(0);
    let mut present = [false; 9];
    present[4] = true;
    let view = OwnedMeshView::try_new(
        blocks.into_boxed_slice().try_into().unwrap(),
        present,
        Box::new([[75; 256]; 9]),
        64,
        h.registry.clone(),
    )
    .unwrap();
    let key = *near_job(&mut h, plateau, 8, 5, 1).key();
    admit_near(
        &mut h,
        PreparationJob::try_new(key, PreparationPayload::Near(view)).unwrap(),
    )
    .unwrap();
    let camera = ChunkPos::new(-1, 0);
    publish(&mut h, camera, full_budget()).unwrap();
    publish(&mut h, camera, full_budget()).unwrap();
    let near = h.queue.prepared_resource(&key).unwrap();
    let PreparedGeometry::Near(faces) = near.as_ref() else {
        panic!("expected near plateau")
    };
    assert!(faces.iter().any(|q| q.face() == 3 && q.y() == 11));
    assert!(!faces.iter().any(|q| q.face() == 0));
    let far = h.queue.prepared_resource(&tile(&h).unwrap()).unwrap();
    let PreparedGeometry::Far(shell) = far.as_ref() else {
        panic!("expected cliff wall")
    };
    let walls = shell
        .iter()
        .filter(|q| q.face() == LodFace::NegX && q.x() == 16 && q.z() == 8);
    assert!(walls.map(|q| (q.y(), q.d(), q.w())).eq([(74, 2, 4)]));
    assert_far_columns(&h, tile(&h).unwrap(), 3840, |x, z| {
        !(16..32).contains(&x) || z >= 16
    });
}

#[test]
fn retry_finishes_one_replacement_before_staging_the_next_at_capacity() {
    let mut h = limited_scene(2);
    h.limits = limits_with(2, frozen_limits().frame_bytes());
    let origin = ChunkPos::new(0, 0);
    set_mirror(
        &mut h,
        &[
            (Dimension::OVERWORLD, 0, 0, 5),
            (Dimension::OVERWORLD, 4, 0, 5),
        ],
    );
    let first = admit_surface(&mut h, origin);
    let second = admit_surface(&mut h, ChunkPos::new(4, 0));
    publish(&mut h, origin, full_budget()).unwrap();
    set_mirror(&mut h, &[]);
    let center = ChunkPos::new(0, -1);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let proposal = prepare_publication(&mut h, center, one).unwrap();
    assert_eq!(proposal.records().len(), 2);
    drop(proposal);
    for _ in 0..2 {
        assert_eq!(publish(&mut h, center, one).unwrap().len(), 2);
    }
    assert!(h.queue.prepared_resource(&first).is_err());
    assert!(h.queue.prepared_resource(&second).is_err());
    assert_eq!(h.queue.retained_resources(), 2);
}

#[test]
fn fully_covered_flat_shell_releases_its_last_slot() {
    let mut h = limited_scene(17);
    let outside = ChunkPos::new(-12, 8);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    publish(&mut h, outside, one).unwrap();
    h.queue.work(one);
    publish(&mut h, outside, ClientWorkBudget::try_new(0, 0).unwrap()).unwrap();
    let flat = h.publisher.published_resources()[0];
    assert_eq!(*flat.key(), TerrainKey::LodTile(TilePos::new(-4, 1)));
    assert_eq!(h.queue.prepared_resource(&flat).unwrap().quads(), 1);
    let chunks: Vec<_> = (-16..-12)
        .flat_map(|x| (4..8).map(move |z| (Dimension::OVERWORLD, x, z, 5)))
        .collect();
    set_mirror(&mut h, &chunks);
    for &(_, x, z, _) in &chunks {
        admit_surface(&mut h, ChunkPos::new(x, z));
    }
    publish(&mut h, ChunkPos::new(-16, 4), full_budget()).unwrap();
    assert_eq!(h.queue.retained_resources(), 16);
    assert!(h.queue.prepared_resource(&flat).is_err());
    admit_surface(&mut h, ChunkPos::new(-17, 4));
}

#[test]
fn evicted_cliff_returns_inside_the_near_square_without_camera_motion() {
    let mut h = limited_scene(41);
    let origin = ChunkPos::new(0, 0);
    let (mut enclosed, walls) = enclose_tile(&mut h);
    assert_eq!(h.queue.retained_resources(), 40);
    assert!(tile(&h).is_none());
    let tickets = h.queue.tickets_issued();
    for _ in 0..3 {
        publish(&mut h, origin, full_budget()).unwrap();
    }
    assert_eq!(h.queue.tickets_issued(), tickets);
    enclosed.truncate(16);
    set_mirror(&mut h, &enclosed);
    let paused = ClientWorkBudget::try_new(0, 0).unwrap();
    publish(&mut h, origin, paused).unwrap();
    assert_eq!(h.queue.tickets_issued(), tickets);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    for _ in 0..4 {
        publish(&mut h, origin, one).unwrap();
    }
    let restored = tile(&h).expect("evicted cliff walls never returned");
    assert_eq!(h.queue.prepared_resource(&restored).unwrap(), walls);
    assert_eq!(h.queue.tickets_issued(), tickets + 1);
    assert!(!h.selection.tracks(TilePos::new(0, 0)));
    assert!(h.queue.charge() <= h.limits.preparation_bytes());
}

#[test]
fn full_arena_replaces_a_forgotten_column_and_admits_new_near_work() {
    let mut h = limited_scene(3);
    let center = ChunkPos::new(-1, 0);
    let loaded = [
        (Dimension::OVERWORLD, -1, 0, 5),
        (Dimension::OVERWORLD, 0, 0, 5),
        (Dimension::OVERWORLD, 1, 0, 5),
    ];
    set_mirror(&mut h, &loaded);
    let current = admit_surface(&mut h, center);
    let a = admit_surface(&mut h, ChunkPos::new(0, 0));
    let b = admit_surface(&mut h, ChunkPos::new(1, 0));
    publish(&mut h, ChunkPos::new(0, 0), full_budget()).unwrap();
    assert_eq!(h.queue.retained_resources(), 3);
    set_mirror(&mut h, &[loaded[0], (Dimension::OVERWORLD, -2, 0, 5)]);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    let proposal = prepare_publication(&mut h, center, one).unwrap();
    assert_eq!(proposal.processed_meshes(), 1);
    for key in [a, b, current] {
        assert!(h.queue.prepared_resource(&key).is_ok());
    }
    drop(proposal);
    publish(&mut h, center, one).unwrap();
    assert_far_columns(&h, tile(&h).unwrap(), 4096, |_, _| true);
    for key in [a, b] {
        assert!(h.queue.prepared_resource(&key).is_err());
    }
    let new = admit_surface(&mut h, ChunkPos::new(-2, 0));
    publish(&mut h, center, one).unwrap();
    assert!(h.publisher.published_resources().contains(&new));
    assert!(h.publisher.published_resources().contains(&current));
    assert_eq!(h.queue.retained_resources(), 3);
}

#[test]
fn evicted_cliff_retry_publishes_only_the_exposed_edge() {
    let mut h = limited_scene(41);
    let origin = ChunkPos::new(0, 0);
    let (mut enclosed, rim) = enclose_tile(&mut h);
    let PreparedGeometry::Far(walls) = rim.as_ref() else {
        panic!("missing boundary geometry")
    };
    let neighbor = |q: &engine::native::contracts::LodQuad| {
        let (x, z) = (q.x().div_euclid(16), q.z().div_euclid(16));
        match q.face() {
            LodFace::NegX => (-1, z),
            LodFace::PosX => (4, z),
            LodFace::NegZ => (x, -1),
            LodFace::PosZ => (x, 4),
            LodFace::Top => panic!("a covered tile has no tops"),
        }
    };
    let exposed = neighbor(&walls[0]);
    let expected: Vec<_> = walls
        .iter()
        .copied()
        .filter(|q| neighbor(q) == exposed)
        .collect();
    enclosed.retain(|&(_, x, z, _)| (x, z) != exposed);
    set_mirror(&mut h, &enclosed);
    let tickets = h.queue.tickets_issued();
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    for _ in 0..4 {
        let proposal = prepare_publication(&mut h, origin, one).unwrap();
        let key = proposal
            .records()
            .iter()
            .filter_map(TerrainRecord::resource)
            .find(|key| *key.key() == TerrainKey::LodTile(TilePos::new(0, 0)))
            .copied();
        if let Some(key) = key {
            drop(proposal);
            assert!(tile(&h).is_none());
            assert_eq!(
                h.queue.prepared_resource(&key).unwrap().as_ref(),
                &PreparedGeometry::Far(expected)
            );
            publish(&mut h, origin, ClientWorkBudget::try_new(0, 0).unwrap()).unwrap();
            assert_eq!(tile(&h), Some(key));
            assert_eq!(h.queue.tickets_issued(), tickets + 1);
            return;
        }
        h.publisher.commit(&mut h.queue, proposal);
    }
    panic!("a single exposed edge never received its cliff wall");
}

#[test]
fn evicted_cliff_cannot_return_from_an_old_generation() {
    let mut h = limited_scene(41);
    let origin = ChunkPos::new(0, 0);
    let (mut enclosed, _) = enclose_tile(&mut h);
    enclosed.truncate(16);
    set_mirror(&mut h, &enclosed);
    publish(&mut h, origin, ClientWorkBudget::try_new(0, 1).unwrap()).unwrap();
    assert_eq!(h.queue.pending_jobs(), 1);
    h.selection.regenerate(8);
    for _ in 0..4 {
        publish(&mut h, origin, full_budget()).unwrap();
        assert!(tile(&h).is_none());
    }
    assert_eq!(h.queue.retained_resources(), 24);
}
