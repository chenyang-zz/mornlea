use domain::{HostileId, PassiveId};
use server::core::step::AuthoritativeFinalReducer;
use server::{
    contracts::*,
    state::{AuthorityState, TickContext},
};
use storage::{HostileMob, HostileMobs, PassiveMob, PassiveMobs};
fn hostile(id: u64) -> HostileMob {
    let mut target = [0; 16];
    target[0] = 1;
    target[6] = 0x40;
    target[8] = 0x80;
    HostileMob {
        id,
        dimension: 0,
        position: [8.5, 65.0, 8.5],
        velocity: [0.1, 0.2, 0.3],
        on_ground: false,
        yaw: 0.25,
        health: 15.0,
        attack_cooldown: 3,
        hurt_cooldown: 4,
        fire_ticks: 5,
        has_target: true,
        player_id: storage::PlayerId::from_bytes(target),
        next_repath_ticks: 900,
        no_action_ticks: 7,
        kind: 1,
    }
}
fn passive(id: u64) -> PassiveMob {
    PassiveMob {
        id,
        dimension: 0,
        position: [31.5, 65.0, -0.5],
        velocity: [0.3, 0.2, 0.1],
        on_ground: true,
        yaw: 0.5,
        health: 7.0,
        kind: 0,
    }
}
fn loaded(h: usize, p: usize) -> (HostileMobs, PassiveMobs) {
    (
        HostileMobs {
            revision: 9,
            records: (1..=h as u64).rev().map(hostile).collect(),
        },
        PassiveMobs {
            revision: 5,
            records: (1..=p as u64).rev().map(passive).collect(),
        },
    )
}
fn base() -> AuthorityState {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    state
}
fn enabled(h: usize, p: usize) -> AuthorityState {
    let mut state = base();
    let (h, p) = loaded(h, p);
    state.enable_mob_persistence(h, p).unwrap();
    state
}
#[test]
fn complete_startup_restores_sorted_rosters_and_exact_fields_with_reset_transients() {
    let state = enabled(64, 32);
    let residents = state.residents();
    assert_eq!(residents.actors.len(), 96);
    assert_eq!(residents.runtimes.len(), 96);
    for (index, actor) in residents.actors.iter().enumerate() {
        assert_eq!(actor.lifecycle, ActorLifecycle::Active);
        let runtime = &residents.runtimes[&actor.key];
        assert_eq!(runtime.path, None);
        assert!(!runtime.reset);
        assert_eq!(runtime.controls, None);
        assert_eq!(
            (
                runtime.combat.attack_ticker,
                runtime.hurt_cooldown,
                runtime.air_supply,
                runtime.fall_distance
            ),
            (0, 0, 0, 0.0)
        );
        if index < 64 {
            assert_eq!(
                actor.key,
                ActorKey::Hostile(HostileId::try_new(index as u64 + 1).unwrap())
            );
            let ActorBody::Hostile(body) = &actor.body else {
                panic!("hostile")
            };
            assert_eq!(body, &hostile(index as u64 + 1));
            assert_eq!(actor.motion.position().get(), [8.5, 65.0, 8.5]);
            assert_eq!(actor.motion.velocity().get(), [0.1, 0.2, 0.3]);
            assert!(!actor.motion.on_ground());
            assert_eq!(actor.survival.health(), 15);
            assert_eq!(runtime.burn_cooldown, 0);
            assert_eq!(
                runtime.aux,
                ActorAux::Hostile(server::contracts::HostileAux::restored(7, 5))
            );
        } else {
            assert_eq!(
                actor.key,
                ActorKey::Passive(PassiveId::try_new(index as u64 - 63).unwrap())
            );
            let ActorBody::Passive(body) = &actor.body else {
                panic!("passive")
            };
            assert_eq!(body, &passive(index as u64 - 63));
            assert_eq!(actor.survival.health(), 7);
            assert_eq!(runtime.burn_cooldown, 0);
            assert_eq!(runtime.aux, ActorAux::Passive(PassiveAux::restored()));
        }
    }
    assert_eq!(state.save_stats(), SaveStats::default());
    assert_eq!(state.actor_save_current(&SaveKey::Hostiles).unwrap().0, 9);
    assert_eq!(state.actor_save_current(&SaveKey::Passives).unwrap().0, 5);
}
#[test]
fn invalid_second_family_preserves_first_family_and_entire_startup_ownership() {
    let mut state = base();
    let (h, mut p) = loaded(1, 1);
    p.records[0].health = 0.0;
    assert!(state.enable_mob_persistence(h, p).is_err());
    assert!(!state.mob_persistence_enabled());
    assert!(state.residents().actors.is_empty());
    assert!(state.residents().runtimes.is_empty());
    assert!(state.actor_save_current(&SaveKey::Hostiles).is_none());
    assert!(state.actor_save_current(&SaveKey::Passives).is_none());
}
#[test]
fn duplicate_overlimit_and_nonempty_missing_inputs_refuse_without_partial_restore() {
    for mode in 0..5 {
        let mut state = base();
        let (mut h, mut p) = loaded(1, 1);
        match mode {
            0 => h.records.push(hostile(1)),
            1 => p.records.push(passive(1)),
            2 => h = loaded(65, 0).0,
            3 => p = loaded(0, 33).1,
            _ => h.revision = 0,
        }
        assert!(state.enable_mob_persistence(h, p).is_err());
        assert!(state.residents().actors.is_empty());
        assert_eq!(state.save_stats(), SaveStats::default());
        assert!(state.actor_save_current(&SaveKey::Hostiles).is_none());
    }
}
#[test]
fn startup_refuses_repeat_closing_and_missing_player_owner() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let (h, p) = loaded(1, 1);
    assert!(state.enable_mob_persistence(h, p).is_err());
    let mut state = enabled(1, 1);
    let (h, p) = loaded(2, 2);
    assert!(state.enable_mob_persistence(h, p).is_err());
    assert_eq!(state.residents().actors.len(), 2);
    let mut state = base();
    state.begin_close();
    let (h, p) = loaded(1, 1);
    assert!(state.enable_mob_persistence(h, p).is_err());
    assert!(state.residents().actors.is_empty());
}
fn mark_dead(state: &mut AuthorityState) {
    let mut residents = state.residents();
    for actor in &mut residents.actors {
        actor.lifecycle = ActorLifecycle::Dead;
    }
    state.commit_residents(residents);
}
#[test]
fn settled_terminal_capture_erases_bodies_and_paths_and_saves_complete_empty_rosters() {
    let mut state = enabled(1, 1);
    mark_dead(&mut state);
    state.advance_tick(TickBudget::full()).unwrap();
    assert!(state.residents().actors.is_empty());
    assert!(state.residents().runtimes.is_empty());
    let targets = state.select(SaveMode::All, SaveBudget::default());
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].revision, 10);
    assert_eq!(targets[1].revision, 6);
    let SaveValue::Hostiles(h) = &targets[0].value else {
        panic!("hostiles")
    };
    let SaveValue::Passives(p) = &targets[1].value else {
        panic!("passives")
    };
    assert!(h.records.is_empty());
    assert!(p.records.is_empty());
}
#[test]
fn actual_final_reducer_captures_terminal_rosters_without_advancing_old_save_target() {
    let mut state = enabled(1, 1);
    let SaveValue::Hostiles(mut previous) = state
        .actor_save_current(&SaveKey::Hostiles)
        .unwrap()
        .1
        .clone()
    else {
        panic!("hostiles")
    };
    previous.records[0].attack_cooldown = 2;
    state
        .observe_actor_save(SaveValue::Hostiles(previous), true, false)
        .unwrap();
    let held = state.select(SaveMode::All, SaveBudget::default());
    assert_eq!(held.len(), 1);
    let old = held[0].clone();
    mark_dead(&mut state);
    state.begin_close();
    assert_eq!(state.run_final(&mut AuthoritativeFinalReducer).unwrap(), 0);
    assert!(state.residents().actors.is_empty());
    assert_eq!(state.save_stats().in_flight, 1);
    let submitted = vec![(old.key.clone(), old.revision)];
    assert_eq!(
        state
            .apply_completion(SaveCompletion {
                ticket: SaveTicket::try_from_raw(1).unwrap(),
                snapshots: held,
                committed: submitted.clone(),
                submitted,
                error: None
            })
            .acked,
        1
    );
    let (_, SaveValue::Hostiles(current)) = state.actor_save_current(&SaveKey::Hostiles).unwrap()
    else {
        panic!("current")
    };
    assert!(current.records.is_empty());
    assert_eq!(old.revision, 10);
    let SaveValue::Hostiles(old_value) = old.value else {
        panic!("old")
    };
    assert_eq!(old_value.records.len(), 1);
    let next = state.select(SaveMode::All, SaveBudget::default());
    assert!(
        next.iter()
            .any(|s| s.key == SaveKey::Hostiles && s.revision == 11)
    );
}
#[test]
fn absent_empty_aggregates_stay_quiet_through_ordinary_and_final_ticks() {
    let mut state = base();
    state
        .enable_mob_persistence(
            HostileMobs {
                revision: 0,
                records: vec![],
            },
            PassiveMobs {
                revision: 0,
                records: vec![],
            },
        )
        .unwrap();
    state.advance_tick(TickBudget::full()).unwrap();
    assert!(
        state
            .select(SaveMode::All, SaveBudget::default())
            .is_empty()
    );
    state.begin_close();
    state.run_final(&mut AuthoritativeFinalReducer).unwrap();
    assert_eq!(state.save_stats(), SaveStats::default());
    assert!(
        state
            .select(SaveMode::All, SaveBudget::default())
            .is_empty()
    );
}
#[test]
fn compound_family_overflow_restores_all_earlier_actor_and_runtime_changes() {
    let mut state = enabled(63, 0);
    let before = state.residents();
    let mut a = before.actors[0].clone();
    a.key = ActorKey::Hostile(HostileId::try_new(64).unwrap());
    a.body = ActorBody::Hostile(hostile(64));
    let mut b = a.clone();
    b.key = ActorKey::Hostile(HostileId::try_new(65).unwrap());
    b.body = ActorBody::Hostile(hostile(65));
    let mut context = TickContext::restage(&mut state, TickBudget::full());
    assert_eq!(
        context.stage(RuleEffect::Compound(vec![
            RuleEffect::Actor(a),
            RuleEffect::Actor(b)
        ])),
        Err(RuleReject::ResourceFull(Resource::Actors))
    );
    drop(context);
    assert_eq!(state.residents().actors, before.actors);
    assert_eq!(state.residents().runtimes, before.runtimes);
}

