fn retirement_authority(count: i32, rewrite: bool) -> AuthorityState {
    retirement_authority_with_body(count, rewrite, chunk())
}
fn retirement_authority_with_body(count: i32, rewrite: bool, template: Chunk) -> AuthorityState {
    let mut a = live();
    a.replace_chunk_wants((0..count).map(save_key).collect())
        .unwrap();
    for x in 0..count {
        let k = save_key(x);
        let r = a.reserve_chunk_load(k).unwrap();
        let id = request(x as u64 + 1);
        a.bind_chunk_load(r, id).unwrap();
        let mut body = template.clone();
        body.drops[31].generation = 17;
        body.furnaces[31].generation = 20;
        body.chests[15].generation = 21;
        let prepared = PreparedChunk::try_new(
            k,
            r.generation(),
            RecoveredChunk {
                chunk: body,
                revision: 5,
                persisted_revision: 5,
                needs_rewrite: rewrite,
                recovered: false,
            },
        )
        .unwrap();
        a.offer_acquired(AcquiredChunkEvent::Load {
            key: k,
            generation: r.generation(),
            request: id,
            result: Ok(Some(prepared)),
        })
        .unwrap();
        if x % 8 == 7 || x == count - 1 {
            let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
            ctx.apply_live_acquisition();
            ctx.commit_carried();
        }
    }
    a
}
struct RetirementDouble {
    held: Vec<super::super::chunk_retirement::RetiredChunk>,
    refusal_at: Option<usize>,
    occupied: usize,
    calls: usize,
}
impl RetirementDouble {
    fn accepting() -> Self {
        Self {
            held: vec![],
            refusal_at: None,
            occupied: 0,
            calls: 0,
        }
    }
}
impl super::super::chunk_retirement::ChunkRetirementPort for RetirementDouble {
    fn submit(
        &mut self,
        owner: super::super::chunk_retirement::RetiredChunk,
    ) -> Result<(), super::super::chunk_retirement::RejectedRetiredChunk> {
        self.calls += 1;
        if self.refusal_at == Some(self.calls) {
            return Err(super::super::chunk_retirement::RejectedRetiredChunk {
                error: ServerError::Disconnected,
                owner,
            });
        }
        self.held.push(owner);
        Ok(())
    }
    fn collect(
        &mut self,
        _: usize,
    ) -> Result<Vec<super::super::chunk_retirement::RetiredChunkId>, ServerError> {
        Ok(vec![])
    }
    fn occupied(&self) -> usize {
        self.occupied + self.held.len()
    }
    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}
