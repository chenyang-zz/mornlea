use super::*;

fn id(value: u64) -> domain::PassiveId {
    domain::PassiveId::try_new(value).unwrap()
}

#[test]
fn preview_accumulates_resets_and_discards_overshoot() {
    let tracker = PassiveSnowTracker::new();
    let (tracker, none) = tracker.preview([0.0, 1.0, 0.0], [0.3, 1.0, 0.0]).unwrap();
    assert!(none.is_none());
    assert!((tracker.travel - 0.3).abs() < 1e-6);
    // Crossing resets exactly at the threshold: overshoot is discarded and
    // the landing cell is remembered.
    let (tracker, cell) = tracker.preview([0.3, 1.0, 0.0], [1.0, 1.0, 0.0]).unwrap();
    assert_eq!(cell, Some(BlockPos::new(1, 1, 0)));
    assert_eq!(tracker.travel, 0.0);
    assert_eq!(tracker.cell, BlockPos::new(1, 1, 0));
    assert!(tracker.cell_valid);
    // A later crossing inside the same cell suppresses the candidate but
    // still clears the travel.
    let (tracker, none) = tracker.preview([1.2, 1.0, 0.0], [1.9, 1.0, 0.0]).unwrap();
    assert!(none.is_none());
    assert_eq!(tracker.travel, 0.0);
    // A zero-distance step (the home rollback form) preserves travel.
    let (tracker, none) = tracker.preview([1.9, 1.0, 0.0], [1.9, 1.0, 0.4]).unwrap();
    assert!(none.is_none());
    assert_eq!(tracker.travel, 0.4);
}

#[test]
fn reconcile_forgoes_retired_and_reuses_slots_without_losing_pending() {
    let mut book = PassiveSnowBook::default();
    let one = id(1);
    let two = id(2);
    book.reconcile(&[ActorKey::Passive(one), ActorKey::Passive(two)]);
    assert!(book.owns(one) && book.owns(two));
    book.append(Dimension::OVERWORLD, BlockPos::new(4, 1, 4))
        .unwrap();
    // A retired id frees only its tracker slot; queued coordinates survive.
    book.reconcile(&[ActorKey::Passive(two)]);
    assert!(!book.owns(one));
    assert!(book.owns(two));
    assert_eq!(book.pending_len(), 1);
    // A new neighbor id takes the freed slot; matched ids keep theirs.
    let three = id(3);
    book.reconcile(&[ActorKey::Passive(two), ActorKey::Passive(three)]);
    assert!(book.owns(two) && book.owns(three));
    assert_eq!(book.pending_len(), 1);
    // Death forget clears only the tracker, never the pending batch.
    book.forget(two);
    assert!(!book.owns(two));
    assert_eq!(book.pending_len(), 1);
}

#[test]
fn capture_preflights_capacity_and_preserves_travel() {
    let mut book = PassiveSnowBook::default();
    let one = id(1);
    book.reconcile(&[ActorKey::Passive(one)]);
    for offset in 0..PASSIVE_SNOW_PENDING {
        book.append(Dimension::OVERWORLD, BlockPos::new(offset as i32, 1, 0))
            .unwrap();
    }
    // A short step commits partial travel with no candidate.
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.0, 1.0, 0.0],
        [0.3, 1.0, 0.0],
        true,
    )
    .unwrap();
    // A full pending batch refuses the append before the tracker commits,
    // so the crossing leaves the retained accumulator untouched and the
    // prefix ordered.
    assert_eq!(
        capture_passive_snow(
            &mut book,
            Dimension::OVERWORLD,
            one,
            [0.3, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            true,
        ),
        Err(ServerError::Internal {
            invariant: "passive snow capacity"
        })
    );
    let (travel, _, _) = book.snow_test_state(one).unwrap();
    assert!((travel - 0.3).abs() < 1e-6);
    assert_eq!(
        book.pending_slice(0, PASSIVE_SNOW_PENDING)[0].pos,
        BlockPos::new(0, 1, 0)
    );
}

#[test]
fn airborne_capture_preserves_travel_and_samples_nothing() {
    let mut book = PassiveSnowBook::default();
    let one = id(1);
    book.reconcile(&[ActorKey::Passive(one)]);
    // Seed grounded positive subthreshold travel through a real capture.
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.0, 1.0, 0.0],
        [0.3, 1.0, 0.0],
        true,
    )
    .unwrap();
    let seeded = book.snow_test_state(one).unwrap();
    assert!((seeded.0 - 0.3).abs() < 1e-6);
    assert!(!seeded.2);
    // The airborne step preserves the exact nonzero tracker and samples
    // nothing: cell, prefix and length are unchanged.
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.3, 1.0, 0.0],
        [2.0, 3.0, 0.0],
        false,
    )
    .unwrap();
    assert_eq!(book.snow_test_state(one).unwrap(), seeded);
    assert_eq!(book.pending_len(), 0);
    // The later grounded threshold crossing yields the exact destination
    // cell: overshoot discarded, accumulator reset, cell remembered.
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [2.0, 3.0, 0.0],
        [2.4, 3.0, 0.0],
        true,
    )
    .unwrap();
    let (travel, cell, valid) = book.snow_test_state(one).unwrap();
    assert_eq!(travel, 0.0);
    assert_eq!(cell, BlockPos::new(2, 3, 0));
    assert!(valid);
    assert_eq!(book.pending_len(), 1);
    assert_eq!(
        book.pending_slice(0, PASSIVE_SNOW_PENDING)[0].pos,
        BlockPos::new(2, 3, 0)
    );
}

