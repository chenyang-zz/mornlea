//! Internal checks for the checked-overflow branches of the byte
//! accounting. The frozen limits cap `preparation_bytes` far below
//! `usize::MAX`, so an arithmetic overflow of the running charge is
//! unreachable through the public surface; these tests drive the counter
//! directly to pin that both checked points still reject with the typed
//! `Capacity` class and mutate nothing.

use super::*;
use engine::native::contracts::world::Materials;

/// One paired far job with the smallest admitted payload charge.
fn far_job_for(job_id: u64) -> PreparationJob {
    let materials = Materials {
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
    };
    let mut perm = [0u8; 512];
    for (index, entry) in perm.iter_mut().enumerate() {
        *entry = (index % 256) as u8;
    }
    let params = Arc::new(WorldgenParams::try_new(1, materials, perm).expect("params"));
    let key = PreparedResourceKey::try_new(
        SessionEpoch::try_new(1).expect("epoch"),
        Dimension::OVERWORLD,
        TerrainKey::LodTile(TilePos::new(3, 4)),
        1,
        1,
        job_id,
    )
    .expect("checked key");
    let request = OwnedLodRequest::try_new(params, [3, 4], LodStep::Four).expect("request");
    PreparationJob::try_new(key, PreparationPayload::Far(request)).expect("paired far job")
}

/// The admission-side overflow: `try_submit`'s `checked_add` returns the
/// typed `Capacity` rejection with the complete job and leaves the
/// counter, the ticket sequence and the shared-identity set untouched.
#[test]
fn admission_byte_overflow_is_typed_capacity() {
    let mut port = PreparationQueue::new(ClientLimits::try_new().expect("frozen limits"));
    // The impossible-through-the-public-surface state: a running charge
    // one byte away from the address space, set directly instead of
    // allocating it.
    port.charge = usize::MAX;
    let rejection = port
        .try_submit(far_job_for(1))
        .expect_err("the charge overflow rejects admission");
    assert_eq!(rejection.error(), ClientError::Capacity);
    assert_eq!(
        rejection.job().key().job_id().get(),
        1,
        "the whole job is returned"
    );
    assert_eq!(port.tickets_issued(), 0, "no ticket is issued");
    assert_eq!(port.pending_jobs(), 0, "nothing is queued");
    assert_eq!(port.charge(), usize::MAX, "the counter is unchanged");
    assert!(port.shared.is_empty(), "no shared identity is recorded");
}

/// The completion-side overflow: when the running charge cannot own even
/// the native build peak, preparation rejects
/// inside the worker, publishes the typed `Capacity` failure as the
/// result, retains nothing and changes the counter by nothing.
#[test]
fn completion_byte_overflow_is_typed_capacity() {
    let mut port = PreparationQueue::new(ClientLimits::try_new().expect("frozen limits"));
    // A queued unit with a zero payload charge, staged directly so the
    // release step subtracts nothing and the overflow state reaches the
    // completion-side check exactly.
    port.charge = usize::MAX;
    port.pending.push_back(Arc::new(PendingUnit {
        frame_near: false,
        cancelled: false.into(),
        ticket: PreparationTicket::try_new(1).expect("ticket"),
        job: far_job_for(1),
        charge: 0,
        references: Vec::new(),
    }));
    let budget = ClientWorkBudget::try_new(0, 1).expect("budget");
    assert_eq!(port.work(budget), 1, "the unit is consumed");
    let result = port.poll_ready().expect("the typed failure publishes");
    assert_eq!(
        result.outcome(),
        &Err(ClientError::Capacity),
        "the overflow is the typed capacity failure"
    );
    assert_eq!(result.key().job_id().get(), 1, "exact request identity");
    assert_eq!(
        port.charge(),
        usize::MAX,
        "the failed geometry charges nothing"
    );
    assert_eq!(port.retained_resources(), 0, "nothing is retained");
    assert!(port.poll_ready().is_none(), "the queue drains exactly");
}
#[test]
fn released_terrain_does_not_accumulate_freshness_history() {
    let mut queue = PreparationQueue::new(ClientLimits::try_new().expect("limits"));
    let budget = ClientWorkBudget::try_new(0, 1).expect("budget");
    for index in 1..=4097 {
        let mut job = far_job_for(index);
        let tile = [index as i32, 4];
        job.key.key = TerrainKey::LodTile(TilePos::new(tile[0], tile[1]));
        let PreparationPayload::Far(request) = &mut job.payload else {
            unreachable!()
        };
        request.tile = tile;
        let key = *job.key();
        queue.try_submit(job).expect("admission");
        queue.work(budget);
        queue.poll_ready().expect("delivery");
        queue.forget(&key).expect("retirement");
        assert!(
            queue.high_water.is_empty(),
            "retired ownership must release freshness metadata"
        );
    }
}