#[test]
fn retirement_private_rewant_prefix_limits_and_idle_work() {
    let mut a = retirement_authority(1000, false);
    let mut port = RetirementDouble::accepting();
    a.acquisition.reset_retirement_work();
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, usize::MAX)
            .unwrap()
            .retired,
        0
    );
    assert_eq!(a.acquisition.retirement_work(), (0, 0));
    let generation = a.live_chunk_facts(save_key(0)).unwrap().generation;
    a.replace_chunk_wants((1..1000).map(save_key).collect())
        .unwrap();
    a.replace_chunk_wants((0..1000).map(save_key).collect())
        .unwrap();
    assert_eq!(
        a.live_chunk_facts(save_key(0)).unwrap().generation,
        generation
    );
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    a.replace_chunk_wants((10..1000).map(save_key).collect())
        .unwrap();
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, 0).unwrap(),
        ChunkRetirementReport::default()
    );
    assert_eq!(port.calls, 0);
    port.occupied = 8;
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    assert_eq!(port.calls, 0);
    port.occupied = 0;
    a.acquisition.reset_retirement_work();
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 1);
    assert_eq!(a.acquisition.retirement_work(), (1, 1));
    assert!(a.live_chunk_facts(save_key(0)).is_none());
    assert!(!a.residents.ready.contains_key(&save_key(0)));
    port.held.clear();
    a.acquisition.reset_retirement_work();
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, usize::MAX)
            .unwrap()
            .retired,
        8
    );
    assert_eq!(a.acquisition.retirement_work(), (8, 8));
    assert!(a.live_chunk_facts(save_key(9)).is_some());
    assert_eq!(a.residents.ready.len(), 991);
    let calls = port.calls;
    a.acquisition.reset_retirement_work();
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, usize::MAX)
            .unwrap()
            .retired,
        0
    );
    assert_eq!(port.calls, calls);
    assert_eq!(a.acquisition.retirement_work(), (0, 0));

    let mut a = retirement_authority(2, false);
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let mut port = RetirementDouble::accepting();
    port.refusal_at = Some(2);
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, 8).unwrap(),
        ChunkRetirementReport {
            retired: 1,
            first_error: Some(ServerError::Disconnected),
        }
    );
    assert!(a.live_chunk_facts(save_key(0)).is_none());
    assert!(a.residents.ready.contains_key(&save_key(1)));
    assert_eq!(port.held.len(), 1);
}
#[test]
fn retirement_private_refusal_restores_every_node_and_capture() {
    let mut a = retirement_authority(1, false);
    for index in 0..4096 {
        let pos = BlockPos::new(index % 16, -64 + index / 256, index / 16 % 16);
        a.residents.blocks.insert(
            (key(), pos),
            BlockObservation::try_new(key(), 1, 7 + index as u64, pos, 0).unwrap(),
        );
    }
    let addresses: BTreeMap<_, _> = (&a.residents.blocks)
        .into_iter()
        .map(|(k, v)| {
            (
                *k,
                (
                    std::ptr::from_ref(k) as usize,
                    std::ptr::from_ref(v) as usize,
                    *v,
                ),
            )
        })
        .collect();
    let old = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    let old_body = match &old.value {
        SaveValue::ChunkView(v) => v.materialize(),
        _ => unreachable!(),
    };
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let facts = a.live_chunk_facts(key()).unwrap();
    let slots = (
        a.residents.drops[&key()].slots.clone(),
        a.residents.container_chunks[&key()].furnaces.clone(),
        a.residents.container_chunks[&key()].chests.clone(),
    );
    let stats = a.save_stats();
    world::reset_ready_clones();
    let mut port = RetirementDouble::accepting();
    port.refusal_at = Some(1);
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, 1).unwrap().first_error,
        Some(ServerError::Disconnected)
    );
    assert_eq!(world::ready_clones(), 0);
    assert_eq!(a.live_chunk_facts(key()), Some(facts));
    assert_eq!(a.residents.blocks.len(), 4096);
    assert_eq!(a.residents.drops[&key()].slots, slots.0);
    assert_eq!(a.residents.container_chunks[&key()].furnaces, slots.1);
    assert_eq!(a.residents.container_chunks[&key()].chests, slots.2);
    assert_eq!(a.save_stats(), stats);
    for (k, v) in &a.residents.blocks {
        assert_eq!(
            (
                std::ptr::from_ref(k) as usize,
                std::ptr::from_ref(v) as usize,
                *v
            ),
            addresses[k]
        );
    }
    let new = a
        .capture_chunk_snapshot(key(), SaveUrgency::Unload)
        .unwrap();
    assert_ne!(new.value, old.value);
    let SaveValue::ChunkView(new_view) = new.value else {
        unreachable!()
    };
    assert_eq!(
        (new_view.generation(), new_view.revision()),
        (facts.generation, facts.revision)
    );
    assert_eq!(new_view.materialize(), old_body);
    let SaveValue::ChunkView(old_view) = old.value else {
        unreachable!()
    };
    assert_eq!(old_view.materialize(), old_body);
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    assert_eq!(
        a.live_chunk_facts(key()).unwrap().generation,
        facts.generation
    );
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    port.refusal_at = None;
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 1);
    assert_eq!(world::ready_clones(), 0);
    let (ready, drops, containers, nodes) = port.held.pop().unwrap().into_parts();
    assert_eq!(
        (ready.key, ready.generation, ready.revision),
        (key(), facts.generation, facts.revision)
    );
    assert_eq!(drops.slots, slots.0);
    assert_eq!(containers.furnaces, slots.1);
    assert_eq!(containers.chests, slots.2);
    for (k, v) in nodes.unwrap().iter() {
        assert_eq!(
            (
                std::ptr::from_ref(k) as usize,
                std::ptr::from_ref(v) as usize,
                *v
            ),
            addresses[k]
        );
    }
}
#[test]
fn retirement_private_latest_ack_flights_rewrite_and_error_diagnostic() {
    let mut a = retirement_authority(1, false);
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    for block in [1, 2] {
        let observed = ctx
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(0, -64, 0))
            .unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, block).unwrap()],
            )
            .unwrap();
    }
    ctx.commit_carried();
    drop(ctx);
    assert_eq!(a.live_chunk_facts(key()).unwrap().revision, 6);
    assert_eq!(
        a.residents
            .blocks
            .get(&(key(), BlockPos::new(0, -64, 0)))
            .unwrap()
            .revision,
        7
    );
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let old = a.select(SaveMode::Urgent, SaveBudget::default());
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(1, -64, 0))
        .unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 1).unwrap()],
        )
        .unwrap();
    ctx.commit_carried();
    drop(ctx);
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    assert_eq!(a.live_chunk_facts(key()).unwrap().revision, 7);
    assert_eq!(
        a.residents
            .blocks
            .get(&(key(), BlockPos::new(0, -64, 0)))
            .unwrap()
            .revision,
        7
    );
    let mut port = RetirementDouble::accepting();
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    assert_eq!(a.apply_completion(save_completion(old, true)).acked, 1);
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    let current = a.select(SaveMode::Urgent, SaveBudget::default());
    let mut failed = save_completion(current.clone(), false);
    failed.error = Some(ServerError::Disconnected);
    a.apply_completion(failed);
    assert_eq!(a.save_stats().in_flight, 1);
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    a.return_dirty(current.into_iter().next().unwrap());
    assert_eq!(a.save_stats().in_flight, 0);
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    let latest = a.select(SaveMode::Urgent, SaveBudget::default());
    a.acquisition.save_error(key(), ServerError::Disconnected);
    assert_eq!(a.apply_completion(save_completion(latest, true)).acked, 1);
    assert_eq!(a.live_chunk_error(key()), Some(&ServerError::Disconnected));
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 1);
    let mut a = retirement_authority(1, true);
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let rewrite = a.live_chunk_facts(key()).unwrap();
    assert_eq!(
        (
            rewrite.revision,
            rewrite.persisted_revision,
            rewrite.needs_rewrite
        ),
        (5, 5, true)
    );
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 0);
    let selected = a.select(SaveMode::Urgent, SaveBudget::default());
    a.apply_completion(save_completion(selected, true));
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 1);
}
#[test]
fn retirement_private_defensive_guards_and_phase() {
    let mut port = RetirementDouble::accepting();
    let mut legacy = authority();
    assert!(legacy.retire_unwanted_chunks(&mut port, 0).is_err());
    let mut a = retirement_authority(1, false);
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(0, -64, 0))
        .unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 1).unwrap()],
        )
        .unwrap();
    drop(ctx);
    assert_eq!(
        a.retire_unwanted_chunks(&mut port, 0),
        Err(ServerError::Internal {
            invariant: "uncommitted chunk retirement"
        })
    );
    assert_eq!(port.calls, 0);
    let mut sparse = retirement_authority(1, false);
    let reference = ContainerRef::try_new(key().pos, domain::ContainerKind::Chest, 0, 1).unwrap();
    sparse.residents.containers.insert(
        reference,
        ContainerRecord {
            reference,
            revision: 5,
            slots: ContainerSlots::Chest(std::array::from_fn(|_| Default::default())),
        },
    );
    assert_eq!(
        sparse.retire_unwanted_chunks(&mut port, 0),
        Err(ServerError::Internal {
            invariant: "managed sparse containers"
        })
    );
    let mut closing = retirement_authority(1, false);
    closing.replace_chunk_wants(BTreeSet::new()).unwrap();
    closing.phase = ServerPhase::Closing;
    assert_eq!(
        closing
            .retire_unwanted_chunks(&mut port, 1)
            .unwrap()
            .retired,
        1
    );
    closing.phase = ServerPhase::Closed;
    assert_eq!(
        closing.retire_unwanted_chunks(&mut port, 0),
        Err(ServerError::InvalidState {
            phase: ServerPhase::Closed
        })
    );
    for missing in 0..5 {
        let mut a = retirement_authority(1, false);
        a.replace_chunk_wants(BTreeSet::new()).unwrap();
        match missing {
            0 => {
                a.residents.ready.remove(&key());
            }
            1 => a.residents.ready.get_mut(&key()).unwrap().generation += 1,
            2 => {
                a.residents.drops.remove(&key());
            }
            3 => {
                a.residents.container_chunks.remove(&key());
            }
            _ => a.residents.ready.get_mut(&key()).unwrap().key = save_key(8),
        }
        let counts = (
            a.residents.ready.len(),
            a.residents.drops.len(),
            a.residents.container_chunks.len(),
        );
        assert_eq!(
            a.retire_unwanted_chunks(&mut port, 1).unwrap(),
            ChunkRetirementReport {
                retired: 0,
                first_error: Some(ServerError::Internal {
                    invariant: "managed chunk ownership"
                })
            }
        );
        assert_eq!(
            (
                a.residents.ready.len(),
                a.residents.drops.len(),
                a.residents.container_chunks.len()
            ),
            counts
        );
        assert!(a.live_chunk_facts(key()).is_some());
    }
}

