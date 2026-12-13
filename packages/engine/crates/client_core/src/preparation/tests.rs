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
    port.pending.push_back(PendingUnit {
        ticket: PreparationTicket::try_new(1).expect("ticket"),
        job: far_job_for(1),
        charge: 0,
        references: Vec::new(),
    });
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

#[test]
fn parallel_batches_preserve_budget_geometry_delivery_order_and_retirement() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let mut serial = PreparationQueue::new(limits);
    let mut parallel = PreparationQueue::new(limits).parallel_near(true);
    for section in 0..9 {
        let job = near_job(&registry, 1 + u64::from(section), section);
        let ticket = serial.try_submit(job.clone()).unwrap();
        assert_eq!(parallel.try_submit(job).unwrap(), ticket);
    }
    let mut delivered = 0;
    for allowance in [0, 5, 4] {
        let budget = ClientWorkBudget::try_new(0, allowance).unwrap();
        assert_eq!(serial.work(budget), allowance);
        assert_eq!(parallel.work(budget), allowance);
        assert_eq!(parallel.charge(), serial.charge());
        for _ in 0..allowance {
            let expected = serial.poll_ready().unwrap();
            let result = parallel.poll_ready().unwrap();
            delivered += 1;
            assert_eq!(result.ticket(), expected.ticket());
            assert_eq!(result.key().job_id().get(), delivered);
            assert_eq!(result.key(), expected.key());
            assert_eq!(result.outcome(), expected.outcome());
            let held = parallel.prepared_resource(result.key()).unwrap();
            assert_eq!(held.quads(), if delivered % 2 == 1 { 6 } else { 0 });
        }
        assert!(parallel.poll_ready().is_none());
        assert_eq!(parallel.pending_jobs(), 9 - delivered as usize);
    }
    let epoch = SessionEpoch::try_new(1).unwrap();
    assert_eq!(parallel.invalidate(epoch), serial.invalidate(epoch));
    assert_eq!(parallel.charge(), 0);
}

#[test]
fn parallel_batch_discards_superseded_completion_and_releases_pending_work() {
    let registry = crate::runtime_data::mesh_registry().unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap()).parallel_near(true);
    for (id, section) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
        queue.try_submit(near_job(&registry, id, section)).unwrap();
    }
    assert_eq!(queue.work(ClientWorkBudget::try_new(0, 3).unwrap()), 3);
    queue.try_submit(near_job(&registry, 5, 0)).unwrap();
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
