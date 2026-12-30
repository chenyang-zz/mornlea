pub(crate) fn prepared_projection_goals(
    wanted: std::collections::BTreeSet<super::ChunkKey>,
) -> super::SourceGoals {
    super::SourceGoals {
        force: false,
        last_inputs: Some(super::SourceInputs::default()),
        wanted,
        ..super::SourceGoals::default()
    }
}

use super::super::publication_project::wanted_square;
use super::owners::{owner_want_distance, rank_keys};
use super::*;

fn key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}

type Facts = (bool, bool, Dimension, ChunkPos, u8, BTreeMap<ChunkKey, i64>);

fn facts(
    player: bool,
    active: bool,
    dimension: Dimension,
    center: (i32, i32),
    radius: u8,
    pending: &[(ChunkKey, i64)],
) -> Facts {
    (
        player,
        active,
        dimension,
        ChunkPos::new(center.0, center.1),
        radius,
        pending.iter().copied().collect(),
    )
}

fn want(owner: &Facts, key: ChunkKey) -> Option<i64> {
    owner_want_distance(owner.0, owner.1, owner.2, owner.3, owner.4, &owner.5, &key)
}

#[test]
fn declared_zero_radius_selects_the_server_bound() {
    assert_eq!(effective_radius(0, 8), 8);
    assert_eq!(effective_radius(3, 8), 4);
    assert_eq!(effective_radius(200, 8), 8);
}

#[test]
fn shared_keys_rank_by_the_closest_wanting_owner() {
    let dimension = Dimension::OVERWORLD;
    let near = facts(true, true, dimension, (0, 0), 8, &[]);
    let far = facts(true, true, dimension, (10, 10), 8, &[]);
    let first = key(dimension, 1, 0);
    let corner = key(dimension, 9, 9);
    let ranked = rank_keys([first, corner].into_iter().map(|key| {
        let distance = [&near, &far]
            .into_iter()
            .filter_map(|owner| want(owner, key))
            .min()
            .expect("one wanting owner");
        (distance, key)
    }));
    assert_eq!(ranked, vec![first, corner]);
}

#[test]
fn pending_companions_rank_only_retained_keys() {
    let dimension = Dimension::OVERWORLD;
    let retained = key(dimension, 2, 0);
    let pending = facts(false, false, dimension, (0, 0), 1, &[(retained, 4)]);
    assert_eq!(want(&pending, retained), Some(4));
    assert_eq!(want(&pending, key(dimension, 1, 0)), None);
}

#[test]
fn square_membership_is_inclusive_at_corners() {
    let dimension = Dimension::OVERWORLD;
    let owner = facts(true, true, dimension, (0, 0), 1, &[]);
    assert_eq!(want(&owner, key(dimension, 1, 1)), Some(2));
    assert_eq!(want(&owner, key(dimension, 1, 2)), None);
}

#[test]
fn other_dimension_keys_need_retained_pending_entries() {
    let overworld = Dimension::OVERWORLD;
    let depths = Dimension::DEPTHS;
    let owner = facts(true, true, overworld, (0, 0), 4, &[]);
    assert_eq!(want(&owner, key(depths, 0, 0)), None);
    let cross = key(depths, 30, 40);
    let pending = facts(true, false, overworld, (0, 0), 4, &[(cross, 9)]);
    assert_eq!(want(&pending, cross), Some(9));
}

#[test]
fn full_radius_distances_rank_without_clipping() {
    let dimension = Dimension::OVERWORLD;
    let owner = facts(true, true, dimension, (0, 0), 33, &[]);
    assert_eq!(want(&owner, key(dimension, 33, 0)), Some(1089));
    assert_eq!(want(&owner, key(dimension, 33, 33)), Some(2178));
    assert_eq!(want(&owner, key(dimension, 34, 0)), None);
}