#[test]
fn codec_valid_extreme_coordinates_restore_without_rejection() {
    for coordinate in [
        2147483520.0f32,
        2147483648.0,
        -2147483648.0,
        -2147483904.0,
        f32::MAX,
        -f32::MAX,
    ] {
        let mut state = base();
        let (h, mut p) = loaded(0, 1);
        p.records[0].position = [coordinate, 65.0, coordinate];
        state.enable_mob_persistence(h, p).unwrap();
        let residents = state.residents();
        let runtime = &residents.runtimes[&ActorKey::Passive(PassiveId::try_new(1).unwrap())];
        assert_eq!(runtime.aux, ActorAux::Passive(PassiveAux::restored()));
    }
}

#[test]
fn oversize_retained_fixture_fails_before_reduction_or_new_save_capture() {
    let mut state = enabled(1, 0);
    let mut residents = state.residents();
    let record = residents.actors[0].clone();
    residents.actors = vec![record; 111];
    state.commit_residents(residents);
    assert_eq!(
        state.advance_tick(TickBudget::full()),
        Err(ServerError::Capacity {
            resource: Resource::Actors,
            limit: 110,
            observed: 111
        })
    );
    assert_eq!(state.phase(), ServerPhase::Closing);
    assert_eq!(state.residents().actors.len(), 111);
    assert_eq!(state.actor_save_current(&SaveKey::Hostiles).unwrap().0, 9);
    assert!(
        state
            .select(SaveMode::All, SaveBudget::default())
            .is_empty()
    );
}