#[test]
fn capture_rejects_out_of_range_destination_without_mutation() {
    let mut book = PassiveSnowBook::default();
    let one = id(1);
    book.reconcile(&[ActorKey::Passive(one)]);
    book.append(Dimension::OVERWORLD, BlockPos::new(7, 1, 7))
        .unwrap();
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.0, 1.0, 0.0],
        [0.3, 1.0, 0.0],
        true,
    )
    .unwrap();
    let seeded = book.snow_test_state(one).unwrap();
    let prefix: Vec<(Dimension, BlockPos)> = book
        .pending_slice(0, book.pending_len())
        .iter()
        .map(|cell| (cell.dimension, cell.pos))
        .collect();
    // A finite destination past the checked cell bound still crosses the
    // stride, but the geometry preflight refuses before the tracker
    // commits or the prefix grows.
    assert_eq!(
        capture_passive_snow(
            &mut book,
            Dimension::OVERWORLD,
            one,
            [0.3, 1.0, 0.0],
            [3.0e9, 1.0, 0.0],
            true,
        ),
        Err(ServerError::InvalidInput {
            field: "actor_geometry"
        })
    );
    assert_eq!(book.snow_test_state(one).unwrap(), seeded);
    let observed: Vec<(Dimension, BlockPos)> = book
        .pending_slice(0, book.pending_len())
        .iter()
        .map(|cell| (cell.dimension, cell.pos))
        .collect();
    assert_eq!(observed, prefix);
    assert_eq!(book.pending_len(), prefix.len());
}

#[test]
fn home_rollback_zero_distance_preserves_travel() {
    let mut book = PassiveSnowBook::default();
    let one = id(1);
    book.reconcile(&[ActorKey::Passive(one)]);
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.0, 1.0, 0.0],
        [0.5, 1.0, 0.0],
        true,
    )
    .unwrap();
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        one,
        [0.5, 1.0, 0.0],
        [0.5, 1.0, 0.0],
        true,
    )
    .unwrap();
    let (travel, _, valid) = book.snow_test_state(one).unwrap();
    assert!((travel - 0.5).abs() < 1e-6);
    assert!(!valid);
    assert_eq!(book.pending_len(), 0);
}

#[test]
fn pending_slice_views_prefix_in_order_and_clear_is_whole_batch() {
    let mut book = PassiveSnowBook::default();
    for x in 0..10i32 {
        book.append(Dimension::OVERWORLD, BlockPos::new(x, 1, 0))
            .unwrap();
    }
    assert_eq!(book.pending_slice(0, 8)[0].pos, BlockPos::new(0, 1, 0));
    assert_eq!(book.pending_slice(8, 2)[0].pos, BlockPos::new(8, 1, 0));
    book.clear_pending();
    assert_eq!(book.pending_len(), 0);
}

#[test]
fn runtimeless_admission_resets_tracker_and_keeps_pending() {
    use crate::core::contracts::{FixtureState, ServerLimits, SleepState, TickBudget, WorkState};
    use crate::core::state::AuthorityState;
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let nine = id(9);
    let record = ActorRecord::try_new(
        ActorKey::Passive(nine),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.0, 1.0, 0.0]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: COW_PROFILE.max_health as u8,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Passive(PassiveMob {
            id: nine.get(),
            dimension: 0,
            position: [0.0, 1.0, 0.0],
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: COW_PROFILE.max_health,
        }),
    )
    .unwrap();
    let fixture = FixtureState {
        runtime: vec![],
        actors: vec![record],
        chunks: vec![],
        inventories: vec![],
        containers: vec![],
        work: WorkState::default(),
        sleep: SleepState {
            beds: vec![],
            day_phase_offset: 0,
            pending_offset: None,
        },
        projectiles: vec![],
        drops: vec![],
        world: domain::WorldState::try_new(domain::WorldStateParts {
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather: domain::Weather::Clear,
            season: domain::Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap(),
    };
    let mut c = TickContext::from_fixture(&mut authority, &fixture, TickBudget::full());
    let mut book = PassiveSnowBook::default();
    // Seed stale state: a remembered cell with a queued candidate plus
    // retained travel the restore must not inherit.
    book.reconcile(&[ActorKey::Passive(nine)]);
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        nine,
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        true,
    )
    .unwrap();
    capture_passive_snow(
        &mut book,
        Dimension::OVERWORLD,
        nine,
        [1.0, 1.0, 0.0],
        [1.4, 1.0, 0.0],
        true,
    )
    .unwrap();
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    let keys = resident_keys(&c);
    admit_residents(&mut c, &keys, &mut report, Some(&mut book)).unwrap();
    // The admission-side reset only forgets the stale tracker slot: the
    // tracker is absent immediately after admission, the runtime staged,
    // and the queued coordinate survived with its prefix intact.
    assert_eq!(book.snow_test_state(nine), None);
    assert_eq!(report.applied, 1);
    assert!(c.read().runtime(ActorKey::Passive(nine)).is_some());
    assert_eq!(book.pending_len(), 1);
    assert_eq!(
        book.pending_slice(0, book.pending_len())[0].pos,
        BlockPos::new(1, 1, 0)
    );
    // The actual flow reconciles the current resident keys after
    // admission: the fresh slot starts at zero travel with no remembered
    // cell, and the pending batch is untouched.
    let keys = resident_keys(&c);
    book.reconcile(&keys);
    let (travel, cell, valid) = book.snow_test_state(nine).unwrap();
    assert_eq!(travel, 0.0);
    assert_eq!(cell, BlockPos::ORIGIN);
    assert!(!valid);
    assert_eq!(book.pending_len(), 1);
    assert_eq!(
        book.pending_slice(0, book.pending_len())[0].pos,
        BlockPos::new(1, 1, 0)
    );
}