#[test]
fn newer_mark_survives_forget_until_older_pending_work_releases() {
    let mut queue = PreparationQueue::new(ClientLimits::try_new().expect("limits"));
    let mut newer = far_job_for(2);
    newer.key.generation = 2;
    let key = *newer.key();
    queue.try_submit(newer).expect("newer admission");
    queue.try_submit(far_job_for(1)).expect("older admission");
    queue.work(ClientWorkBudget::try_new(0, 1).expect("single work"));
    queue.poll_ready().expect("newer delivery");
    queue.forget(&key).expect("newer retirement");
    assert_eq!(queue.high_water.len(), 1);
    queue.work(ClientWorkBudget::try_new(0, 1).expect("older work"));
    assert!(queue.poll_ready().is_none());
    assert!(queue.high_water.is_empty());
}

fn near_job(registry: &Arc<MeshRegistry>, id: u64, section: u8) -> PreparationJob {
    let key = PreparedResourceKey::try_new(
        SessionEpoch::try_new(1).unwrap(),
        Dimension::OVERWORLD,
        TerrainKey::Section(SectionKey::try_new(ChunkPos::new(1, 2), section).unwrap()),
        id,
        1,
        id,
    )
    .unwrap();
    let mut blocks: Box<[u16; 110592]> = vec![0; 110592].into_boxed_slice().try_into().unwrap();
    if section.is_multiple_of(2) {
        blocks[13 * 4096 + 512 + usize::from(section)] = 2;
    }
    let payload = OwnedMeshView::try_new(
        blocks,
        [false; 9],
        Box::new([[0; 256]; 9]),
        MIN_Y + 16 * i32::from(section),
        Arc::clone(registry),
    )
    .unwrap();
    PreparationJob::try_new(key, PreparationPayload::Near(payload)).unwrap()
}

fn finish_jobs(queue: &mut PreparationQueue, mut remaining: u16) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(10);
    while remaining > 0 {
        assert!(Instant::now() < deadline, "worker did not make progress");
        let retired = queue.work(ClientWorkBudget::try_new(0, remaining.min(3)).unwrap());
        assert!(retired <= remaining.min(3));
        if retired == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        remaining -= retired;
    }
}

#[test]
fn parallel_batches_preserve_budget_geometry_delivery_order_and_retirement() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let mut queue = PreparationQueue::new(limits).parallel_near(true);
    let mut expected = Vec::new();
    for section in 0..9 {
        let job = near_job(&registry, 1 + u64::from(section), section);
        let key = *job.key();
        let geometry = native::NativePreparation::new_streaming()
            .build_streaming(&key, job.payload(), limits.preparation_bytes())
            .unwrap();
        let ticket = queue.try_submit(job).unwrap();
        expected.push((ticket, key, geometry));
    }
    let idle = ClientWorkBudget::try_new(0, 0).unwrap();
    let before = queue.charge();
    assert_eq!(queue.work(idle), 0);
    assert_eq!(queue.charge(), before);
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 5).unwrap()), 0);
    assert_eq!(queue.pending_jobs(), 9);
    assert!(queue.charge() > before);
    assert!(queue.charge() <= limits.preparation_bytes());
    assert_eq!(queue.work(idle), 0);
    assert!(queue.poll_ready().is_none());

    finish_jobs(&mut queue, 9);
    for (ticket, key, geometry) in expected {
        let result = queue.poll_ready().unwrap();
        assert_eq!(result.ticket(), ticket);
        assert_eq!(result.key(), &key);
        assert_eq!(result.outcome().as_deref(), Ok(&geometry));
        assert_eq!(queue.prepared_resource(&key).unwrap().as_ref(), &geometry);
    }
    assert!(queue.poll_ready().is_none());
    assert_eq!(queue.pending_jobs(), 0);
    let charge = queue.charge();
    let epoch = SessionEpoch::try_new(1).unwrap();
    assert_eq!(queue.invalidate(epoch).bytes_released(), charge as u64);
    assert_eq!(queue.charge(), 0);
}