#[test]
fn retirement_private_scalar_schedule_view_and_anchor_survive_detach() {
    use domain::ContainerKind;
    use protocol::{LoginStart, admit_login};
    let mut body = chunk();
    body.sections[0].single = 45;
    body.sections[1].single = 11;
    body.chests[0].generation = 1;
    body.chests[0].active = true;
    body.chests[0].block_index = 4096;
    let mut a = retirement_authority_with_body(1, false, body);
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let login = LoginStart::new(player, "Ada", 8).unwrap();
    let admitted =
        admit_login(LoginStart::decode_inbound(&login.encode().unwrap()).unwrap()).unwrap();
    let session = a.admit(admitted, TransportKind::Memory).unwrap();
    let reference = ContainerRef::try_new(key().pos, ContainerKind::Chest, 0, 1).unwrap();
    assert!(
        a.residents.container_chunks[&key()]
            .record(key(), reference)
            .is_some()
    );
    let lease = ViewLease::new(session, reference);
    a.views.insert(session, lease);
    let pos = BlockPos::new(0, -64, 0);
    let other_player =
        PlayerId::try_from_bytes([2, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 2]).unwrap();
    let other_login = LoginStart::new(other_player, "Bea", 8).unwrap();
    let other_admitted =
        admit_login(LoginStart::decode_inbound(&other_login.encode().unwrap()).unwrap()).unwrap();
    let anchor_session = a.admit(other_admitted, TransportKind::Memory).unwrap();
    let actor = ActorKey::Player(anchor_session);
    let mut inventory = InventoryRecord::empty();
    inventory.crafting_size = domain::CraftingSize::Workbench;
    a.residents.inventories.insert(actor, inventory.clone());
    let runtime = ActorRuntime {
        item_cooldowns: domain::ItemCooldowns::default(),
        drag: None,
        key: actor,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: Some(pos),
        },
    };
    a.residents.runtimes.insert(actor, runtime.clone());
    a.fluid_schedule.enqueue_fluid(key(), pos, 100);
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let mut port = RetirementDouble::accepting();
    assert_eq!(a.retire_unwanted_chunks(&mut port, 1).unwrap().retired, 1);
    assert_eq!(a.views.get(&session), Some(&lease));
    assert_eq!(a.residents.inventories.get(&actor), Some(&inventory));
    assert_eq!(a.residents.runtimes.get(&actor), Some(&runtime));
    assert_eq!(
        a.fluid_schedule.fluid_due(Dimension::OVERWORLD, pos),
        Some(100)
    );
    assert_eq!(a.fluid_schedule.pending_fluid(Dimension::OVERWORLD), 1);
    let ctx = TickContext::for_tick(&mut a, TickBudget::full());
    assert!(ctx.read().observation(Dimension::OVERWORLD, pos).is_none());
}
#[test]
fn live_save_actual_owned_commit_old_ack_fresh_refusal_and_settled_cycles() {
    use crate::core::{chunk_driver::ChunkDriver, generation_worker::GenerationPool};
    use crate::store::{
        disk::{DiskOptions, DiskStore},
        mailbox::StoreMailbox,
        scheduler::{AutosaveScheduler, SchedulerConfig},
    };
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };
    use storage::{
        BANK_A_START_SECTOR, BANK_B_START_SECTOR, BANK_SIZE, RegionKey, SECTOR_SIZE,
        decode_region_bank,
    };
    struct Root(std::path::PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn deadline() -> Deadline {
        Deadline::after(Instant::now(), Duration::from_secs(10)).unwrap()
    }
    fn complete(store: &mut AutosaveScheduler<DiskStore>, ticket: SaveTicket) -> SaveCompletion {
        let until = deadline();
        loop {
            store.drive_workers();
            if let SavePoll::Completed(c) = StoreHandle::poll(store, ticket) {
                return c;
            }
            assert!(!until.expired(Instant::now()));
            thread::yield_now();
        }
    }
    fn scheduler(disk: DiskStore, bytes: usize) -> AutosaveScheduler<DiskStore> {
        AutosaveScheduler::try_new(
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
                    max_owned_encoded_bytes: bytes,
                })
                .unwrap(),
                disk,
            )
            .unwrap(),
        )
        .unwrap()
    }
    let root = Root(std::env::temp_dir().join(
        format!("mornlea-owned-live-save-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()),
    ));
    let mut a = authority();
    let metadata = a.metadata.clone();
    let options = || DiskOptions {
        region_handle_cap: 1,
        create: metadata.clone(),
    };
    let mut disk = DiskStore::open(&root.0, options()).unwrap();
    let expected = chunk();
    for revision in [7, 8] {
        let mut value = expected.clone();
        if revision == 8 {
            value.sections[0].single = 3;
        }
        let snapshot = OwnedSnapshot::try_new(
            SaveKey::Chunk(key()),
            revision,
            4096,
            SaveUrgency::Autosave,
            SaveValue::Chunk(storage::ChunkSave {
                key: storage::ChunkKey {
                    dimension: 0,
                    x: 0,
                    z: 0,
                },
                revision,
                chunk: value,
            }),
        )
        .unwrap();
        let c = disk.write(
            SaveTicket::try_from_raw(revision).unwrap(),
            SaveRequest {
                snapshots: vec![snapshot],
            },
        );
        assert!(c.error.is_none());
    }
    disk.close().unwrap();
    let path = root.0.join("dimensions/0/regions/r.0.0.region");
    let mut bytes = fs::read(&path).unwrap();
    let rk = RegionKey {
        dimension: 0,
        x: 0,
        z: 0,
    };
    let banks: Vec<_> = [BANK_A_START_SECTOR, BANK_B_START_SECTOR]
        .into_iter()
        .map(|sector| {
            let at = sector as usize * SECTOR_SIZE as usize;
            decode_region_bank(rk, &bytes[at..at + BANK_SIZE], bytes.len() as i64).unwrap()
        })
        .collect();
    let active = banks.iter().max_by_key(|b| b.generation).unwrap();
    bytes[active.entries[0].offset_sector as usize * SECTOR_SIZE as usize] ^= 0xff;
    fs::write(path, bytes).unwrap();
    let mut store = scheduler(DiskStore::open(&root.0, options()).unwrap(), 4_194_304);
    a.enable_live_chunks().unwrap();
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    let mut driver = ChunkDriver::new();
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        1,
    )
    .unwrap();
    driver
        .start_load(&mut a, &mut store, key(), deadline())
        .unwrap();
    let until = deadline();
    loop {
        store.drive_workers();
        let r = driver.poll(&mut a, &mut store, &mut pool);
        if r.retained == 0 {
            assert!(r.first_error.is_none());
            break;
        }
        assert!(!until.expired(Instant::now()));
        thread::yield_now();
    }
    a.advance_tick(TickBudget::full()).unwrap();
    pool.close(deadline()).unwrap();
    let old = a.select(SaveMode::All, SaveBudget::default());
    let SaveValue::ChunkView(old_view) = &old[0].value else {
        panic!("view");
    };
    assert_eq!(old_view.materialize().chunk, expected);
    let old_ticket = store.submit(SaveRequest { snapshots: old }).unwrap();
    save_mutate(&mut a);
    let now = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!((now.revision, now.estimated_bytes), (10, 6212));
    world::reset_payload_work();
    world::reset_ready_clones();
    world::reset_materializations();
    assert_eq!(
        a.apply_completion(complete(&mut store, old_ticket)).acked,
        1
    );
    assert_eq!(
        (
            world::payload_work(),
            world::ready_clones(),
            world::materializations()
        ),
        ((0, 0, 0, 0), 0, 0)
    );
    let f = a.live_chunk_facts(key()).unwrap();
    assert_eq!(
        (
            f.revision,
            f.persisted_revision,
            f.needs_rewrite,
            f.recovered
        ),
        (10, 9, true, true)
    );
    store.close(deadline()).unwrap();
    let mut refusing = scheduler(DiskStore::open(&root.0, options()).unwrap(), 1);
    let selected = a.select(SaveMode::All, SaveBudget::default());
    let exact = selected[0].clone();
    let refusal = refusing
        .submit(SaveRequest {
            snapshots: selected,
        })
        .unwrap_err();
    assert_eq!(refusal.request.snapshots, vec![exact]);
    save_write(&mut a, 2);
    a.return_dirty(refusal.request.snapshots.into_iter().next().unwrap());
    let latest = a.select(SaveMode::All, SaveBudget::default());
    assert_eq!(latest[0].revision, 11);
    let SaveValue::ChunkView(view) = &latest[0].value else {
        panic!("view");
    };
    let latest_body = view.materialize().chunk;
    refusing.close(deadline()).unwrap();
    use crate::store::io::{DiskIo, IoPhase};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    struct FailWrite(Arc<AtomicBool>);
    impl DiskIo for FailWrite {
        fn boundary(&mut self, point: IoFaultPoint, phase: IoPhase) -> std::io::Result<()> {
            if point == IoFaultPoint::PayloadWrite
                && phase == IoPhase::Before
                && self.0.swap(false, Ordering::SeqCst)
            {
                return Err(std::io::ErrorKind::Other.into());
            }
            Ok(())
        }
    }
    let failure = Arc::new(AtomicBool::new(false));
    let hook_failure = failure.clone();
    let disk = DiskStore::with_io(
        &root.0,
        options(),
        Box::new(move || Box::new(FailWrite(hook_failure.clone()))),
    )
    .unwrap();
    let mut store = scheduler(disk, 4_194_304);
    a.return_dirty(latest.into_iter().next().unwrap());
    failure.store(true, Ordering::SeqCst);
    store
        .poll_tick(6000, SaveBudget::default(), &mut a)
        .unwrap();
    save_write(&mut a, 3);
    let until = deadline();
    while store.pending_retry_jobs() == 0 {
        store.drive_workers();
        store
            .poll_tick(6001, SaveBudget::default(), &mut a)
            .unwrap();
        assert!(!until.expired(Instant::now()));
        thread::yield_now();
    }
    assert_eq!(store.pending_retry_state(), vec![(1, 6021)]);
    assert_eq!(a.save_stats().in_flight, 1);
    assert_eq!(a.save_stats().dirty, 1);
    assert_eq!(a.live_chunk_facts(key()).unwrap().persisted_revision, 9);
    assert_eq!(a.live_chunk_facts(key()).unwrap().revision, 12);
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    struct RealClock;
    impl Clock for RealClock {
        fn monotonic(&self) -> Instant {
            Instant::now()
        }
        fn unix_ms(&self) -> i64 {
            0
        }
    }
    store.flush(deadline(), &mut a, &RealClock).unwrap();
    assert_eq!(a.save_stats(), SaveStats::default());
    assert_eq!(a.live_chunk_facts(key()).unwrap().persisted_revision, 12);
    for cycle in 0..64 {
        save_write(&mut a, if cycle % 2 == 0 { 1 } else { 2 });
        world::reset_payload_work();
        world::reset_ready_clones();
        world::reset_materializations();
        let target = a
            .select(SaveMode::All, SaveBudget::default())
            .pop()
            .unwrap();
        a.return_dirty(target);
        let selected = a.select(SaveMode::All, SaveBudget::default());
        let t = store
            .submit(SaveRequest {
                snapshots: selected,
            })
            .unwrap();
        assert_eq!(a.apply_completion(complete(&mut store, t)).acked, 1);
        assert_eq!(a.save_stats(), SaveStats::default());
        assert_eq!(
            (
                world::payload_work(),
                world::ready_clones(),
                world::materializations()
            ),
            ((0, 0, 0, 0), 0, 0)
        );
    }
    store.close(deadline()).unwrap();
    let mut reopened = DiskStore::open(&root.0, options()).unwrap();
    let LoadedValue::Chunk(reopened_body) = reopened.load(SaveKey::Chunk(key())).unwrap() else {
        panic!("chunk");
    };
    reopened.close().unwrap();
    assert_eq!(reopened_body.revision, 76);
    assert_eq!(reopened_body.chunk, latest_body);
    assert!(a.freeze().save_keys.is_empty());
    assert_eq!(a.acquisition.ownership_counts().0, 1);
    assert!(a.live_chunk_facts(key()).unwrap().recovered);
}
#[test]
fn live_save_defensive_capture_correlation_preserves_identity_refusal() {
    let mut a = save_authority(1, 1);
    let facts = a.live_chunk_facts(key()).unwrap();
    let SaveValue::ChunkView(before) = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap()
        .value
    else {
        panic!("immutable resident view");
    };
    a.acquisition
        .committed(key(), facts.generation, facts.revision, Some(6212));
    world::reset_payload_work();
    world::reset_ready_clones();
    world::reset_materializations();
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    assert_eq!(
        (
            world::payload_work(),
            world::ready_clones(),
            world::materializations()
        ),
        ((0, 0, 0, 0), 0, 0)
    );
    assert_eq!(a.live_chunk_facts(key()), Some(facts));
    assert_eq!(
        a.save_stats(),
        SaveStats {
            dirty: 1,
            in_flight: 0,
            estimated_unsaved_bytes: crate::store::mailbox::CHUNK_MAX_RESERVATION,
        }
    );
    assert_eq!(a.acquisition.ownership_counts().0, 1);
    assert_eq!(a.freeze().save_keys, vec![SaveKey::Chunk(key())]);
    let SaveValue::ChunkView(after) = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap()
        .value
    else {
        panic!("retained resident view");
    };
    assert_eq!(after.materialize(), before.materialize());
    let original = ServerError::Internal {
        invariant: "chunk save identity",
    };
    assert_eq!(a.live_chunk_error(key()), Some(&original));
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    assert!(a.select(SaveMode::Urgent, SaveBudget::default()).is_empty());
    assert_eq!(a.live_chunk_error(key()), Some(&original));
    assert_eq!(a.save_stats().in_flight, 0);
}
#[test]
fn live_save_invalid_private_estimate_is_conservative_and_never_eligible() {
    let mut a = save_authority(1, 1);
    let r = a.residents.ready.get_mut(&key()).unwrap();
    r.set_block(BlockPos::new(0, -64, 0), domain::blocks::BLOCK_ID_MAX);
    r.finish_tick(false);
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    assert_eq!(
        a.live_chunk_error(key()),
        Some(&ServerError::Internal {
            invariant: "chunk payload estimate"
        })
    );
    assert_eq!(
        a.save_stats(),
        SaveStats {
            dirty: 1,
            in_flight: 0,
            estimated_unsaved_bytes: crate::store::mailbox::CHUNK_MAX_RESERVATION
        }
    );
    a.acquisition.reset_save_work();
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    assert_eq!(a.acquisition.save_work(), (0, 0));
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    assert_eq!(a.save_stats().dirty, 1);
    assert_eq!(a.freeze().save_keys, vec![SaveKey::Chunk(key())]);
}
fn save_key(x: i32) -> ChunkKey {
    ChunkKey {
        pos: ChunkPos::new(x, 0),
        ..key()
    }
}
fn save_authority(n: i32, dirty: i32) -> AuthorityState {
    let mut a = live();
    a.replace_chunk_wants((0..n).map(save_key).collect())
        .unwrap();
    for x in 0..n {
        let k = save_key(x);
        let r = a.reserve_chunk_load(k).unwrap();
        let id = request(x as u64 + 1);
        a.bind_chunk_load(r, id).unwrap();
        let p = PreparedChunk::try_new(
            k,
            r.generation(),
            RecoveredChunk {
                chunk: chunk(),
                revision: 9,
                persisted_revision: if x < dirty { 7 } else { 9 },
                needs_rewrite: x < dirty,
                recovered: x < dirty,
            },
        )
        .unwrap();
        a.offer_acquired(AcquiredChunkEvent::Load {
            key: k,
            generation: r.generation(),
            request: id,
            result: Ok(Some(p)),
        })
        .unwrap();
        if x % 8 == 7 || x == n - 1 {
            a.advance_tick(TickBudget::full()).unwrap();
        }
    }
    a
}
fn save_completion(snapshots: Vec<OwnedSnapshot>, committed: bool) -> SaveCompletion {
    let submitted: Vec<_> = snapshots
        .iter()
        .map(|s| (s.key.clone(), s.revision))
        .collect();
    SaveCompletion {
        ticket: SaveTicket::try_from_raw(1).unwrap(),
        snapshots,
        committed: if committed { submitted.clone() } else { vec![] },
        submitted,
        error: None,
    }
}
fn save_mutate(a: &mut AuthorityState) {
    save_write(a, 1);
}
fn save_write(a: &mut AuthorityState, block: u16) {
    let mut ctx = TickContext::for_tick(a, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(0, -64, 0))
        .unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, block).unwrap()],
        )
        .unwrap();
    ctx.commit_carried();
}
#[test]
fn live_save_priority_budget_and_eight_flights_span_repeated_selections() {
    let mut a = save_authority(10, 10);
    a.replace_chunk_wants((0..8).map(save_key).collect())
        .unwrap();
    let urgent = a.select(
        SaveMode::Urgent,
        SaveBudget {
            chunks: 0,
            estimated_bytes: 0,
        },
    );
    assert_eq!(urgent.len(), 1);
    assert_eq!(urgent[0].key, SaveKey::Chunk(save_key(8)));
    assert_eq!(urgent[0].urgency, SaveUrgency::Unload);
    let urgent2 = a.select(SaveMode::Urgent, SaveBudget::default());
    assert_eq!(urgent2[0].key, SaveKey::Chunk(save_key(9)));
    assert!(a.select(SaveMode::Urgent, SaveBudget::default()).is_empty());
    let selected = a.select(SaveMode::All, SaveBudget::default());
    assert_eq!(selected.len(), 6);
    assert_eq!(selected[0].key, SaveKey::Chunk(save_key(0)));
    assert_eq!(
        a.save_stats(),
        SaveStats {
            dirty: 10,
            in_flight: 8,
            estimated_unsaved_bytes: 18 * 4144
        }
    );
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    a.return_dirty(urgent[0].clone());
    let again = a.select(
        SaveMode::All,
        SaveBudget {
            chunks: 3,
            estimated_bytes: 1,
        },
    );
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].key, urgent[0].key);
    assert_ne!(again[0], urgent[0]);
    let frozen = a.freeze();
    assert_eq!(frozen.save_keys.len(), 10);
    a.begin_close();
    a.return_dirty(again[0].clone());
    assert_eq!(a.select(SaveMode::All, SaveBudget::default()).len(), 1);
    a.mark_closed();
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
}
#[test]
fn live_save_stops_at_first_nonfit_without_skipping_a_smaller_later_key() {
    let mut a = save_authority(3, 3);
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(16, -64, 0))
        .unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 1).unwrap()],
        )
        .unwrap();
    ctx.commit_carried();
    drop(ctx);
    let selected = a.select(
        SaveMode::All,
        SaveBudget {
            chunks: 3,
            estimated_bytes: 8288,
        },
    );
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].key, SaveKey::Chunk(save_key(0)));
    assert_eq!(a.save_stats().in_flight, 1);
    a.return_dirty(selected.into_iter().next().unwrap());
    let counted = a.select(
        SaveMode::All,
        SaveBudget {
            chunks: 2,
            estimated_bytes: usize::MAX,
        },
    );
    assert_eq!(counted.len(), 2);
    assert_eq!(counted[1].key, SaveKey::Chunk(save_key(1)));
    assert_eq!(counted[1].estimated_bytes, 6212);
    assert_eq!(a.save_stats().in_flight, 2);
}
#[test]
fn live_save_current_estimate_old_ack_and_exact_fresh_refusal() {
    let mut a = save_authority(1, 1);
    let old = a
        .select(SaveMode::All, SaveBudget::default())
        .pop()
        .unwrap();
    save_mutate(&mut a);
    assert_eq!(a.save_stats().estimated_unsaved_bytes, 4144 + 6212);
    let sibling = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    a.return_dirty(sibling);
    assert_eq!(a.save_stats().in_flight, 1);
    assert!(a.select(SaveMode::All, SaveBudget::default()).is_empty());
    let ack = a.apply_completion(save_completion(vec![old.clone()], true));
    assert_eq!(ack.acked, 1);
    let f = a.live_chunk_facts(key()).unwrap();
    assert_eq!(
        (
            f.revision,
            f.persisted_revision,
            f.needs_rewrite,
            f.recovered
        ),
        (10, 9, true, true)
    );
    assert_eq!(a.save_stats().estimated_unsaved_bytes, 6212);
    let current = a
        .select(SaveMode::All, SaveBudget::default())
        .pop()
        .unwrap();
    a.return_dirty(old);
    assert_eq!(a.save_stats().in_flight, 1);
    let report = a.apply_completion(save_completion(vec![current], true));
    assert_eq!(report.acked, 1);
    assert_eq!(a.save_stats(), SaveStats::default());
    assert!(a.live_chunk_facts(key()).unwrap().recovered);
    assert!(!a.live_chunk_facts(key()).unwrap().needs_rewrite);
}
#[test]
fn live_save_failure_keeps_exact_capture_and_current_target_charged() {
    let mut a = save_authority(1, 1);
    let old = a
        .select(SaveMode::All, SaveBudget::default())
        .pop()
        .unwrap();
    save_mutate(&mut a);
    let before = a.save_stats();
    let mut c = save_completion(vec![old.clone()], false);
    c.error = Some(ServerError::Cancelled);
    let report = a.apply_completion(c);
    assert_eq!((report.acked, report.released), (0, 1));
    assert_eq!(report.retry, vec![old.clone()]);
    assert_eq!(report.errors, vec![ServerError::Cancelled]);
    assert_eq!(a.save_stats(), before);
    a.return_dirty(old);
    let latest = a
        .select(SaveMode::All, SaveBudget::default())
        .pop()
        .unwrap();
    assert_eq!((latest.revision, latest.estimated_bytes), (10, 6212));
}
#[test]
fn live_save_completion_defenses_validate_whole_batch_before_mutation() {
    let mut a = save_authority(2, 2);
    let selected = a.select(SaveMode::All, SaveBudget::default());
    let before = a.save_stats();
    let sibling = a
        .capture_chunk_snapshot(save_key(1), SaveUrgency::Autosave)
        .unwrap();
    let mut wrong = selected.clone();
    wrong[1] = sibling;
    let mut duplicate_committed = save_completion(selected.clone(), true);
    duplicate_committed.committed = vec![(selected[0].key.clone(), selected[0].revision); 2];
    for c in [
        duplicate_committed,
        save_completion(wrong, true),
        save_completion(vec![selected[0].clone(), selected[0].clone()], true),
    ] {
        let report = a.apply_completion(c);
        assert_eq!(
            report.errors,
            vec![ServerError::Internal {
                invariant: "save completion identity"
            }]
        );
        assert_eq!((report.acked, report.released), (0, 0));
        assert_eq!(a.save_stats(), before);
        assert_eq!(a.live_chunk_facts(key()).unwrap().persisted_revision, 7);
    }
    for lane in 0..3 {
        let mut c = save_completion(selected.clone(), true);
        match lane {
            0 => c.snapshots = vec![selected[0].clone(); 9],
            1 => c.submitted = vec![(selected[0].key.clone(), 9); 10],
            _ => c.committed = vec![(selected[0].key.clone(), 9); 11],
        }
        assert_eq!(
            a.apply_completion(c).errors,
            vec![ServerError::Capacity {
                resource: Resource::SaveChunks,
                limit: 8,
                observed: 9 + lane
            }]
        );
        assert_eq!(a.save_stats(), before);
    }
    a.acquisition.records_test_generation(save_key(1), 99);
    assert_eq!(
        a.apply_completion(save_completion(selected.clone(), true))
            .errors,
        vec![ServerError::Internal {
            invariant: "chunk save identity"
        }]
    );
    assert_eq!(a.save_stats(), before);
    a.acquisition.records_test_generation(save_key(1), 2);
    a.acquisition.committed(save_key(1), 2, 8, Some(4096));
    assert_eq!(
        a.apply_completion(save_completion(selected, true)).errors,
        vec![ServerError::Internal {
            invariant: "chunk save identity"
        }]
    );
    assert_eq!(a.live_chunk_facts(key()).unwrap().persisted_revision, 7);
}
#[test]
fn live_save_unknown_target_metadata_lane_and_manual_isolation() {
    let mut a = save_authority(1, 1);
    let unknown = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(
        a.remember_dirty(unknown.clone()),
        Err(ServerError::InvalidInput {
            field: "manual_live_snapshot"
        })
    );
    assert_eq!(
        a.apply_completion(save_completion(vec![unknown], true))
            .acked,
        0
    );
    let metadata = a.try_metadata_snapshot().unwrap();
    assert_eq!(
        a.apply_completion(save_completion(vec![metadata], true))
            .acked,
        1
    );
    assert_eq!(a.save_stats().dirty, 1);
    let mut legacy = authority();
    let metadata = legacy.metadata_snapshot();
    legacy.remember_dirty(metadata).unwrap();
    assert!(legacy.enable_live_chunks().is_err());
    let _ = legacy.select(SaveMode::All, SaveBudget::default());
    assert!(legacy.enable_live_chunks().is_err());
}
#[test]
fn live_save_thousand_clean_records_have_bounded_work() {
    let mut a = save_authority(1000, 1);
    world::reset_payload_work();
    world::reset_ready_clones();
    world::reset_materializations();
    a.acquisition.reset_save_work();
    assert_eq!(a.save_stats().dirty, 1);
    assert_eq!(a.acquisition.save_work(), (0, 0));
    let first = a.select(SaveMode::All, SaveBudget::default());
    assert_eq!(first.len(), 1);
    assert_eq!(a.acquisition.save_work(), (1, 0));
    assert_eq!(a.apply_completion(save_completion(first, true)).acked, 1);
    assert_eq!(a.acquisition.save_work(), (1, 2));
    assert_eq!(
        (
            world::ready_clones(),
            world::materializations(),
            world::payload_work()
        ),
        (0, 0, (0, 0, 0, 0))
    );
    assert_eq!(a.acquisition.ownership_counts().0, 1000);
    assert!(a.freeze().save_keys.is_empty());
}