#[test]
fn shared_checked_square_bounds_and_refusals() {
    let dimension = Dimension::OVERWORLD;
    let full = wanted_square(dimension, ChunkPos::new(0, 0), 33).expect("physical square");
    assert_eq!(full.len(), 4489);
    let near = full
        .iter()
        .filter(|key| key.pos.x().abs() <= 1 && key.pos.z().abs() <= 1)
        .count();
    assert_eq!(near, 9);
    assert!(wanted_square(dimension, ChunkPos::new(i32::MAX, 0), 33).is_err());
    assert!(wanted_square(dimension, ChunkPos::new(i32::MIN, i32::MIN), 1).is_err());
}

#[test]
fn fifo_queue_dedups_and_drops_now_unwanted_keys() {
    let dimension = Dimension::OVERWORLD;
    let mut goals = SourceGoals::default();
    assert!(goals.force);
    goals.enqueue(key(dimension, 1, 0));
    goals.enqueue(key(dimension, 1, 0));
    goals.enqueue(key(dimension, 2, 0));
    assert_eq!(goals.pending.len(), 2);
    assert_eq!(goals.queued.len(), 2);
    goals.wanted.insert(key(dimension, 2, 0));
    goals.retain_wanted();
    assert_eq!(goals.pending.len(), 1);
    assert_eq!(goals.queued.len(), 1);
}

fn player_owner(
    active: bool,
    dimension: Dimension,
    center: (i32, i32),
    radius: u8,
    pending: &[(ChunkKey, i64)],
) -> SourceOwner {
    SourceOwner {
        key: OwnerKey::Player(SessionKey::from_raw(1).expect("session key")),
        active,
        dimension,
        center: ChunkPos::new(center.0, center.1),
        radius,
        pending: pending.iter().copied().collect(),
    }
}

#[test]
fn publication_subscription_scopes_one_player() {
    let first = SessionKey::from_raw(1).unwrap();
    let second = SessionKey::from_raw(2).unwrap();
    let cross = key(Dimension::DEPTHS, 3, 0);
    let mut other = player_owner(true, Dimension::OVERWORLD, (20, 0), 0, &[]);
    other.key = OwnerKey::Player(second);
    let mut companion = player_owner(true, Dimension::OVERWORLD, (30, 0), 1, &[]);
    let mut bytes = [0; 16];
    bytes[0] = 3;
    bytes[6] = 64;
    bytes[8] = 128;
    companion.key = OwnerKey::Companion(domain::CompanionId::try_from_bytes(bytes).unwrap());
    let inputs = SourceInputs {
        owners: vec![
            player_owner(false, Dimension::OVERWORLD, (2, 0), 1, &[(cross, 1)]),
            other,
            companion,
        ],
    };
    let (center, wanted) = inputs.player_subscription(first).unwrap().unwrap();
    assert_eq!(center, key(Dimension::OVERWORLD, 2, 0));
    let expected: BTreeSet<_> = [
        key(Dimension::OVERWORLD, 1, -1),
        key(Dimension::OVERWORLD, 1, 0),
        key(Dimension::OVERWORLD, 1, 1),
        key(Dimension::OVERWORLD, 2, -1),
        key(Dimension::OVERWORLD, 2, 0),
        key(Dimension::OVERWORLD, 2, 1),
        key(Dimension::OVERWORLD, 3, -1),
        key(Dimension::OVERWORLD, 3, 0),
        key(Dimension::OVERWORLD, 3, 1),
        cross,
    ]
    .into_iter()
    .collect();
    assert_eq!(wanted, expected);
    assert_eq!(
        inputs.player_subscription(second).unwrap(),
        Some((
            key(Dimension::OVERWORLD, 20, 0),
            [key(Dimension::OVERWORLD, 20, 0)].into_iter().collect()
        ))
    );
    assert_eq!(
        inputs
            .player_subscription(SessionKey::from_raw(3).unwrap())
            .unwrap(),
        None
    );
    assert_eq!(inputs.wanted().unwrap().len(), 20);
}