#[test]
fn discarding_far_work_preserves_running_and_queued_sections_in_order() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    let first = queue.try_submit(near_job(&registry, 1, 0)).unwrap();
    let far = far_job_for(2);
    let far_key = *far.key();
    queue.try_submit(far).unwrap();
    let last = queue.try_submit(near_job(&registry, 3, 2)).unwrap();
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 1).unwrap()), 0);
    let charge = queue.charge();

    queue.discard_far_work();
    assert!(!queue.owns_key(&far_key));
    assert!(queue.charge() < charge);
    assert_eq!(queue.pending_jobs(), 2);
    finish_jobs(&mut queue, 2);
    for ticket in [first, last] {
        let result = queue.poll_ready().unwrap();
        assert_eq!(result.ticket(), ticket);
        assert_eq!(result.into_outcome().unwrap().quads(), 6);
    }
    assert!(queue.poll_ready().is_none());
}

#[test]
fn parallel_batch_discards_superseded_completion_and_releases_pending_work() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    for (id, section) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
        queue.try_submit(near_job(&registry, id, section)).unwrap();
    }
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 3).unwrap()), 0);
    queue.try_submit(near_job(&registry, 5, 0)).unwrap();
    finish_jobs(&mut queue, 3);
    assert_eq!(queue.poll_ready().unwrap().key().job_id().get(), 2);
    let charged = queue.charge();
    let report = queue.invalidate(SessionEpoch::try_new(1).unwrap());
    assert_eq!(report.results_stale(), 1);
    assert_eq!(report.jobs_cancelled(), 2);
    assert_eq!(report.bytes_released(), charged as u64);
    assert_eq!(queue.charge(), 0);
    assert!(queue.poll_ready().is_none());
}

#[test]
fn cancelled_neighbor_snapshot_keeps_its_charge_and_previous_geometry_until_reclaimed() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    queue.try_submit(near_job(&registry, 1, 0)).unwrap();
    finish_jobs(&mut queue, 1);
    let previous = *queue.poll_ready().unwrap().key();
    let update = near_job(&registry, 2, 0);
    let key = *update.key();
    queue.try_submit(update).unwrap();
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 1).unwrap()), 0);
    let charge = queue.charge();
    queue.cancel_pending(&key);
    assert_eq!(queue.charge(), charge);
    assert!(queue.owns_key(&key));
    finish_jobs(&mut queue, 1);
    assert!(queue.charge() < charge);
    assert!(!queue.owns_key(&key));
    assert!(queue.poll_ready().is_none());
    assert_eq!(queue.prepared_resource(&previous).unwrap().quads(), 6);
    queue.try_submit(near_job(&registry, 3, 0)).unwrap();
    queue.cancel_pending(&key);
    finish_jobs(&mut queue, 1);
    assert_eq!(queue.poll_ready().unwrap().key().job_id().get(), 3);
}

#[test]
fn cancellation_after_completion_releases_the_undelivered_geometry() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    let job = near_job(&registry, 1, 0);
    let key = *job.key();
    queue.try_submit(job).unwrap();
    finish_jobs(&mut queue, 1);
    assert_eq!(queue.completed_results(), 1);
    let charged = queue.charge();
    queue.cancel_pending(&key);
    assert!(queue.poll_ready().is_none());
    assert!(queue.charge() < charged);
    assert_eq!(
        queue.prepared_resource(&key),
        Err(ClientError::InvalidInput)
    );
}

#[test]
fn invalidation_joins_workers_without_waiting_for_a_result_consumer() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    for section in 0..12 {
        queue
            .try_submit(near_job(&registry, 1 + u64::from(section), section))
            .unwrap();
    }
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 12).unwrap()), 0);
    let charge = queue.charge();
    let epoch = SessionEpoch::try_new(1).unwrap();
    let report = queue.invalidate(epoch);
    assert_eq!(report.jobs_cancelled(), 12);
    assert_eq!(report.bytes_released(), charge as u64);
    assert_eq!(queue.invalidate(epoch).bytes_released(), 0);
    assert!(queue.poll_ready().is_none());
    assert_eq!(queue.owned_keys().count(), 0);
    let mut newer = near_job(&registry, 13, 0);
    newer.key.epoch = SessionEpoch::try_new(2).unwrap();
    queue.try_submit(newer).unwrap();
    finish_jobs(&mut queue, 1);
    assert_eq!(queue.poll_ready().unwrap().key().epoch().get(), 2);
}