use super::super::world::{self, PreparedChunk};
use super::*;
use domain::{BlockPos, ChunkPos, FiniteVec3};
use storage::{ContainerSnapshot, ItemStack, StorageKind};
fn key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }
}
fn request(n: u64) -> ChunkRequestId {
    ChunkRequestId::try_new(n).unwrap()
}
fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
}
fn chunk() -> Chunk {
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![]
            };
            24
        ],
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(Default::default).take(32).collect(),
        furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
        chests: std::iter::repeat_with(Default::default).take(16).collect(),
    }
}
fn prepared(generation: u64) -> PreparedChunk {
    PreparedChunk::try_new(
        key(),
        generation,
        RecoveredChunk {
            chunk: chunk(),
            revision: 9,
            persisted_revision: 7,
            needs_rewrite: true,
            recovered: true,
        },
    )
    .unwrap()
}
fn live() -> AuthorityState {
    let mut a = authority();
    a.enable_live_chunks().unwrap();
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    a
}
fn queue(a: &mut AuthorityState, chunk: Chunk) {
    let r = a.reserve_chunk_load(key()).unwrap();
    a.bind_chunk_load(r, request(1)).unwrap();
    let p = PreparedChunk::try_new(
        key(),
        r.generation(),
        RecoveredChunk {
            chunk,
            revision: 9,
            persisted_revision: 7,
            needs_rewrite: true,
            recovered: true,
        },
    )
    .unwrap();
    a.offer_acquired(AcquiredChunkEvent::Load {
        key: key(),
        generation: r.generation(),
        request: request(1),
        result: Ok(Some(p)),
    })
    .unwrap();
}
fn drop_batch() -> DropBatch {
    DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Support,
            tick: 0,
            target: BlockPos::new(3, 1, 3),
        },
        Dimension::OVERWORLD,
        FiniteVec3::try_new([3.5, 1.5, 3.5]).unwrap(),
        vec![ItemStack {
            components: None,
            item: 2,
            count: 1,
            durability: 0,
        }],
        5,
    )
    .unwrap()
}
#[test]
fn live_capture_refuses_unavailable_private_payload_estimate() {
    let mut a = live();
    queue(&mut a, chunk());
    a.advance_tick(TickBudget::full()).unwrap();
    let r = a.residents.ready.get_mut(&key()).unwrap();
    r.set_block(BlockPos::new(0, -64, 0), domain::blocks::BLOCK_ID_MAX);
    r.finish_tick(false);
    assert!(
        a.capture_chunk_snapshot(key(), SaveUrgency::Autosave)
            .is_none()
    );
}