#[test]
fn publication_subscription_checks_count_bound() {
    let session = SessionKey::from_raw(1).unwrap();
    let pending: Vec<_> = (0..89)
        .map(|x| (key(Dimension::DEPTHS, x, 0), i64::from(x) * i64::from(x)))
        .collect();
    let bounded = SourceInputs {
        owners: vec![player_owner(
            false,
            Dimension::OVERWORLD,
            (0, 0),
            95,
            &pending,
        )],
    };
    let (center, wanted) = bounded.player_subscription(session).unwrap().unwrap();
    assert_eq!(center, key(Dimension::OVERWORLD, 0, 0));
    assert_eq!(wanted.len(), 36570);
    assert!(wanted.contains(&key(Dimension::OVERWORLD, -95, -95)));
    assert!(wanted.contains(&key(Dimension::OVERWORLD, 95, 95)));
    assert!(wanted.contains(&key(Dimension::DEPTHS, 88, 0)));
    let excessive = SourceInputs {
        owners: vec![player_owner(true, Dimension::OVERWORLD, (0, 0), 96, &[])],
    };
    assert_eq!(
        excessive.player_subscription(session),
        Err(ServerError::Capacity {
            resource: Resource::ChunkWants,
            limit: 36660,
            observed: 37249,
        })
    );
}

#[test]
fn publication_subscription_checked_geometry() {
    let inputs = SourceInputs {
        owners: vec![player_owner(
            false,
            Dimension::OVERWORLD,
            (i32::MAX, 0),
            1,
            &[],
        )],
    };
    assert_eq!(
        inputs.player_subscription(SessionKey::from_raw(1).unwrap()),
        Err(ServerError::InvalidInput {
            field: "source_acquisition_geometry"
        })
    );
    assert_eq!(
        inputs
            .player_subscription(SessionKey::from_raw(2).unwrap())
            .unwrap(),
        None
    );
}

#[test]
fn whole_want_union_respects_the_aggregate_ceiling() {
    let dimension = Dimension::OVERWORLD;
    let bounded = SourceInputs {
        owners: (0..8)
            .map(|i| player_owner(true, dimension, (i * 100, 0), 33, &[]))
            .collect(),
    };
    assert_eq!(bounded.wanted().expect("bounded union").len(), 8 * 4489);
    let excessive = SourceInputs {
        owners: (0..9)
            .map(|i| player_owner(true, dimension, (i * 100, 0), 33, &[]))
            .collect(),
    };
    assert!(matches!(
        excessive.wanted(),
        Err(ServerError::Capacity {
            resource: Resource::ChunkWants,
            limit: 36_660,
            ..
        })
    ));
}

#[test]
fn pending_players_keep_the_anchor_square_and_cross_dimension_keys() {
    let overworld = Dimension::OVERWORLD;
    let depths = Dimension::DEPTHS;
    let cross = key(depths, 10, 0);
    let inputs = SourceInputs {
        owners: vec![player_owner(false, overworld, (0, 0), 1, &[(cross, 100)])],
    };
    let wanted = inputs.wanted().expect("union");
    assert_eq!(wanted.len(), 10);
    assert!(wanted.contains(&cross));
    assert!(wanted.contains(&key(overworld, 1, 1)));
}

#[test]
fn unloading_rewant_keeps_the_resident_generation() {
    use super::super::acquisition::AcquisitionState;
    let dimension = Dimension::OVERWORLD;
    let target = key(dimension, 3, 4);
    let mut acquisition = AcquisitionState::default();
    acquisition.enable();
    acquisition
        .replace_wants([target].into())
        .expect("initial want");
    acquisition.reserve_load(target).expect("reserve");
    acquisition.installed(target, 9, 9, false, false, None);
    let ready = acquisition.facts(target).expect("ready record");
    assert_eq!(ready.phase, LiveChunkPhase::Ready);
    acquisition.replace_wants(BTreeSet::new()).expect("unwant");
    let unloading = acquisition.facts(target).expect("retained body");
    assert_eq!(unloading.phase, LiveChunkPhase::Unloading);
    assert_eq!(unloading.generation, ready.generation);
    assert_eq!(unloading.revision, 9);
    acquisition.replace_wants([target].into()).expect("rewant");
    let rewanted = acquisition.facts(target).expect("rewanted record");
    assert_eq!(rewanted.phase, LiveChunkPhase::Ready);
    assert_eq!(rewanted.generation, ready.generation);
}