#[test]
fn parallel_preparation_does_not_spend_reserved_input_bytes_on_extra_scratch() {
    // Three snapshots and a single scratch plus one destination fit. Keeping
    // all worker destinations and scratches at once would exceed this cap.
    let limits = ClientLimits::try_new_with(1, 1, 1, 1, 1, 1, 1, 3, 3, 3 << 20, 1, 1).unwrap();
    let mut queue = PreparationQueue::new(limits).parallel_near(true);
    let registry = crate::runtime_data::mesh_registry().unwrap();
    for section in 0..3 {
        queue
            .try_submit(near_job(&registry, 1 + u64::from(section), section))
            .unwrap();
    }
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 3).unwrap()), 3);
    for expected in [6, 0, 6] {
        assert_eq!(
            queue.poll_ready().unwrap().into_outcome().unwrap().quads(),
            expected
        );
    }
    assert!(queue.charge() <= limits.preparation_bytes());
}

#[test]
fn batched_admission_preserves_owned_summaries_and_reclaims_forgotten_keys() {
    use crate::presentation::family_terrain::TerrainPublisher;

    let limits = ClientLimits::try_new().unwrap();
    let mut publisher = TerrainPublisher::try_new().unwrap();
    let mut queue = PreparationQueue::new(limits);
    let registry = crate::runtime_data::mesh_registry().unwrap();
    {
        let mut batch = publisher.near_admissions(&mut queue);
        batch.submit(near_job(&registry, 1, 0)).unwrap();
        batch.submit(near_job(&registry, 2, 1)).unwrap();
    }
    assert_eq!(publisher.summary_slots(), 2);
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 2).unwrap()), 2);
    let first = queue.poll_ready().unwrap();
    queue.forget(first.key()).unwrap();
    {
        let mut batch = publisher.near_admissions(&mut queue);
        batch.submit(near_job(&registry, 3, 2)).unwrap();
        batch.submit(near_job(&registry, 4, 3)).unwrap();
    }
    // The undrained result and both new admissions are still owned.
    assert_eq!(publisher.summary_slots(), 3);
    assert_eq!(queue.poll_ready().unwrap().key().job_id().get(), 2);
    assert_eq!(queue.pending_jobs(), 2);
}

#[test]
fn cancelled_refresh_releases_its_reservation_without_retiring_the_source() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let limits = ClientLimits::try_new_with(1, 1, 1, 1, 1, 1, 1, 1, 1, 3 << 20, 1, 1).unwrap();
    let mut queue = PreparationQueue::new(limits);
    let one = ClientWorkBudget::try_new(0, 1).unwrap();
    queue.try_submit(near_job(&registry, 1, 0)).unwrap();
    queue.work(one);
    let old = *queue.poll_ready().unwrap().key();
    let original = queue.prepared_resource(&old).unwrap();
    let charge = queue.charge();
    for id in 2..=4 {
        let job = near_job(&registry, id, 0);
        let key = *job.key();
        queue.submit_for_frame(job, &[old]).unwrap();
        assert_eq!(queue.pending_jobs() + queue.retained_resources(), 1);
        assert!(queue.prepared_resource(&old).is_ok());
        assert_eq!(
            queue.try_submit(far_job_for(id)).unwrap_err().error(),
            ClientError::Capacity
        );
        if id > 2 {
            queue.work(one);
            assert_eq!(queue.completed_results() + queue.retained_resources(), 1);
        }
        if id == 4 {
            queue.poll_ready().unwrap();
            assert!(queue.prepared_resource(&key).is_ok());
        }
        queue.cancel_pending(&key);
        queue.work(one);
        assert!(queue.poll_ready().is_none());
        assert!(queue.prepared_resource(&key).is_err());
        assert!(Arc::ptr_eq(
            &original,
            &queue.prepared_resource(&old).unwrap()
        ));
        assert_eq!(queue.charge(), charge);
        assert_eq!(queue.retained_resources(), 1);
    }
    queue
        .submit_for_frame(near_job(&registry, 5, 0), &[old])
        .unwrap();
    queue.forget(&old).unwrap();
    assert_eq!(queue.pending_jobs() + queue.retained_resources(), 1);
    queue.work(one);
    let current = *queue.poll_ready().unwrap().key();
    assert!(queue.prepared_resource(&current).is_ok());
    queue
        .submit_for_frame(near_job(&registry, 6, 0), &[current])
        .unwrap();
    let charge = queue.charge();
    assert_eq!(
        queue.invalidate(old.epoch()).bytes_released(),
        charge as u64
    );
    assert_eq!(queue.retained_resources(), 0);
    assert_eq!(queue.charge(), 0);
}