#[test]
fn repeated_prepared_terminal_cycles_release_every_mob_runtime() {
    let mut state = enabled(1, 1);
    let templates = state.residents();
    for _ in 0..100 {
        mark_dead(&mut state);
        state.advance_tick(TickBudget::full()).unwrap();
        assert!(state.residents().actors.is_empty());
        assert!(state.residents().runtimes.is_empty());
        let mut context = TickContext::restage(&mut state, TickBudget::full());
        for actor in &templates.actors {
            context
                .stage(RuleEffect::Compound(vec![
                    RuleEffect::Actor(actor.clone()),
                    RuleEffect::Runtime(templates.runtimes[&actor.key].clone()),
                ]))
                .unwrap();
        }
        let residents = context.resident_snapshot();
        drop(context);
        state.commit_residents(residents);
        assert_eq!(state.residents().actors.len(), 2);
        assert_eq!(state.residents().runtimes.len(), 2);
    }
}

#[test]
fn passive_capacity_and_invalid_lifecycle_preserve_existing_ownership() {
    let mut state = enabled(0, 32);
    let before = state.residents();
    let mut incoming = before.actors[0].clone();
    incoming.key = ActorKey::Passive(PassiveId::try_new(33).unwrap());
    incoming.body = ActorBody::Passive(passive(33));
    let mut context = TickContext::restage(&mut state, TickBudget::full());
    assert_eq!(
        context.stage(RuleEffect::Actor(incoming.clone())),
        Err(RuleReject::ResourceFull(Resource::Actors))
    );
    incoming.lifecycle = ActorLifecycle::Pending;
    assert_eq!(
        context.stage(RuleEffect::Actor(incoming)),
        Err(RuleReject::StaleObservation)
    );
    drop(context);
    assert_eq!(state.residents().actors, before.actors);
}