#[test]
fn live_payload_estimate_commit_and_capture_use_only_fixed_metadata() {
    let mut a = live();
    queue(&mut a, chunk());
    world::reset_payload_work();
    world::reset_ready_clones();
    world::reset_materializations();
    a.advance_tick(TickBudget::full()).unwrap();
    let old = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(world::payload_work(), (0, 0, 0, 0));
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let observed = ctx
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(0, -64, 0))
        .unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(observed, 1).unwrap()],
        )
        .unwrap();
    ctx.commit_carried();
    drop(ctx);
    let changed = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(changed.estimated_bytes, 6212);
    assert_eq!(old.estimated_bytes, 4144);
    assert_eq!(changed.revision, old.revision + 1);
    let block_states = domain::blocks::BLOCK_ID_MAX as usize;
    assert_eq!(world::payload_work(), (0, 1, 0, block_states));
    assert_eq!((world::ready_clones(), world::materializations()), (0, 0));
    let SaveValue::ChunkView(old_view) = old.value else {
        unreachable!()
    };
    let SaveValue::ChunkView(new_view) = changed.value else {
        unreachable!()
    };
    assert_eq!(world::payload_work(), (0, 1, 0, block_states));
    assert_ne!(old_view, new_view);
    assert_eq!(old_view.materialize().chunk.sections[0].single, 0);
    assert_eq!(new_view.materialize().revision, old.revision + 1);
}