#[test]
fn late_input_change_carries_force_without_a_second_reconcile() {
    let dimension = Dimension::OVERWORLD;
    let settled = SourceInputs::default();
    let mut goals = SourceGoals {
        force: false,
        wanted: [key(dimension, 0, 0)].into(),
        last_inputs: Some(settled.clone()),
        ..SourceGoals::default()
    };
    let changed = SourceInputs {
        owners: vec![player_owner(true, dimension, (0, 0), 1, &[])],
    };
    goals.carry_force(&changed);
    assert!(goals.force);
    assert_eq!(goals.wanted.len(), 1);
    goals.force = false;
    goals.carry_force(&settled);
    assert!(!goals.force);
}

#[test]
fn final_prune_uses_scalar_membership_without_full_union() {
    let dimension = Dimension::OVERWORLD;
    let depths = Dimension::DEPTHS;
    let cross = key(depths, 10, 0);
    let corner = key(dimension, 1, 1);
    let outside = key(dimension, 3, 3);
    let final_inputs = SourceInputs {
        owners: vec![player_owner(false, dimension, (0, 0), 1, &[(cross, 100)])],
    };
    let mut goals = SourceGoals {
        force: false,
        last_inputs: Some(final_inputs.clone()),
        wanted: [cross, corner, outside].into(),
        queued: [cross, corner, outside].into(),
        pending: VecDeque::from(vec![cross, corner, outside]),
        ..SourceGoals::default()
    };
    goals.prune_unstarted(&final_inputs);
    assert!(goals.queued.contains(&cross));
    assert!(goals.queued.contains(&corner));
    assert!(!goals.queued.contains(&outside));
    assert_eq!(goals.pending.len(), 2);
    goals.carry_force(&final_inputs);
    assert!(!goals.force);
    let changed = SourceInputs {
        owners: vec![player_owner(true, dimension, (5, 0), 1, &[])],
    };
    goals.carry_force(&changed);
    assert!(goals.force);
}

#[test]
fn quiet_fresh_missing_never_reconciles_or_retries_failed_keys() {
    use super::super::contracts::{Operation, ServerLimits};
    let dimension = Dimension::OVERWORLD;
    let failed_key = key(dimension, 2, 0);
    let missing_key = key(dimension, 5, 0);
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 128, 64, 16, 32, 1_048_576).expect("limits"),
        42,
    )
    .expect("authority");
    state.enable_live_chunks().expect("live chunks");
    state
        .replace_chunk_wants([failed_key].into())
        .expect("want");
    let reservation = state.reserve_chunk_load(failed_key).expect("reserve");
    state
        .abort_chunk_load(
            reservation,
            ServerError::Io {
                operation: Operation::Load,
                kind: std::io::ErrorKind::NotFound,
            },
        )
        .expect("abort");
    assert_eq!(
        state.live_chunk_facts(failed_key).map(|facts| facts.phase),
        Some(LiveChunkPhase::Failed)
    );
    let mut goals = SourceGoals {
        force: false,
        last_inputs: Some(SourceInputs::default()),
        wanted: [failed_key, missing_key].into(),
        ..SourceGoals::default()
    };
    goals.fresh_missing.push(missing_key);
    goals.enqueue(failed_key);
    let players = SourcePlayerBook::default();
    let companions = SourceCompanionBook::default();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    goals
        .reconcile(&mut context, &players, &companions)
        .expect("quiet reconcile");
    assert!(!goals.force);
    assert_eq!(goals.pending.len(), 1);
    assert_eq!(goals.queued.len(), 1);
    assert_eq!(
        context
            .source_chunk_facts(failed_key)
            .map(|facts| facts.phase),
        Some(LiveChunkPhase::Failed)
    );
}