#[test]
fn refresh_does_not_spend_memory_taken_by_an_earlier_far_build() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let first = near_job(&registry, 1, 0);
    let far = far_job_for(1);
    let near_input = first.payload().owned_bytes() + registry_allocation(&registry);
    let far_input = far.payload().owned_bytes() + size_of::<WorldgenParams>();
    let peak = native::NEAR_SCRATCH_BYTES
        + 1
        + PreparedGeometry::MAX_SECTION_QUADS * size_of::<MeshQuad>();
    let bytes = near_input + far_input + peak + 1 + 6 * size_of::<MeshQuad>();
    let limits = ClientLimits::try_new_with(1, 1, 1, 1, 1, 1, 1, 2, 2, bytes, 1, 1).unwrap();
    let mut queue = PreparationQueue::new(limits).parallel_near(true);
    queue.try_submit(first).unwrap();
    finish_jobs(&mut queue, 1);
    let old = *queue.poll_ready().unwrap().key();
    queue.try_submit(far).unwrap();
    if let Err(rejected) = queue.submit_for_frame(near_job(&registry, 2, 0), &[old]) {
        assert_eq!(rejected.error(), ClientError::Capacity);
    }
    queue.work(ClientWorkBudget::try_new(0, 2).unwrap());
    let result = queue.poll_ready().unwrap();
    assert!(matches!(result.key().key(), TerrainKey::LodTile(_)));
    assert!(result.outcome().is_ok());
    assert!(
        queue.poll_ready().is_none(),
        "a blocked refresh must not fail the frame"
    );
    assert_eq!(queue.pending_jobs(), 0);
    assert_eq!(queue.retained_resources(), 2);
    assert_eq!(queue.prepared_resource(&old).unwrap().quads(), 6);
    assert!(queue.charge() <= bytes);

    queue.forget(result.key()).unwrap();
    queue.discard_far_work();
    queue
        .submit_for_frame(near_job(&registry, 3, 0), &[old])
        .unwrap();
    finish_jobs(&mut queue, 1);
    let next = queue.poll_ready().unwrap();
    assert_eq!(next.outcome().as_ref().unwrap().quads(), 6);
    assert_eq!(queue.prepared_resource(&old).unwrap().quads(), 6);
}

#[test]
fn refresh_reuses_warm_scratch_or_releases_an_idle_worker() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let input = near_job(&registry, 1, 0).payload().owned_bytes() + registry_allocation(&registry);
    let output = 1 + PreparedGeometry::MAX_SECTION_QUADS * size_of::<MeshQuad>();
    let original = 1 + 6 * size_of::<MeshQuad>();
    for (parallel, scratch, extra) in [
        (false, native::NEAR_SCRATCH_BYTES, original),
        (true, native::STREAMING_SCRATCH_BYTES, original),
        (true, native::STREAMING_SCRATCH_BYTES, 0),
    ] {
        let bytes = input + scratch + output + extra;
        let limits = ClientLimits::try_new_with(1, 1, 1, 1, 1, 1, 1, 1, 1, bytes, 1, 1).unwrap();
        let mut queue = PreparationQueue::new(limits).parallel_near(parallel);
        queue.try_submit(near_job(&registry, 1, 0)).unwrap();
        finish_jobs(&mut queue, 1);
        let old = *queue.poll_ready().unwrap().key();
        assert_eq!(queue.charge(), scratch + original);
        queue
            .submit_for_frame(near_job(&registry, 2, 0), &[old])
            .unwrap();
        finish_jobs(&mut queue, 1);
        let result = queue.poll_ready().unwrap();
        assert_eq!(result.outcome().as_ref().unwrap().quads(), 6);
        assert!(queue.prepared_resource(&old).is_ok());
        queue.forget(&old).unwrap();
        assert_eq!(queue.retained_resources(), 1);
        assert_eq!(queue.prepared_resource(result.key()).unwrap().quads(), 6);
        assert!(queue.charge() <= bytes);
    }
}