#[test]
fn live_payload_estimate_uses_source_air_metric_and_retains_unloading_identity() {
    let mut a = live();
    queue(&mut a, chunk());
    a.advance_tick(TickBudget::full()).unwrap();
    let before = a.live_chunk_facts(key()).unwrap();
    let first = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    let second = a
        .capture_chunk_snapshot(key(), SaveUrgency::Autosave)
        .unwrap();
    assert_eq!(first.estimated_bytes, 4144);
    assert_eq!(second.estimated_bytes, 4144);
    assert_eq!(first.revision, before.revision);
    assert_ne!(first.value, second.value);
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let unloading = a
        .capture_chunk_snapshot(key(), SaveUrgency::Unload)
        .unwrap();
    assert_eq!(unloading.estimated_bytes, 4144);
    assert_eq!(unloading.revision, before.revision);
    assert_eq!(
        a.live_chunk_facts(key()).unwrap().persisted_revision,
        before.persisted_revision
    );
}

#[test]
fn offer_and_actual_tick_installation_clone_and_materialize_no_ready_body() {
    let mut a = live();
    let r = a.reserve_chunk_load(key()).unwrap();
    use crate::store::{
        disk::{DiskOptions, DiskStore},
        mailbox::StoreMailbox,
    };
    use std::{
        fs, thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    struct Root(std::path::PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Root(std::env::temp_dir().join(format!(
                "mornlea-live-counter-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )));
    fs::create_dir(&root.0).unwrap();
    let mut saved = chunk();
    saved.drops[31].generation = 19;
    saved.furnaces[31].generation = 20;
    saved.chests[15].generation = 21;
    let mut setup = authority();
    let mut fixture = TickContext::harness(&mut setup, TickBudget::full());
    fixture.preload_ready_chunk(ReadyChunk::try_new(key(), 1, 8, saved).unwrap());
    for (pos, block) in [(BlockPos::new(1, 1, 1), 11), (BlockPos::new(2, 1, 2), 9)] {
        let observed = fixture
            .read()
            .observation(Dimension::OVERWORLD, pos)
            .unwrap();
        fixture
            .transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, block).unwrap()],
            )
            .unwrap();
    }
    fixture.stage(RuleEffect::Drops(drop_batch())).unwrap();
    let expected = fixture.resident_snapshot().ready_snapshot().remove(0).3;
    drop(fixture);
    let deadline = || Deadline::after(Instant::now(), Duration::from_secs(5)).unwrap();
    let mut store = StoreMailbox::try_new_background(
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
        DiskStore::open(
            &root.0,
            DiskOptions {
                create: a.metadata.clone(),
                region_handle_cap: 1,
            },
        )
        .unwrap(),
    )
    .unwrap();
    let ticket = store
        .submit(SaveRequest {
            snapshots: vec![
                OwnedSnapshot::try_new(
                    SaveKey::Chunk(key()),
                    9,
                    1,
                    SaveUrgency::Autosave,
                    SaveValue::Chunk(storage::ChunkSave {
                        key: storage::ChunkKey {
                            dimension: 0,
                            x: 0,
                            z: 0,
                        },
                        revision: 9,
                        chunk: expected.clone(),
                    }),
                )
                .unwrap(),
            ],
        })
        .unwrap();
    let until = deadline();
    loop {
        store.drive_workers();
        if let SavePoll::Completed(completion) = StoreHandle::poll(&mut store, ticket) {
            assert!(completion.error.is_none());
            break;
        }
        assert!(!until.expired(Instant::now()));
        thread::yield_now();
    }
    let ticket = store
        .start_chunk(key(), r.generation(), deadline())
        .unwrap();
    a.bind_chunk_load(r, ticket).unwrap();
    let until = deadline();
    let p = loop {
        store.drive_workers();
        match store.poll_chunk(ticket) {
            ChunkLoadPoll::Loaded(Some(prepared)) => break prepared,
            ChunkLoadPoll::Pending => {
                assert!(!until.expired(Instant::now()));
                thread::yield_now();
            }
            ChunkLoadPoll::Failed(error) => panic!("real saved counter load: {error:?}"),
            ChunkLoadPoll::Loaded(None) => panic!("saved counter load was absent"),
        }
    };
    store.close(deadline()).unwrap();
    world::reset_ready_clones();
    world::reset_materializations();
    a.offer_acquired(AcquiredChunkEvent::Load {
        key: key(),
        generation: r.generation(),
        request: ticket,
        result: Ok(Some(p)),
    })
    .unwrap();
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(world::ready_clones(), 0);
    assert_eq!(world::materializations(), 0);
    let facts = a.live_chunk_facts(key()).unwrap();
    assert_eq!(
        (
            facts.revision,
            facts.persisted_revision,
            facts.needs_rewrite,
            facts.recovered
        ),
        (9, 9, false, false)
    );
    assert_eq!(
        ACQUIRE_AVAILABILITY.with(std::cell::Cell::get),
        Some((key(), false, true))
    );
    let ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let view = ctx.read();
    assert_eq!(
        view.block(Dimension::OVERWORLD, BlockPos::new(1, 1, 1)),
        Some(11)
    );
    assert_eq!(view.highest_non_air(Dimension::OVERWORLD, 1, 1), Some(1));
    assert_eq!(
        view.container_at(
            Dimension::OVERWORLD,
            BlockPos::new(1, 1, 1),
            domain::ContainerKind::Chest
        )
        .unwrap()
        .reference
        .slot(),
        0
    );
    assert_eq!(
        view.container_at(
            Dimension::OVERWORLD,
            BlockPos::new(2, 1, 2),
            domain::ContainerKind::Furnace
        )
        .unwrap()
        .reference
        .slot(),
        0
    );
    assert_eq!(view.drops(key()).len(), 1);
    assert_eq!(
        ctx.drops.get(&key()).unwrap().slots.as_slice(),
        expected.drops
    );
    assert_eq!(
        ctx.container_chunks
            .get(&key())
            .unwrap()
            .furnaces
            .as_slice(),
        expected.furnaces
    );
    assert_eq!(
        ctx.container_chunks.get(&key()).unwrap().chests.as_slice(),
        expected.chests
    );
}
#[test]
fn retained_unloading_gates_every_read_rehearsal_and_compound_preflight() {
    let mut a = live();
    queue(&mut a, chunk());
    a.advance_tick(TickBudget::full()).unwrap();
    let (observation, container, drop_record) = {
        let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
        let observed = ctx
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(1, 1, 1))
            .unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, 11).unwrap()],
            )
            .unwrap();
        ctx.stage(RuleEffect::Drops(drop_batch())).unwrap();
        let o = ctx
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(1, 1, 1))
            .unwrap();
        let mut c = ctx
            .read()
            .container_at(Dimension::OVERWORLD, o.pos, domain::ContainerKind::Chest)
            .unwrap();
        let d = ctx.read().drops(key())[0].clone();
        ctx.commit_carried();
        c.revision = ctx.authority.live_chunk_facts(key()).unwrap().revision;
        (o, c, d)
    };
    let before = a.live_chunk_facts(key()).unwrap();
    assert_eq!((before.revision, before.persisted_revision), (10, 7));
    a.replace_chunk_wants(BTreeSet::new()).unwrap();
    let unloading = a.live_chunk_facts(key()).unwrap();
    assert_eq!(unloading.phase, LiveChunkPhase::Unloading);
    assert!(
        a.capture_chunk_snapshot(key(), SaveUrgency::Unload)
            .is_some()
    );
    {
        let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
        ctx.blocks.insert((key(), observation.pos), observation);
        let view = ctx.read();
        assert!(!view.ready_chunk(key()));
        assert!(view.ready_chunk_revision(key()).is_none());
        assert!(view.ready_chunk_keys().is_empty());
        assert!(view.highest_non_air(Dimension::OVERWORLD, 1, 1).is_none());
        assert!(
            view.observation(Dimension::OVERWORLD, observation.pos)
                .is_none()
        );
        assert!(view.block(Dimension::OVERWORLD, observation.pos).is_none());
        assert!(view.container(container.reference).is_none());
        assert!(
            view.world_container(Dimension::OVERWORLD, container.reference)
                .is_none()
        );
        assert!(
            view.container_at(
                Dimension::OVERWORLD,
                observation.pos,
                domain::ContainerKind::Chest
            )
            .is_none()
        );
        assert!(view.container_refs(key()).is_empty());
        assert!(view.drops(key()).is_empty());
        assert_eq!(
            view.check_drop_batch(&drop_batch()),
            Err(RuleReject::StaleObservation)
        );
        assert_eq!(
            view.drop_rehearsal().try_insert(&drop_batch()),
            Err(RuleReject::StaleObservation)
        );
        let replacement = container.clone();
        let effects = vec![
            RuleEffect::Drops(drop_batch()),
            RuleEffect::DropPatch {
                before: drop_record.clone(),
                after: None,
            },
            RuleEffect::Container {
                before: container.clone(),
                after: replacement.clone(),
            },
            RuleEffect::WorldContainer {
                dimension: Dimension::OVERWORLD,
                before: container.clone(),
                after: replacement,
            },
            RuleEffect::Blocks(BlockTxn::system(
                SystemRule::Support,
                ctx.read().tick(),
                vec![BlockWrite::try_new(observation, 2).unwrap()],
            )),
        ];
        for effect in effects {
            assert_eq!(
                ctx.stage(RuleEffect::Compound(vec![
                    RuleEffect::World(
                        WorldState::try_new(domain::WorldStateParts {
                            day_phase_offset: 0,
                            world_time_ticks: 999,
                            weather: Weather::Clear,
                            season: domain::Season::Spring,
                            season_progress: 0,
                            temperature: 0
                        })
                        .unwrap()
                    ),
                    effect
                ])),
                Err(RuleReject::StaleObservation)
            );
            assert!(ctx.world.is_none());
        }
        assert_eq!(ctx.drops.get(&key()).unwrap().records(), &[drop_record]);
        assert_eq!(
            ctx.container_chunks
                .get(&key())
                .unwrap()
                .record(key(), container.reference),
            Some(container.clone())
        );
        ctx.commit_carried();
    }
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    let ready = a.live_chunk_facts(key()).unwrap();
    assert_eq!(
        (
            ready.phase,
            ready.generation,
            ready.revision,
            ready.persisted_revision,
            ready.needs_rewrite,
            ready.recovered
        ),
        (
            LiveChunkPhase::Ready,
            before.generation,
            before.revision,
            7,
            true,
            true
        )
    );
    let ctx = TickContext::for_tick(&mut a, TickBudget::full());
    assert!(ctx.read().ready_chunk(key()));
    assert_eq!(ctx.read().container(container.reference), Some(container));
    assert_eq!(ctx.read().drops(key()).len(), 1);
}
#[test]
fn sixty_four_failed_attempts_tick_forget_retain_only_global_generation() {
    let mut a = live();
    for n in 1..=64 {
        a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
        let r = a.reserve_chunk_load(key()).unwrap();
        assert_eq!(r.generation(), n);
        a.bind_chunk_load(r, request(n)).unwrap();
        a.offer_acquired(AcquiredChunkEvent::Load {
            key: key(),
            generation: r.generation(),
            request: request(n),
            result: Err(ServerError::Cancelled),
        })
        .unwrap();
        a.advance_tick(TickBudget::full()).unwrap();
        assert_eq!(
            a.live_chunk_facts(key()).unwrap().phase,
            LiveChunkPhase::Failed
        );
        a.replace_chunk_wants(BTreeSet::new()).unwrap();
        assert_eq!(a.acquisition.ownership_counts(), (0, 0, 0, 0, 0, 0));
    }
    a.replace_chunk_wants(BTreeSet::from([key()])).unwrap();
    assert_eq!(a.reserve_chunk_load(key()).unwrap().generation(), 65);
}
#[test]
fn enable_refuses_sparse_ready_and_queued_legacy_before_changing_mode() {
    for ready in [false, true] {
        let mut a = authority();
        let mut ctx = TickContext::harness(&mut a, TickBudget::full());
        if ready {
            ctx.preload_ready_chunk(prepared(1).into_parts().0);
        } else {
            ctx.preload_block(
                BlockObservation::try_new(key(), 1, 1, BlockPos::new(0, 0, 0), 2).unwrap(),
            );
        }
        let residents = ctx.resident_snapshot();
        drop(ctx);
        a.commit_residents(residents);
        assert_eq!(
            a.enable_live_chunks(),
            Err(ServerError::InvalidState {
                phase: ServerPhase::Running
            })
        );
        assert!(!a.acquisition.enabled());
        let ctx = TickContext::for_tick(&mut a, TickBudget::full());
        assert!(
            ctx.read()
                .observation(Dimension::OVERWORLD, BlockPos::new(0, 0, 0))
                .is_some()
        );
    }
    let mut a = authority();
    a.admit_chunk(ChunkResult {
        key: key(),
        generation: 1,
        request: request(1),
        result: Ok(chunk()),
    })
    .unwrap();
    assert!(a.enable_live_chunks().is_err());
    assert_eq!(a.drain_chunks(1).len(), 1);
    a.enable_live_chunks().unwrap();
}
#[test]
fn ordinary_tick_selects_companion_before_acquire_and_moves_player_after_installation() {
    use domain::{
        Command, CompanionId, HeldActions, LookAngles, MotionStateParts, Movement, PlayerControl,
        PlayerControlParts, SurvivalState, SurvivalStateParts,
    };
    use protocol::{LoginStart, admit_login};
    fn uuid(n: u8) -> [u8; 16] {
        let mut b = [0; 16];
        b[0] = n;
        b[6] = 0x40;
        b[8] = 0x80;
        b
    }
    let mut a = live();
    let id = PlayerId::try_from_bytes(uuid(1)).unwrap();
    let start = LoginStart::new(id, "Ada", 8).unwrap();
    let login = admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
    let session = a.admit(login, TransportKind::Memory).unwrap();
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Ada".into(),
        current: PlayerLocation {
            dimension: 0,
            position: [8.65, 0.0, 8.0],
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
    };
    let companion = CompanionId::try_from_bytes(uuid(2)).unwrap();
    let mut seeded = seed_player(session, &save).unwrap();
    seeded.actor.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([8.65, 0.0, 8.0]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    let companion_actor = ActorRecord::try_new(
        ActorKey::Companion(companion),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([6.0, 0.0, 6.0]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Companion(storage::CompanionBody {
            id: storage::PlayerId::from_bytes(uuid(2)),
            dimension: 0,
            position: [6.0, 0.0, 6.0],
            yaw: 0.0,
            pitch: 0.0,
            inventory: Default::default(),
        }),
    )
    .unwrap();
    {
        let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
        ctx.stage_login(seeded);
        ctx.stage(RuleEffect::Actor(companion_actor)).unwrap();
        ctx.preload_inventory(ActorKey::Companion(companion), InventoryRecord::empty());
        ctx.commit_carried();
    }
    let control = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 1,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    a.submit(
        session,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::PlayerInput(control),
        },
    )
    .unwrap();
    let mut floor = chunk();
    for section in &mut floor.sections[..4] {
        section.single = 2;
    }
    let mut packed = vec![0u64; 1024];
    for y in [0usize, 1] {
        let cell = y * 256 + 8 * 16 + 9;
        packed[cell / 4] |= 2u64 << ((cell % 4) * 15);
    }
    floor.sections[4] = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed,
    };
    queue(&mut a, floor);
    let action = CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: companion,
        source_tick: a.next_tick(),
        request_id: AgentRequestId::try_from_bytes(uuid(3)).unwrap(),
        run_id: RunId::try_from_bytes(uuid(4)).unwrap(),
        snapshot_id: SnapshotId::try_from_bytes(uuid(5)).unwrap(),
        generation: 1,
        attempt: 1,
        snapshot_digest: [0; 32],
        action: CompanionAction::MineHold {
            target: BlockPos::new(9, 0, 8),
        },
    })
    .unwrap();
    a.submit_companion(action).unwrap();
    world::reset_ready_clones();
    world::reset_materializations();
    a.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(
        ACQUIRE_AVAILABILITY.with(std::cell::Cell::get),
        Some((key(), false, true))
    );
    let installed = a
        .residents
        .actors
        .iter()
        .find(|v| v.key == ActorKey::Player(session))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(
        installed[0], 8.7,
        "later physics collides with the installed wall"
    );
    assert!(
        a.residents
            .actors
            .iter()
            .find(|v| v.key == ActorKey::Player(session))
            .unwrap()
            .motion
            .on_ground()
    );
    assert_eq!(world::ready_clones(), 0);
    assert_eq!(world::materializations(), 0);
}
#[test]
fn acquire_shape_and_batch_report_preserve_then_settle_separate_lanes() {
    let mut a = live();
    let k = |x| ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    };
    a.replace_chunk_wants((0..16).map(k).collect()).unwrap();
    for x in 0..8 {
        let r = a.reserve_chunk_load(k(x)).unwrap();
        a.bind_chunk_load(r, request(x as u64 + 1)).unwrap();
        a.offer_acquired(AcquiredChunkEvent::Load {
            key: k(x),
            generation: r.generation(),
            request: request(x as u64 + 1),
            result: Ok(None),
        })
        .unwrap();
    }
    a.advance_tick(TickBudget::full()).unwrap();
    for x in 0..8 {
        let r = a.reserve_chunk_generation(k(x)).unwrap();
        a.bind_chunk_generation(r, request(x as u64 + 1)).unwrap();
        a.offer_acquired(AcquiredChunkEvent::Generated {
            key: k(x),
            generation: r.generation(),
            request: request(x as u64 + 1),
            result: Err(ServerError::Cancelled),
        })
        .unwrap();
    }
    for x in 8..16 {
        let r = a.reserve_chunk_load(k(x)).unwrap();
        a.bind_chunk_load(r, request(x as u64 - 7)).unwrap();
        a.offer_acquired(AcquiredChunkEvent::Load {
            key: k(x),
            generation: r.generation(),
            request: request(x as u64 - 7),
            result: Ok(None),
        })
        .unwrap();
    }
    let mut ctx = TickContext::for_tick(&mut a, TickBudget::full());
    let wrong = RuleCall {
        phase: RulePhase::CompanionIntent,
        actor: None,
        command: None,
        internal: None,
    };
    assert_eq!(
        crate::rules::world_acquisition::run(&mut ctx, wrong).unwrap(),
        PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        }
    );
    assert_eq!(
        ctx.authority.acquisition.ownership_counts(),
        (16, 8, 8, 16, 8, 8)
    );
    let call = RuleCall {
        phase: RulePhase::Acquire,
        actor: None,
        command: None,
        internal: None,
    };
    let report = crate::rules::world_acquisition::run(&mut ctx, call).unwrap();
    assert_eq!(
        report,
        PhaseReport {
            examined: 16,
            applied: 8,
            carried: 0,
            rejected: 8
        }
    );
    assert_eq!(
        ctx.authority.acquisition.ownership_counts(),
        (16, 0, 0, 0, 0, 0)
    );
}