#[test]
fn quiet_missing_queues_generation_behind_existing_fifo_without_failed_retry() {
    use super::super::acquisition::AcquiredChunkEvent;
    use super::super::contracts::{ChunkRequestId, Operation, ServerLimits};

    let dimension = Dimension::OVERWORLD;
    let failed_key = key(dimension, 2, 0);
    let missing_key = key(dimension, 5, 0);
    let older_key = key(dimension, 7, 0);
    let wanted = BTreeSet::from([failed_key, missing_key, older_key]);
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 128, 64, 16, 32, 1_048_576).expect("limits"),
        42,
    )
    .expect("authority");
    state.enable_live_chunks().expect("live chunks");
    state.replace_chunk_wants(wanted.clone()).expect("want");
    let failed = state
        .reserve_chunk_load(failed_key)
        .expect("failed reserve");
    state
        .abort_chunk_load(
            failed,
            ServerError::Io {
                operation: Operation::Load,
                kind: std::io::ErrorKind::PermissionDenied,
            },
        )
        .expect("typed failure");
    let missing = state
        .reserve_chunk_load(missing_key)
        .expect("missing reserve");
    let request = ChunkRequestId::try_new(1).expect("request");
    state.bind_chunk_load(missing, request).expect("bind");
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key: missing_key,
            generation: missing.generation(),
            request,
            result: Ok(None),
        })
        .expect("prepared missing completion");
    let inputs = SourceInputs::default();
    let mut goals = SourceGoals {
        force: false,
        last_inputs: Some(inputs.clone()),
        wanted,
        ..SourceGoals::default()
    };
    goals.enqueue(older_key);
    let players = SourcePlayerBook::default();
    let companions = SourceCompanionBook::default();
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());

    context.set_source_completion_wants(goals.wanted.clone());
    assert_eq!(context.apply_live_acquisition().applied, 1);
    goals.after_acquire(&mut context).expect("fresh missing");
    goals
        .reconcile(&mut context, &players, &companions)
        .expect("quiet generation enqueue");
    assert!(!goals.force);
    assert_eq!(goals.last_inputs.as_ref(), Some(&inputs));
    assert_eq!(goals.pending, VecDeque::from([older_key, missing_key]));
    assert_eq!(goals.queued, BTreeSet::from([older_key, missing_key]));
    assert!(!goals.queued.contains(&failed_key));
    let retained = context
        .source_chunk_facts(failed_key)
        .expect("retained failure");
    assert_eq!(retained.phase, LiveChunkPhase::Failed);
    assert_eq!(retained.generation, failed.generation());
    assert!(retained.wanted);
    let pending = context
        .source_chunk_facts(missing_key)
        .expect("generation candidate");
    assert_eq!(pending.phase, LiveChunkPhase::NeedsGeneration);
    assert_eq!(pending.generation, missing.generation());

    goals.fresh_missing.push(missing_key);
    goals
        .reconcile(&mut context, &players, &companions)
        .expect("duplicate candidate stays quiet");
    assert!(!goals.force);
    assert_eq!(goals.pending, VecDeque::from([older_key, missing_key]));
    assert_eq!(goals.queued, BTreeSet::from([older_key, missing_key]));
}