mod actual_disk {
    use super::*;
    use domain::{ChunkPos, Dimension, Event, PassiveDespawnReason, PassiveDespawnRecord};
    use protocol::{LoginStart, admit_login};
    use server::core::{chunk_driver::ChunkDriver, generation_worker::GenerationPool};
    use server::store::{
        disk::{DiskOptions, DiskStore},
        mailbox::StoreMailbox,
        scheduler::{AutosaveScheduler, SchedulerConfig},
    };
    use std::{
        collections::BTreeSet,
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        thread,
        time::{Duration, Instant},
    };
    static ROOTS: AtomicU64 = AtomicU64::new(0);
    struct Root(PathBuf);
    impl Root {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "source-mob-persistence-{}-{}",
                std::process::id(),
                ROOTS.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    struct RealClock;
    impl Clock for RealClock {
        fn monotonic(&self) -> Instant {
            Instant::now()
        }
        fn unix_ms(&self) -> i64 {
            0
        }
    }
    fn deadline() -> Deadline {
        Deadline::after(Instant::now(), Duration::from_secs(10)).unwrap()
    }
    fn options() -> DiskOptions {
        DiskOptions {
            region_handle_cap: 1,
            create: storage::Metadata {
                generation: domain::WorldGenSettings::with_defaults(42),
                spawn_dimension: 0,
                spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
                world_time_ticks: 1000,
                day_phase_offset: 0,
                weather_kind: 0,
                weather_ticks_remaining: 0,
                depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
                depths_seed_salt: 0,
                difficulty: 0,
            },
        }
    }
    fn chunk_key() -> ChunkKey {
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        }
    }
    fn flat() -> storage::Chunk {
        storage::Chunk {
            sections: (0..24)
                .map(|index| storage::ContainerSnapshot {
                    kind: storage::StorageKind::Single,
                    bits: 0,
                    single: if index < 9 { 2 } else { 0 },
                    palette: vec![],
                    packed: vec![],
                })
                .collect(),
            biomes: storage::uniform_biome_sections(0),
            drops: std::iter::repeat_with(|| Default::default())
                .take(32)
                .collect(),
            furnaces: std::iter::repeat_with(|| Default::default())
                .take(32)
                .collect(),
            chests: std::iter::repeat_with(|| Default::default())
                .take(16)
                .collect(),
        }
    }
    fn target(value: SaveValue) -> OwnedSnapshot {
        let (key, revision, bytes) = match &value {
            SaveValue::Hostiles(body) => (
                SaveKey::Hostiles,
                body.revision,
                storage::hostile_mobs_encoded_len(body).unwrap(),
            ),
            SaveValue::Passives(body) => (
                SaveKey::Passives,
                body.revision,
                storage::passive_mobs_encoded_len(body).unwrap(),
            ),
            SaveValue::Chunk(body) => (SaveKey::Chunk(chunk_key()), body.revision, 1),
            _ => panic!("fixture target"),
        };
        OwnedSnapshot::try_new(key, revision, bytes, SaveUrgency::Autosave, value).unwrap()
    }
    fn stored_player() -> storage::PlayerSave {
        let mut bytes = [0; 16];
        bytes[0] = 1;
        bytes[6] = 0x40;
        bytes[8] = 0x80;
        storage::PlayerSave {
            player_id: storage::PlayerId::from_bytes(bytes),
            revision: 9,
            display_name: "Ada".into(),
            current: storage::PlayerLocation {
                dimension: 0,
                position: [8.5, 80.0, 8.5],
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory: Default::default(),
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: std::array::from_fn(|_| Default::default()),
        }
    }
    fn setup(
        root: &Root,
        burn: u8,
    ) -> (
        AuthorityState,
        AutosaveScheduler<DiskStore>,
        SessionKey,
        TickPublication,
    ) {
        let mut disk = DiskStore::open(&root.0, options()).unwrap();
        let mut h = hostile(1);
        h.kind = 0;
        h.health = 1.0;
        h.fire_ticks = u16::from(burn);
        h.position = [2.5, 80.0, 2.5];
        h.velocity = [0.0; 3];
        h.on_ground = true;
        h.has_target = false;
        h.player_id = storage::PlayerId::from_bytes([0; 16]);
        let mut p = passive(1);
        p.position = [3.5, 80.0, 3.5];
        p.velocity = [0.0; 3];
        p.on_ground = true;
        let snapshots = vec![
            target(SaveValue::Hostiles(storage::HostileMobs {
                revision: 9,
                records: vec![h],
            })),
            target(SaveValue::Passives(storage::PassiveMobs {
                revision: 5,
                records: vec![p],
            })),
            target(SaveValue::Chunk(storage::ChunkSave {
                key: storage::ChunkKey {
                    dimension: 0,
                    x: 0,
                    z: 0,
                },
                revision: 9,
                chunk: flat(),
            })),
        ];
        let completion = disk.write(
            SaveTicket::try_from_raw(1).unwrap(),
            SaveRequest { snapshots },
        );
        assert_eq!(completion.error, None);
        assert_eq!(completion.committed.len(), 3);
        let LoadedValue::Hostiles(h) = disk.load(SaveKey::Hostiles).unwrap() else {
            panic!("loaded hostiles")
        };
        let LoadedValue::Passives(p) = disk.load(SaveKey::Passives).unwrap() else {
            panic!("loaded passives")
        };
        let mut state = AuthorityState::try_new_with_metadata(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            disk.metadata().clone(),
        )
        .unwrap();
        state.enable_source_player_restoration(1).unwrap();
        state.enable_live_chunks().unwrap();
        state.enable_actor_saves().unwrap();
        state.enable_player_persistence().unwrap();
        state.enable_mob_persistence(h, p).unwrap();
        let player = stored_player();
        let id = domain::PlayerId::try_from_bytes(player.player_id.to_bytes()).unwrap();
        let start = LoginStart::new(id, "Ada", 8).unwrap();
        let login =
            admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
        let session = state.prepare(login, TransportKind::Memory).unwrap();
        assert!(!state.prepare_player_cache(session).unwrap());
        state.install(session, Some(player)).unwrap();
        state.activate(session).unwrap();
        let mut store = AutosaveScheduler::try_new(
            SchedulerConfig::default(),
            StoreMailbox::try_new_background(
                StoreLimits::try_new(StoreLimitsParts {
                    workers: 2,
                    player_snapshots: 16,
                    companion_snapshots: 3,
                    hostile_snapshots: 3,
                    passive_snapshots: 3,
                    metadata_snapshots: 1,
                    max_owned_chunks: 8,
                    max_owned_encoded_bytes: 4_194_304,
                })
                .unwrap(),
                disk,
            )
            .unwrap(),
        )
        .unwrap();
        state
            .replace_chunk_wants(BTreeSet::from([chunk_key()]))
            .unwrap();
        let mut driver = ChunkDriver::new();
        let mut pool = GenerationPool::try_new(
            domain::WorldGenSettings::with_defaults(42),
            domain::ChunkPos::new(0, 0),
            false,
            1,
        )
        .unwrap();
        driver
            .start_load(&mut state, &mut store, chunk_key(), deadline())
            .unwrap();
        let until = deadline();
        loop {
            store.drive_workers();
            let report = driver.poll(&mut state, &mut store, &mut pool);
            assert_eq!(report.first_error, None);
            if report.retained == 0 {
                break;
            }
            assert!(!until.expired(Instant::now()));
            thread::yield_now();
        }
        let publication = state.advance_tick(TickBudget::full()).unwrap();
        pool.close(deadline()).unwrap();
        assert!(
            state.residents().actors.iter().any(
                |a| a.key == ActorKey::Player(session) && a.lifecycle == ActorLifecycle::Active
            )
        );
        (state, store, session, publication)
    }
    fn autosave(state: &mut AuthorityState, store: &mut AutosaveScheduler<DiskStore>) {
        let until = deadline();
        let mut tick = 0;
        loop {
            store.drive_workers();
            let report = store.poll_tick(tick, SaveBudget::default(), state).unwrap();
            if report.stats == SaveStats::default()
                && store.tracked_submits() == 0
                && !store.metadata_pending()
            {
                break;
            }
            assert!(!until.expired(Instant::now()));
            tick += 1;
            thread::yield_now();
        }
        assert_eq!(store.last_error(), None);
        assert_eq!(store.tracked_submits(), 0);
    }
    fn drops(state: &mut AuthorityState) -> Vec<DropRecord> {
        let context = TickContext::restage(state, TickBudget::full());
        context.read().drops(chunk_key()).to_vec()
    }
    #[test]
    fn actual_disk_restore_native_tick_autosave_and_reopen_every_live_field() {
        let root = Root::new();
        let (mut state, mut store, _, _) = setup(&root, 19);
        let (_, SaveValue::Hostiles(expected_h)) =
            state.actor_save_current(&SaveKey::Hostiles).unwrap()
        else {
            panic!("hostiles")
        };
        let mut expected_h = expected_h.clone();
        let (_, SaveValue::Passives(expected_p)) =
            state.actor_save_current(&SaveKey::Passives).unwrap()
        else {
            panic!("passives")
        };
        let mut expected_p = expected_p.clone();
        assert_eq!(expected_h.records.len(), 1);
        assert_eq!(expected_h.records[0].fire_ticks, 18);
        assert_eq!(expected_p.records.len(), 1);
        autosave(&mut state, &mut store);
        expected_h.revision = state.actor_save_current(&SaveKey::Hostiles).unwrap().0;
        expected_p.revision = state.actor_save_current(&SaveKey::Passives).unwrap().0;
        assert_eq!(expected_h.revision, 10);
        assert_eq!(expected_p.revision, 6);
        store.close(deadline()).unwrap();
        let mut disk = DiskStore::open(&root.0, options()).unwrap();
        assert_eq!(
            disk.load(SaveKey::Hostiles).unwrap(),
            LoadedValue::Hostiles(HostileMobs {
                revision: expected_h.revision,
                records: expected_h.records
            })
        );
        assert_eq!(
            disk.load(SaveKey::Passives).unwrap(),
            LoadedValue::Passives(PassiveMobs {
                revision: expected_p.revision,
                records: expected_p.records
            })
        );
        disk.close().unwrap();
    }
    #[test]
    fn actual_burn_and_passive_death_publish_once_retire_and_final_flush_empty_rosters() {
        let root = Root::new();
        let (mut state, mut store, session, first) = setup(&root, 21);
        assert!(
            first
                .events
                .iter()
                .any(|e| matches!(e.event(), Event::PassiveSpawn(_)))
        );
        let mut residents = state.residents();
        let passive = residents
            .actors
            .iter_mut()
            .find(|a| matches!(a.key, ActorKey::Passive(_)))
            .unwrap();
        passive.survival = domain::SurvivalState::try_new(domain::SurvivalStateParts {
            health: 0,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap();
        let ActorBody::Passive(body) = &mut passive.body else {
            panic!("passive")
        };
        body.health = 0.0;
        state.commit_residents(residents);
        let publication = state.advance_tick(TickBudget::full()).unwrap();
        assert!(publication.events.iter().any(|e|matches!(e.event(),Event::PassiveDespawn(batch)
            if batch.despawns()==[PassiveDespawnRecord::new(PassiveId::try_new(1).unwrap(),PassiveDespawnReason::Died)])));
        let residents = state.residents();
        assert_eq!(residents.actors.len(), 1);
        assert_eq!(residents.actors[0].key, ActorKey::Player(session));
        let SaveValue::Player(captured) = state
            .actor_save_current(&SaveKey::Player(
                domain::PlayerId::try_from_bytes(stored_player().player_id.to_bytes()).unwrap(),
            ))
            .unwrap()
            .1
        else {
            panic!("indexed player")
        };
        assert_eq!(captured.current.position, [8.5, 80.0, 8.5]);
        assert!(
            !residents
                .runtimes
                .keys()
                .any(|key| matches!(key, ActorKey::Hostile(_) | ActorKey::Passive(_)))
        );
        let settled_drops = drops(&mut state);
        assert!(settled_drops.iter().all(|d| {
            (d.stack.item == 45 && (1..=2).contains(&d.stack.count))
                || (d.stack.item == 53 && (1..=3).contains(&d.stack.count))
                || (d.stack.item == domain::items::ITEM_LEATHER && (1..=2).contains(&d.stack.count))
        }));
        assert!(
            settled_drops
                .iter()
                .any(|d| d.stack.item == 53 && (1..=3).contains(&d.stack.count))
        );
        let third = state.advance_tick(TickBudget::full()).unwrap();
        assert!(!third.events.iter().any(|e| matches!(
            e.event(),
            Event::HostileDespawn(_) | Event::PassiveDespawn(_)
        )));
        assert_eq!(drops(&mut state).len(), settled_drops.len());
        state.begin_close();
        state.run_final(&mut AuthoritativeFinalReducer).unwrap();
        store.flush(deadline(), &mut state, &RealClock).unwrap();
        store.close(deadline()).unwrap();
        let mut disk = DiskStore::open(&root.0, options()).unwrap();
        let LoadedValue::Hostiles(h) = disk.load(SaveKey::Hostiles).unwrap() else {
            panic!("hostiles")
        };
        let LoadedValue::Passives(p) = disk.load(SaveKey::Passives).unwrap() else {
            panic!("passives")
        };
        assert!(h.records.is_empty());
        assert!(p.records.is_empty());
        assert_eq!(h.revision, 10);
        assert_eq!(p.revision, 6);
        disk.close().unwrap();
    }
    #[test]
    fn actual_quiet_removal_preserves_independent_shard_without_duplicate_loot() {
        let root = Root::new();
        let (mut state, mut store, _, _) = setup(&root, 19);
        let mut residents = state.residents();
        let hostile = ActorKey::Hostile(HostileId::try_new(1).unwrap());
        let passive = ActorKey::Passive(PassiveId::try_new(1).unwrap());
        for actor in &mut residents.actors {
            if actor.key == hostile || actor.key == passive {
                let position = if actor.key == hostile {
                    [1000.5, 80.0, 1000.5]
                } else {
                    [3.5, -65.0, 3.5]
                };
                actor.motion = domain::MotionState::new(domain::MotionStateParts {
                    position: domain::FiniteVec3::try_new(position).unwrap(),
                    velocity: domain::FiniteVec3::try_new([0.0; 3]).unwrap(),
                    on_ground: false,
                });
                match &mut actor.body {
                    ActorBody::Hostile(body) => {
                        body.position = position;
                        body.velocity = [0.0; 3];
                    }
                    ActorBody::Passive(body) => {
                        body.position = position;
                        body.velocity = [0.0; 3];
                    }
                    _ => unreachable!(),
                }
            }
        }
        let ActorAux::Hostile(aux) = &mut residents.runtimes.get_mut(&hostile).unwrap().aux else {
            panic!("hostile runtime")
        };
        aux.no_action_ticks = 599;
        let projectile = ProjectileRecord {
            id: domain::ProjectileId::try_new(41).unwrap(),
            owner: hostile,
            dimension: Dimension::OVERWORLD,
            position: domain::FiniteVec3::try_new([8.5, 85.0, 8.5]).unwrap(),
            velocity: domain::FiniteVec3::try_new([1.0, 0.0, 0.0]).unwrap(),
            kind: domain::ProjectileKind::Shard,
            base_damage: 3.0,
            critical: false,
            stuck: None,
            age: 0,
        };
        residents.projectiles.push(projectile.clone());
        state.commit_residents(residents);
        let publication = state.advance_tick(TickBudget::full()).unwrap();
        assert!(publication.events.iter().any(|e|matches!(e.event(),Event::PassiveDespawn(batch)
            if batch.despawns()==[PassiveDespawnRecord::new(PassiveId::try_new(1).unwrap(),PassiveDespawnReason::Vanished)])));
        assert!(
            !state
                .residents()
                .actors
                .iter()
                .any(|a| a.key == hostile || a.key == passive)
        );
        assert!(drops(&mut state).is_empty());
        let first = state.residents().projectiles[0].clone();
        assert_eq!(first.owner, hostile);
        assert_eq!(first.age, 1);
        assert_ne!(first.position, projectile.position);
        let publication = state.advance_tick(TickBudget::full()).unwrap();
        assert!(!publication.events.iter().any(|e| matches!(
            e.event(),
            Event::HostileDespawn(_) | Event::PassiveDespawn(_)
        )));
        assert_eq!(state.residents().projectiles[0].age, 2);
        assert_ne!(state.residents().projectiles[0].position, first.position);
        assert!(drops(&mut state).is_empty());
        store.close(deadline()).unwrap();
    }
    #[test]
    fn actual_missing_disk_families_stay_fileless_after_ordinary_final_and_flush() {
        let root = Root::new();
        let mut disk = DiskStore::open(&root.0, options()).unwrap();
        for key in [SaveKey::Hostiles, SaveKey::Passives] {
            assert_eq!(
                disk.load(key),
                Err(ServerError::Io {
                    operation: Operation::Load,
                    kind: std::io::ErrorKind::NotFound
                })
            );
        }
        let mut state = base();
        state
            .enable_mob_persistence(
                HostileMobs {
                    revision: 0,
                    records: vec![],
                },
                PassiveMobs {
                    revision: 0,
                    records: vec![],
                },
            )
            .unwrap();
        let mut store = AutosaveScheduler::try_new(
            SchedulerConfig::default(),
            StoreMailbox::try_new_background(
                StoreLimits::try_new(StoreLimitsParts {
                    workers: 2,
                    player_snapshots: 16,
                    companion_snapshots: 3,
                    hostile_snapshots: 3,
                    passive_snapshots: 3,
                    metadata_snapshots: 1,
                    max_owned_chunks: 8,
                    max_owned_encoded_bytes: 4_194_304,
                })
                .unwrap(),
                disk,
            )
            .unwrap(),
        )
        .unwrap();
        state.advance_tick(TickBudget::full()).unwrap();
        state.begin_close();
        state.run_final(&mut AuthoritativeFinalReducer).unwrap();
        store.flush(deadline(), &mut state, &RealClock).unwrap();
        store.close(deadline()).unwrap();
        assert!(!root.0.join("hostile_mobs.bin").exists());
        assert!(!root.0.join("passive_mobs.bin").exists());
    }
    #[test]
    fn actual_corrupt_and_io_aggregate_loads_are_hard_failures() {
        for family in [SaveKey::Hostiles, SaveKey::Passives] {
            for io_error in [false, true] {
                let root = Root::new();
                let mut disk = DiskStore::open(&root.0, options()).unwrap();
                let name = if family == SaveKey::Hostiles {
                    "hostile_mobs.bin"
                } else {
                    "passive_mobs.bin"
                };
                let path = root.0.join(name);
                if io_error {
                    fs::create_dir(path).unwrap();
                    assert!(matches!(
                        disk.load(family.clone()),
                        Err(ServerError::Io { .. })
                    ));
                } else {
                    fs::write(path, b"corrupt").unwrap();
                    assert!(matches!(
                        disk.load(family.clone()),
                        Err(ServerError::Storage {
                            kind: StorageFailure::Corrupt,
                            ..
                        })
                    ));
                }
                let state = base();
                assert!(!state.mob_persistence_enabled());
                assert!(state.residents().actors.is_empty());
                disk.close().unwrap();
            }
        }
    }
    #[test]
    fn actual_disk_failure_retries_exact_old_roster_then_flushes_newer_native_death() {
        use server::store::io::{DiskIo, IoPhase};
        use std::{
            io::{self, Write},
            sync::{Arc, Mutex, atomic::AtomicBool},
        };
        struct FailOnce {
            armed: Arc<AtomicBool>,
            attempts: Arc<Mutex<Vec<Vec<u8>>>>,
            hostile_payload: bool,
        }
        impl DiskIo for FailOnce {
            fn write(&mut self, file: &mut fs::File, bytes: &[u8]) -> io::Result<usize> {
                self.hostile_payload = bytes.starts_with(b"MHST");
                if bytes.starts_with(b"MHST") {
                    self.attempts.lock().unwrap().push(bytes.to_vec());
                }
                file.write(bytes)
            }
            fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> io::Result<()> {
                if point == IoFaultPoint::TempSync
                    && phase == IoPhase::Before
                    && self.hostile_payload
                    && self.armed.swap(false, Ordering::AcqRel)
                {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Ok(())
            }
        }
        let root = Root::new();
        let (mut state, mut store, _, _) = setup(&root, 19);
        autosave(&mut state, &mut store);
        store.close(deadline()).unwrap();
        assert_eq!(state.actor_save_current(&SaveKey::Hostiles).unwrap().0, 10);
        state.advance_tick(TickBudget::full()).unwrap();
        let (_, SaveValue::Hostiles(old)) = state.actor_save_current(&SaveKey::Hostiles).unwrap()
        else {
            panic!("old")
        };
        let mut old = old.clone();
        old.revision = 11;
        let armed = Arc::new(AtomicBool::new(true));
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let disk = DiskStore::with_io(
            &root.0,
            options(),
            Box::new({
                let armed = armed.clone();
                let attempts = attempts.clone();
                move || {
                    Box::new(FailOnce {
                        armed: armed.clone(),
                        attempts: attempts.clone(),
                        hostile_payload: false,
                    })
                }
            }),
        )
        .unwrap();
        let mut store = AutosaveScheduler::try_new(
            SchedulerConfig::default(),
            StoreMailbox::try_new_background(
                StoreLimits::try_new(StoreLimitsParts {
                    workers: 2,
                    player_snapshots: 16,
                    companion_snapshots: 3,
                    hostile_snapshots: 3,
                    passive_snapshots: 3,
                    metadata_snapshots: 1,
                    max_owned_chunks: 8,
                    max_owned_encoded_bytes: 4_194_304,
                })
                .unwrap(),
                disk,
            )
            .unwrap(),
        )
        .unwrap();
        let until = deadline();
        let mut tick = 6000;
        loop {
            store.drive_workers();
            store
                .poll_tick(tick, SaveBudget::default(), &mut state)
                .unwrap();
            if store.pending_retry_jobs() > 0 {
                break;
            }
            assert!(!until.expired(Instant::now()));
            tick += 1;
            thread::yield_now();
        }
        assert_eq!(
            store.last_error(),
            Some(ServerError::Io {
                operation: Operation::SyncPayload,
                kind: io::ErrorKind::PermissionDenied
            })
        );
        assert_eq!(
            attempts.lock().unwrap()[0],
            storage::encode_hostile_mobs(&old).unwrap()
        );
        let mut residents = state.residents();
        let key = ActorKey::Hostile(HostileId::try_new(1).unwrap());
        let ActorAux::Hostile(aux) = &mut residents.runtimes.get_mut(&key).unwrap().aux else {
            panic!("hostile runtime")
        };
        aux.fire_ticks = 20;
        let ActorBody::Hostile(body) = &mut residents
            .actors
            .iter_mut()
            .find(|a| a.key == key)
            .unwrap()
            .body
        else {
            panic!("hostile")
        };
        body.fire_ticks = 20;
        state.commit_residents(residents);
        state.advance_tick(TickBudget::full()).unwrap();
        assert!(
            !state
                .residents()
                .actors
                .iter()
                .any(|actor| actor.key == key)
        );
        let (_, SaveValue::Hostiles(current)) =
            state.actor_save_current(&SaveKey::Hostiles).unwrap()
        else {
            panic!("newer")
        };
        assert!(current.records.is_empty());
        assert_eq!(state.actor_save_current(&SaveKey::Hostiles).unwrap().0, 10);
        state.begin_close();
        state.run_final(&mut AuthoritativeFinalReducer).unwrap();
        store.flush(deadline(), &mut state, &RealClock).unwrap();
        store.close(deadline()).unwrap();
        let attempts = attempts.lock().unwrap();
        assert_eq!(attempts.len(), 3);
        assert_eq!(attempts[0], attempts[1]);
        let mut empty = old;
        empty.revision = 12;
        empty.records.clear();
        assert_eq!(attempts[2], storage::encode_hostile_mobs(&empty).unwrap());
        let mut disk = DiskStore::open(&root.0, options()).unwrap();
        assert_eq!(
            disk.load(SaveKey::Hostiles).unwrap(),
            LoadedValue::Hostiles(HostileMobs {
                revision: 12,
                records: vec![]
            })
        );
        disk.close().unwrap();
    }
}