#[test]
fn saturated_load_lanes_do_not_starve_queued_generation() {
    use super::super::acquisition::AcquiredChunkEvent;
    use super::super::chunk_driver::ChunkDriver;
    use super::super::contracts::{
        ChunkRequestId, Deadline, DiskBackend, LoadedValue, Operation, SaveCompletion, SaveKey,
        SaveRequest, SaveTicket, ServerLimits, StoreHandle, StoreLimits, StoreLimitsParts,
        WorkerLifecycle,
    };
    use super::super::generation_worker::GenerationPool;
    use crate::store::mailbox::StoreMailbox;
    use crate::store::scheduler::{AutosaveScheduler, SchedulerConfig};
    use std::time::{Duration, Instant};

    struct MissingDisk;
    impl DiskBackend for MissingDisk {
        fn load(&mut self, _: SaveKey) -> Result<LoadedValue, ServerError> {
            Err(ServerError::Io {
                operation: Operation::Load,
                kind: std::io::ErrorKind::NotFound,
            })
        }
        fn write(&mut self, ticket: SaveTicket, request: SaveRequest) -> SaveCompletion {
            SaveCompletion {
                ticket,
                snapshots: request.snapshots,
                submitted: Vec::new(),
                committed: Vec::new(),
                error: None,
            }
        }
        fn sync(&mut self) -> Result<(), ServerError> {
            Ok(())
        }
        fn close(&mut self) -> Result<(), ServerError> {
            Ok(())
        }
    }

    let dimension = Dimension::OVERWORLD;
    let gen_key = key(dimension, 0, 0);
    let load_keys: Vec<ChunkKey> = (1..=12).map(|x| key(dimension, x, 0)).collect();
    let mut wanted: BTreeSet<ChunkKey> = load_keys.iter().copied().collect();
    wanted.insert(gen_key);

    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 128, 64, 16, 32, 1_048_576).expect("limits"),
        42,
    )
    .expect("authority");
    state.enable_live_chunks().expect("live chunks");
    state.replace_chunk_wants(wanted.clone()).expect("wants");
    let res = state.reserve_chunk_load(gen_key).expect("reserve");
    let req = ChunkRequestId::try_new(1).expect("req");
    state.bind_chunk_load(res, req).expect("bind");
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key: gen_key,
            generation: res.generation(),
            request: req,
            result: Ok(None),
        })
        .expect("offer missing");
    let mut context = TickContext::for_tick(&mut state, TickBudget::full());
    context.set_source_completion_wants(wanted.clone());
    assert_eq!(context.apply_live_acquisition().applied, 1);
    drop(context);
    assert_eq!(
        state.live_chunk_facts(gen_key).map(|f| f.phase),
        Some(LiveChunkPhase::NeedsGeneration)
    );

    let mut goals = SourceGoals {
        force: false,
        last_inputs: Some(SourceInputs::default()),
        wanted,
        ..SourceGoals::default()
    };
    for &k in &load_keys {
        goals.enqueue(k);
    }
    goals.enqueue(gen_key);

    let limits = StoreLimits::try_new(StoreLimitsParts {
        workers: 1,
        player_snapshots: 4,
        companion_snapshots: 1,
        hostile_snapshots: 1,
        passive_snapshots: 1,
        metadata_snapshots: 1,
        max_owned_chunks: 8,
        max_owned_encoded_bytes: 1_048_576,
    })
    .expect("store limits");
    let mailbox = StoreMailbox::try_new_background(limits, MissingDisk).expect("mailbox");
    let mut store = AutosaveScheduler::try_new(SchedulerConfig::default(), mailbox).expect("store");
    let mut generations = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        1,
    )
    .expect("gen pool");
    let mut driver = ChunkDriver::new();
    let deadline = Deadline::after(Instant::now(), Duration::from_secs(10)).expect("deadline");
    let publication = TickPublication {
        tick: 0,
        events: Vec::new(),
        control: Vec::new(),
        counters: Default::default(),
    };
    let tick = admit_source_starts(SourceStartRequest {
        driver: &mut driver,
        goals: &mut goals,
        state: &mut state,
        store: &mut store,
        generations: &mut generations,
        publication,
        poll: ChunkPollReport::default(),
        deadline,
    })
    .expect("admit");

    assert_eq!(driver.pending_loads(), MAX_DRIVER_LANES);
    assert_eq!(driver.pending_generations(), 1);
    assert_eq!(tick.started.len(), MAX_DRIVER_LANES + 1);
    assert!(
        tick.started
            .iter()
            .take(MAX_DRIVER_LANES)
            .all(|s| s.kind == SourceChunkKind::Load)
    );
    assert_eq!(
        tick.started[MAX_DRIVER_LANES],
        SourceChunkStart {
            key: gen_key,
            kind: SourceChunkKind::Generate,
        }
    );
    assert_eq!(goals.pending.len(), load_keys.len() - MAX_DRIVER_LANES);
    assert!(!goals.queued.contains(&gen_key));

    driver.stop_new();
    while driver
        .poll(&mut state, &mut store, &mut generations)
        .retained
        > 0
    {
        store.drive_workers();
        generations.drive();
        std::thread::yield_now();
    }
    generations.close(deadline).expect("close gen");
    store.close(deadline).expect("close store");
}
