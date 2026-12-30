use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::{ChunkPos, Dimension, PlayerId};
use server::contracts::{
    AckReport, ChunkKey, Clock, Deadline, DiskBackend, Operation, OwnedSnapshot, Resource,
    SaveAuthority, SaveBudget, SaveCompletion, SaveKey, SaveMode, SaveRequest, SaveStats,
    SaveTicket, SaveUrgency, SaveValue, ServerError, StoreHandle, StoreLimits, StoreLimitsParts,
};
use server::store::mailbox::StoreMailbox;
use server::store::scheduler::{
    AutosaveScheduler, SchedulerConfig, next_backpressure, retry_delay,
};
use storage::{
    CHUNK_ENVELOPE_LENGTH, ChestSlot, Chunk, ChunkSave, ContainerSnapshot, DropSlot, FurnaceSlot,
    Inventory, ItemStack, MAX_COMPRESSED_CHUNK, Metadata, MetadataChunkPos, PlayerLocation,
    StorageKind, chunk_logical_len, player_encoded_len, world_metadata_encoded_len,
};

const CHUNK_RESERVATION: usize = MAX_COMPRESSED_CHUNK as usize + CHUNK_ENVELOPE_LENGTH;

const TEST_INTERVAL: u64 = 6;
const TEST_BASE: u64 = 20;
const TEST_MAX: u64 = 1200;

fn accepted_limits() -> StoreLimits {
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
    .expect("accepted maxima")
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn domain_player(tag: u8) -> PlayerId {
    PlayerId::try_from_bytes(uuid(tag)).expect("player identity")
}

fn empty_chunk() -> Chunk {
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: Vec::new(),
                packed: Vec::new(),
            };
            24
        ],
        biomes: storage::uniform_biome_sections(0),
        drops: vec![DropSlot::default(); 32],
        furnaces: vec![FurnaceSlot::default(); 32],
        chests: vec![ChestSlot::default(); 16],
    }
}

fn chunk_key(index: i32) -> SaveKey {
    SaveKey::Chunk(ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(index, 0),
    })
}

fn chunk_save(index: i32, revision: u64) -> ChunkSave {
    ChunkSave {
        key: storage::ChunkKey {
            dimension: 0,
            x: index,
            z: 0,
        },
        revision,
        chunk: empty_chunk(),
    }
}

fn chunk_snapshot(index: i32, revision: u64, urgency: SaveUrgency) -> OwnedSnapshot {
    chunk_snapshot_estimated(index, revision, urgency, CHUNK_RESERVATION)
}

fn chunk_snapshot_estimated(
    index: i32,
    revision: u64,
    urgency: SaveUrgency,
    estimated: usize,
) -> OwnedSnapshot {
    let save = chunk_save(index, revision);
    chunk_logical_len(&save).expect("chunk snapshot validates");
    OwnedSnapshot::try_new(
        chunk_key(index),
        revision,
        estimated,
        urgency,
        SaveValue::Chunk(save),
    )
    .expect("chunk snapshot")
}

fn player_snapshot(tag: u8, revision: u64) -> OwnedSnapshot {
    let save = storage::PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(tag)),
        revision,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.0, 64.0, 0.0],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0, 0.0, 0.0],
        respawn_dimension: 0,
        armor: std::array::from_fn(|_| ItemStack::default()),
    };
    let estimated = player_encoded_len(&save).expect("player encodes");
    OwnedSnapshot::try_new(
        SaveKey::Player(domain_player(tag)),
        revision,
        estimated,
        SaveUrgency::Autosave,
        SaveValue::Player(save),
    )
    .expect("player snapshot")
}

fn metadata_value(world_time: u64) -> Metadata {
    Metadata {
        generation: domain::WorldGenSettings::with_defaults(7),
        spawn_dimension: 0,
        spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
        world_time_ticks: world_time,
        day_phase_offset: 0,
        weather_kind: 0,
        weather_ticks_remaining: 0,
        depths_spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
        depths_seed_salt: 0,
        difficulty: 0,
    }
}

#[derive(Default)]
struct BackendScript {
    fail_next_write: Option<ServerError>,
    fail_rest: Option<ServerError>,
    omit_rest: bool,
    committed_override: Option<Vec<(SaveKey, u64)>>,
    seen_submitted: Vec<Vec<(SaveKey, u64)>>,
    seen_metadata_time: Vec<u64>,
    sync_calls: usize,
}

struct BackendDouble {
    script: Rc<RefCell<BackendScript>>,
}

impl BackendDouble {
    fn new() -> (Self, Rc<RefCell<BackendScript>>) {
        let script = Rc::new(RefCell::new(BackendScript::default()));
        (
            Self {
                script: Rc::clone(&script),
            },
            script,
        )
    }
}

fn unused_port() -> ServerError {
    ServerError::Internal {
        invariant: "scheduler double: unused port",
    }
}

impl DiskBackend for BackendDouble {
    fn write(&mut self, ticket: SaveTicket, request: SaveRequest) -> SaveCompletion {
        let snapshots = request.snapshots;
        let submitted: Vec<(SaveKey, u64)> = snapshots
            .iter()
            .map(|snapshot| (snapshot.key.clone(), snapshot.revision))
            .collect();
        let mut script = self.script.borrow_mut();
        script.seen_submitted.push(submitted.clone());
        for snapshot in &snapshots {
            if let SaveValue::Metadata(meta) = &snapshot.value {
                script.seen_metadata_time.push(meta.world_time_ticks);
            }
        }
        if let Some(error) = script.fail_next_write.take() {
            return SaveCompletion {
                ticket,
                snapshots,
                submitted,
                committed: Vec::new(),
                error: Some(error),
            };
        }
        if let Some(error) = script.fail_rest.take() {
            let committed = submitted.first().cloned().into_iter().collect();
            return SaveCompletion {
                ticket,
                snapshots,
                submitted,
                committed,
                error: Some(error),
            };
        }
        if script.omit_rest {
            let committed = submitted.first().cloned().into_iter().collect();
            return SaveCompletion {
                ticket,
                snapshots,
                submitted,
                committed,
                error: None,
            };
        }
        if let Some(answers) = script.committed_override.clone() {
            let committed = submitted
                .iter()
                .map(|(key, revision)| {
                    answers
                        .iter()
                        .find(|(held, _)| held == key)
                        .map(|(_, answer)| (key.clone(), *answer))
                        .unwrap_or_else(|| (key.clone(), *revision))
                })
                .collect();
            return SaveCompletion {
                ticket,
                snapshots,
                submitted,
                committed,
                error: None,
            };
        }
        let committed = submitted.clone();
        SaveCompletion {
            ticket,
            snapshots,
            submitted,
            committed,
            error: None,
        }
    }

    fn load(&mut self, _key: SaveKey) -> Result<server::contracts::LoadedValue, ServerError> {
        Err(unused_port())
    }

    fn sync(&mut self) -> Result<(), ServerError> {
        self.script.borrow_mut().sync_calls += 1;
        Ok(())
    }

    fn close(&mut self) -> Result<(), ServerError> {
        Ok(())
    }
}

struct AuthorityDouble {
    dirty: Vec<OwnedSnapshot>,
    in_flight: Vec<OwnedSnapshot>,
    persisted: Vec<(SaveKey, u64)>,
    current: Vec<(SaveKey, u64)>,
    acked: Vec<(SaveKey, u64)>,
    stale: usize,
    apply_calls: usize,
    meta_time: u64,
    meta_seq: u64,
    meta_committed_time: u64,
}

impl AuthorityDouble {
    fn new() -> Self {
        Self {
            dirty: Vec::new(),
            in_flight: Vec::new(),
            persisted: Vec::new(),
            current: Vec::new(),
            acked: Vec::new(),
            stale: 0,
            apply_calls: 0,
            meta_time: 600,
            meta_seq: 9,
            meta_committed_time: 600,
        }
    }

    fn persisted_of(&self, key: &SaveKey) -> u64 {
        self.persisted
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, revision)| *revision)
            .unwrap_or(0)
    }

    fn current_of(&self, key: &SaveKey) -> u64 {
        self.current
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, revision)| *revision)
            .unwrap_or(0)
    }

    fn bump_persisted(&mut self, key: &SaveKey, revision: u64) {
        if let Some(slot) = self.persisted.iter_mut().find(|(held, _)| held == key) {
            slot.1 = slot.1.max(revision);
        } else {
            self.persisted.push((key.clone(), revision));
        }
    }

    fn add_dirty(&mut self, snapshot: OwnedSnapshot) {
        if let Some(slot) = self
            .current
            .iter_mut()
            .find(|(held, _)| held == &snapshot.key)
        {
            slot.1 = slot.1.max(snapshot.revision);
        } else {
            self.current.push((snapshot.key.clone(), snapshot.revision));
        }
        self.dirty.push(snapshot);
    }

    fn dirty_keys(&self) -> Vec<(SaveKey, u64)> {
        self.dirty
            .iter()
            .map(|snapshot| (snapshot.key.clone(), snapshot.revision))
            .collect()
    }

    fn in_flight_keys(&self) -> Vec<(SaveKey, u64)> {
        self.in_flight
            .iter()
            .map(|snapshot| (snapshot.key.clone(), snapshot.revision))
            .collect()
    }
}

fn family_rank(key: &SaveKey) -> u8 {
    match key {
        SaveKey::Player(_) => 0,
        SaveKey::Companions => 1,
        SaveKey::Hostiles => 2,
        SaveKey::Passives => 3,
        SaveKey::Metadata => 4,
        SaveKey::Chunk(_) => 5,
    }
}

impl SaveAuthority for AuthorityDouble {
    fn select(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot> {
        let mut candidates: Vec<OwnedSnapshot> = self
            .dirty
            .iter()
            .filter(|snapshot| !matches!(snapshot.key, SaveKey::Metadata))
            .filter(|snapshot| snapshot.revision > self.persisted_of(&snapshot.key))
            .filter(|snapshot| !self.in_flight.iter().any(|held| held.key == snapshot.key))
            .filter(|snapshot| mode == SaveMode::All || snapshot.urgency == SaveUrgency::Unload)
            .cloned()
            .collect();
        candidates.sort_by(|left, right| {
            let unload_left = left.urgency == SaveUrgency::Unload;
            let unload_right = right.urgency == SaveUrgency::Unload;
            if unload_left != unload_right {
                return if unload_left {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            match (&left.key, &right.key) {
                (SaveKey::Chunk(a), SaveKey::Chunk(b)) => a.cmp(b),
                (SaveKey::Chunk(_), _) => std::cmp::Ordering::Less,
                (_, SaveKey::Chunk(_)) => std::cmp::Ordering::Greater,
                _ => family_rank(&left.key).cmp(&family_rank(&right.key)),
            }
        });
        let mut selected = Vec::new();
        let mut bytes = 0usize;
        for candidate in candidates {
            if !selected.is_empty()
                && (selected.len() >= budget.chunks
                    || bytes + candidate.estimated_bytes > budget.estimated_bytes)
            {
                break;
            }
            bytes = bytes.saturating_add(candidate.estimated_bytes);
            self.in_flight.push(candidate.clone());
            selected.push(candidate);
        }
        selected
    }

    fn return_dirty(&mut self, snapshot: OwnedSnapshot) {
        self.in_flight
            .retain(|held| held.key != snapshot.key || held.revision != snapshot.revision);
        if snapshot.revision > self.persisted_of(&snapshot.key)
            && !self
                .dirty
                .iter()
                .any(|held| held.key == snapshot.key && held.revision == snapshot.revision)
        {
            self.dirty.push(snapshot);
        }
    }

    fn apply_completion(&mut self, completion: SaveCompletion) -> AckReport {
        self.apply_calls += 1;
        let mut acked = 0usize;
        let mut released = 0usize;
        let mut retry = Vec::new();
        let mut errors: Vec<ServerError> = completion.error.into_iter().collect();
        let is_metadata = completion
            .submitted
            .iter()
            .any(|(key, _)| matches!(key, SaveKey::Metadata));
        for (key, revision) in &completion.submitted {
            if matches!(key, SaveKey::Metadata) {
                let echoed = completion
                    .committed
                    .iter()
                    .find(|(held, _)| held == key)
                    .map(|(_, committed)| *committed);
                match echoed {
                    Some(committed) if committed == *revision => {
                        if let Some(snapshot) = completion
                            .snapshots
                            .iter()
                            .find(|held| held.key == *key && held.revision == *revision)
                            && let SaveValue::Metadata(meta) = &snapshot.value
                        {
                            self.meta_committed_time = meta.world_time_ticks;
                        }
                        acked += 1;
                    }
                    _ => {
                        if errors.is_empty() {
                            errors.push(ServerError::Internal {
                                invariant: "save omitted submitted snapshot",
                            });
                        }
                        for snapshot in completion
                            .snapshots
                            .iter()
                            .filter(|held| held.key == *key && held.revision == *revision)
                        {
                            retry.push(snapshot.clone());
                        }
                    }
                }
                continue;
            }
            let committed = completion
                .committed
                .iter()
                .find(|(held, _)| held == key)
                .map(|(_, committed)| *committed);
            match committed {
                Some(committed) if committed == *revision => {
                    self.bump_persisted(key, committed);
                    self.in_flight
                        .retain(|held| held.key != *key || held.revision != *revision);
                    self.dirty
                        .retain(|held| held.key != *key || held.revision != *revision);
                    self.acked.push((key.clone(), *revision));
                    acked += 1;
                }
                Some(committed) if committed > *revision => {
                    self.in_flight
                        .retain(|held| held.key != *key || held.revision != *revision);
                    released += 1;
                    if committed < self.current_of(key) {
                        self.bump_persisted(key, committed);
                    } else if committed > self.current_of(key) {
                        errors.push(ServerError::Internal {
                            invariant: "save committed above current",
                        });
                    }
                }
                Some(_) => {
                    self.stale += 1;
                    errors.push(ServerError::Internal {
                        invariant: "save stale committed revision",
                    });
                }
                None => {
                    if errors.is_empty() {
                        errors.push(ServerError::Internal {
                            invariant: "save omitted submitted snapshot",
                        });
                    }
                    for snapshot in completion
                        .snapshots
                        .iter()
                        .filter(|held| held.key == *key && held.revision == *revision)
                    {
                        retry.push(snapshot.clone());
                    }
                }
            }
        }
        if is_metadata && acked == 0 && errors.is_empty() {
            errors.push(ServerError::Internal {
                invariant: "save omitted submitted snapshot",
            });
        }
        AckReport {
            acked,
            released,
            retry,
            errors,
        }
    }

    fn save_stats(&self) -> SaveStats {
        let estimated_unsaved_bytes = self
            .dirty
            .iter()
            .chain(self.in_flight.iter())
            .fold(0usize, |sum, snapshot| {
                sum.saturating_add(snapshot.estimated_bytes)
            });
        SaveStats {
            dirty: self.dirty.len(),
            in_flight: self.in_flight.len(),
            estimated_unsaved_bytes,
        }
    }

    fn metadata_snapshot(&self) -> OwnedSnapshot {
        let value = metadata_value(self.meta_time);
        let estimated = world_metadata_encoded_len(&value).expect("metadata encodes");
        OwnedSnapshot::try_new(
            SaveKey::Metadata,
            self.meta_seq,
            estimated,
            SaveUrgency::Autosave,
            SaveValue::Metadata(value),
        )
        .expect("metadata snapshot carries a nonzero sequence")
    }
}

struct FixedClock {
    now: Cell<Instant>,
    wall: i64,
}

impl Clock for FixedClock {
    fn monotonic(&self) -> Instant {
        self.now.get()
    }

    fn unix_ms(&self) -> i64 {
        self.wall
    }
}

fn test_clock() -> FixedClock {
    FixedClock {
        now: Cell::new(Instant::now()),
        wall: 1_700_000_001_234,
    }
}

fn far_deadline(clock: &FixedClock) -> Deadline {
    Deadline::after(clock.monotonic(), Duration::from_secs(60)).expect("far deadline")
}

fn scheduler(
    backend: BackendDouble,
    limits: StoreLimits,
    ceiling: usize,
) -> AutosaveScheduler<BackendDouble> {
    scheduler_with_interval(backend, limits, TEST_INTERVAL, TEST_BASE, TEST_MAX, ceiling)
}

fn scheduler_with_interval(
    backend: BackendDouble,
    limits: StoreLimits,
    interval: u64,
    base: u64,
    maximum: u64,
    ceiling: usize,
) -> AutosaveScheduler<BackendDouble> {
    let store = StoreMailbox::try_new(limits, backend).expect("mailbox builds");
    let config = SchedulerConfig::try_new(interval, base, maximum, ceiling).expect("test config");
    AutosaveScheduler::try_new(config, store).expect("scheduler builds")
}

fn write_error() -> ServerError {
    ServerError::Io {
        operation: Operation::WritePayload,
        kind: std::io::ErrorKind::PermissionDenied,
    }
}

#[test]
fn selection_first_oversized() {
    let (backend, _script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot_estimated(0, 1, SaveUrgency::Autosave, 2));
    authority.add_dirty(chunk_snapshot_estimated(1, 1, SaveUrgency::Autosave, 2));

    let report = store
        .poll_tick(
            TEST_INTERVAL,
            SaveBudget {
                chunks: 1,
                estimated_bytes: 1,
            },
            &mut authority,
        )
        .expect("tick schedules");
    assert_eq!(report.autosave, 1);
    assert_eq!(report.urgent, 0);
    assert_eq!(report.retry, 0);
    assert_eq!(store.tracked_submits(), 2);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(0), 1)]);
    assert_eq!(
        authority.dirty_keys(),
        vec![(chunk_key(0), 1), (chunk_key(1), 1)]
    );

    let (backend, _script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(2, 1, SaveUrgency::Unload));
    authority.add_dirty(chunk_snapshot(3, 1, SaveUrgency::Autosave));

    let report = store
        .poll_tick(TEST_INTERVAL + 1, SaveBudget::default(), &mut authority)
        .expect("tick schedules");
    assert_eq!(report.urgent, 1);
    assert_eq!(report.autosave, 0);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(2), 1)]);
    assert_eq!(
        authority.dirty_keys(),
        vec![(chunk_key(2), 1), (chunk_key(3), 1)]
    );

    let (backend, _script) = BackendDouble::new();
    let tiny = StoreLimits::try_new(StoreLimitsParts {
        workers: 2,
        player_snapshots: 16,
        companion_snapshots: 3,
        hostile_snapshots: 3,
        passive_snapshots: 3,
        metadata_snapshots: 1,
        max_owned_chunks: 8,
        max_owned_encoded_bytes: 100,
    })
    .expect("tiny byte ceiling");
    let mut store = scheduler(backend, tiny, 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 1, SaveUrgency::Autosave));
    authority.add_dirty(chunk_snapshot(1, 1, SaveUrgency::Autosave));

    let report = store
        .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
        .expect("tick schedules");
    assert_eq!(report.autosave, 0);
    assert_eq!(store.tracked_submits(), 1);
    assert!(authority.in_flight_keys().is_empty());
    assert_eq!(authority.dirty_keys().len(), 2);
    assert_eq!(
        store.last_error(),
        Some(ServerError::Capacity {
            resource: Resource::SaveBytes,
            limit: 100,
            observed: CHUNK_RESERVATION,
        })
    );
}

#[test]
fn partial_ack() {
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 7, SaveUrgency::Autosave));
    authority.add_dirty(chunk_snapshot(1, 7, SaveUrgency::Autosave));

    let report = store
        .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
        .expect("tick schedules");
    assert_eq!(report.autosave, 2);

    script.borrow_mut().fail_rest = Some(write_error());
    store.drive_workers();
    let report = store
        .poll_tick(TEST_INTERVAL + 1, SaveBudget::default(), &mut authority)
        .expect("tick drains");
    assert_eq!(report.retry, 0);
    assert_eq!(authority.acked, vec![(chunk_key(0), 7)]);
    assert_eq!(authority.persisted_of(&chunk_key(0)), 7);
    assert_eq!(authority.dirty_keys(), vec![(chunk_key(1), 7)]);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(1), 7)]);
    assert_eq!(store.pending_retry_jobs(), 1);
    assert_eq!(store.last_error(), Some(write_error()));

    let report = store
        .poll_tick(
            TEST_INTERVAL + 1 + TEST_BASE,
            SaveBudget::default(),
            &mut authority,
        )
        .expect("retry dispatches");
    assert_eq!(report.retry, 1);
    store.drive_workers();
    store
        .poll_tick(
            TEST_INTERVAL + 2 + TEST_BASE,
            SaveBudget::default(),
            &mut authority,
        )
        .expect("retry drains");
    assert!(authority.dirty_keys().is_empty());
    assert!(authority.in_flight_keys().is_empty());
    assert_eq!(authority.persisted_of(&chunk_key(1)), 7);
    assert!(!store.autosave_active());
    let committed: Vec<(SaveKey, u64)> = script
        .borrow()
        .seen_submitted
        .iter()
        .flatten()
        .cloned()
        .collect();
    assert_eq!(
        committed
            .iter()
            .filter(|(_, revision)| *revision == 7)
            .count(),
        3,
        "first plus failed second plus retried second"
    );
}

#[test]
fn nil_error_omission() {
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 7, SaveUrgency::Autosave));
    authority.add_dirty(chunk_snapshot(1, 7, SaveUrgency::Autosave));

    store
        .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
        .expect("tick schedules");
    script.borrow_mut().omit_rest = true;
    store.drive_workers();
    store
        .poll_tick(TEST_INTERVAL + 1, SaveBudget::default(), &mut authority)
        .expect("tick drains");

    assert_eq!(authority.acked, vec![(chunk_key(0), 7)]);
    assert_eq!(authority.persisted_of(&chunk_key(0)), 7);
    assert_eq!(authority.dirty_keys(), vec![(chunk_key(1), 7)]);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(1), 7)]);
    assert_eq!(store.pending_retry_jobs(), 1);
    assert_eq!(
        store.last_error(),
        Some(ServerError::Internal {
            invariant: "save omitted submitted snapshot",
        })
    );
}

#[test]
fn future_stale_foreign_ack() {
    for (committed, want_persisted, want_errors, want_in_flight) in [
        (6u64, 0u64, 1usize, 7u64),
        (10u64, 0u64, 1usize, 9u64),
        (8u64, 8u64, 0usize, 9u64),
        (9u64, 0u64, 0usize, 9u64),
    ] {
        let (backend, script) = BackendDouble::new();
        script.borrow_mut().committed_override = Some(vec![(chunk_key(5), committed)]);
        let mut store = scheduler(backend, accepted_limits(), 512 << 20);
        let mut authority = AuthorityDouble::new();
        authority.add_dirty(chunk_snapshot(5, 7, SaveUrgency::Autosave));
        store
            .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
            .expect("snapshot submits");
        authority.dirty.retain(|held| held.key != chunk_key(5));
        authority.add_dirty(chunk_snapshot(5, 9, SaveUrgency::Autosave));

        store.drive_workers();
        {
            let seen = script.borrow();
            assert_eq!(
                seen.seen_submitted.len(),
                2,
                "chunk job plus cadence metadata job"
            );
            assert_eq!(
                seen.seen_submitted[0],
                vec![(chunk_key(5), 7)],
                "answer applies to the submitted revision seven"
            );
        }
        let before = authority.apply_calls;
        store
            .poll_tick(TEST_INTERVAL + 1, SaveBudget::default(), &mut authority)
            .expect("answer drains");
        assert_eq!(authority.apply_calls, before + 2);
        assert!(authority.acked.is_empty(), "no false ack for {committed}");
        assert_eq!(
            authority.persisted_of(&chunk_key(5)),
            want_persisted,
            "bounded update only for {committed}"
        );
        assert_eq!(
            store.last_error().is_some(),
            want_errors == 1,
            "invalid answers report for {committed}"
        );
        assert_eq!(
            authority.in_flight_keys(),
            vec![(chunk_key(5), want_in_flight)],
            "the stale answer retains seven, later answers release it and the
             newer nine selects in the same tick"
        );
        assert_eq!(authority.dirty_keys(), vec![(chunk_key(5), 9)]);
    }

    let (backend, script) = BackendDouble::new();
    script.borrow_mut().committed_override = Some(vec![(chunk_key(5), 8)]);
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(5, 7, SaveUrgency::Autosave));
    store
        .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
        .expect("snapshot submits");
    authority.dirty.retain(|held| held.key != chunk_key(5));
    authority.add_dirty(chunk_snapshot(5, 9, SaveUrgency::Autosave));
    store.drive_workers();
    store
        .poll_tick(TEST_INTERVAL + 1, SaveBudget::default(), &mut authority)
        .expect("answer drains");
    assert_eq!(authority.persisted_of(&chunk_key(5)), 8);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(5), 9)]);
    assert_eq!(store.tracked_submits(), 1);
    assert!(
        authority
            .select(SaveMode::All, SaveBudget::default())
            .is_empty()
    );
}

#[test]
fn retry_and_hysteresis() {
    let delays: Vec<u64> = (1..=8)
        .map(|attempt| retry_delay(20, 1200, attempt))
        .collect();
    assert_eq!(delays, vec![20, 40, 80, 160, 320, 640, 1200, 1200]);

    let (backend, script) = BackendDouble::new();
    let store_config =
        SchedulerConfig::try_new(1000, u64::MAX, u64::MAX, 100).expect("saturating config");
    let mailbox = StoreMailbox::try_new(accepted_limits(), backend).expect("mailbox builds");
    let mut store = AutosaveScheduler::try_new(store_config, mailbox).expect("scheduler builds");
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 1, SaveUrgency::Autosave));
    store
        .poll_tick(1000, SaveBudget::default(), &mut authority)
        .expect("snapshot submits");
    script.borrow_mut().fail_next_write = Some(write_error());
    store.drive_workers();
    store
        .poll_tick(1001, SaveBudget::default(), &mut authority)
        .expect("failure drains");
    assert_eq!(store.pending_retry_state(), vec![(1, u64::MAX)]);

    let (backend, script) = BackendDouble::new();
    let mut store = scheduler_with_interval(backend, accepted_limits(), 1000, 20, 1200, 100);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 1, SaveUrgency::Autosave));
    store
        .poll_tick(1000, SaveBudget::default(), &mut authority)
        .expect("snapshot submits");
    script.borrow_mut().fail_next_write = Some(write_error());
    store.drive_workers();
    store
        .poll_tick(1001, SaveBudget::default(), &mut authority)
        .expect("failure cohorts");
    assert_eq!(store.pending_retry_state(), vec![(1, 1021)]);
    for tag in [1u8, 2, 3, 4] {
        store
            .submit(SaveRequest {
                snapshots: vec![player_snapshot(tag, 1)],
            })
            .expect("fills the queue");
    }
    let report = store
        .poll_tick(1021, SaveBudget::default(), &mut authority)
        .expect("full queue blocks dispatch");
    assert_eq!(report.retry, 0);
    assert_eq!(store.pending_retry_state(), vec![(1, 1021)]);
    assert_eq!(store.tracked_submits(), 0);
    assert_eq!(authority.dirty_keys(), vec![(chunk_key(0), 1)]);
    assert_eq!(authority.in_flight_keys(), vec![(chunk_key(0), 1)]);
    assert_eq!(
        store.last_error(),
        Some(ServerError::Capacity {
            resource: Resource::Snapshots,
            limit: 4,
            observed: 5,
        })
    );

    assert!(next_backpressure(false, 100, 100));
    assert!(next_backpressure(true, 90, 100));
    assert!(!next_backpressure(true, 89, 100));
    assert!(!next_backpressure(true, 90, 101));
    assert!(next_backpressure(true, 91, 101));

    let (backend, _script) = BackendDouble::new();
    let mut store = scheduler_with_interval(backend, accepted_limits(), 1000, 20, 1200, 100);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 1, SaveUrgency::Autosave));
    let report = store
        .poll_tick(1000, SaveBudget::default(), &mut authority)
        .expect("tick schedules");
    assert!(report.backpressured);
    assert!(store.backpressured());
    store.drive_workers();
    let report = store
        .poll_tick(1001, SaveBudget::default(), &mut authority)
        .expect("tick drains");
    assert!(!report.backpressured);
    assert!(!store.backpressured());
}

#[test]
fn final_metadata() {
    let clock = test_clock();
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.meta_time = 7000;
    authority.meta_seq = 41;
    authority.meta_committed_time = 6000;

    script.borrow_mut().fail_next_write = Some(write_error());
    let failed = store.flush(far_deadline(&clock), &mut authority, &clock);
    assert_eq!(failed, Err(write_error()));
    assert!(store.metadata_pending());
    assert_eq!(authority.meta_committed_time, 6000);
    assert_eq!(script.borrow().seen_metadata_time, vec![7000]);
    assert_eq!(script.borrow().sync_calls, 0);

    let report = store
        .flush(far_deadline(&clock), &mut authority, &clock)
        .expect("retry flushes");
    assert_eq!(report.failed, 0);
    assert_eq!(report.durable, 1);
    assert_eq!(authority.meta_committed_time, 7000);
    assert_eq!(script.borrow().seen_metadata_time, vec![7000, 7000]);
    assert!(!store.metadata_pending());

    store
        .sync(far_deadline(&clock))
        .expect("store syncs after flush");
    assert_eq!(script.borrow().sync_calls, 1);

    let clock = test_clock();
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    authority.add_dirty(chunk_snapshot(0, 3, SaveUrgency::Autosave));
    clock.now.set(clock.now.get() + Duration::from_secs(10));
    let expired = Deadline::at(clock.now.get() - Duration::from_secs(1));
    let timed_out = store.flush(expired, &mut authority, &clock);
    assert_eq!(
        timed_out,
        Err(ServerError::Timeout {
            operation: Operation::Flush,
        })
    );
    assert!(script.borrow().seen_submitted.is_empty());
    assert_eq!(authority.dirty_keys(), vec![(chunk_key(0), 3)]);
    assert!(authority.in_flight_keys().is_empty());
    assert_eq!(store.tracked_submits(), 0);
}

#[test]
fn capacity_prefix_fresh_keeps_order_and_eventually_acks_all_targets() {
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler_with_interval(backend, accepted_limits(), 1000, 20, 1200, 512 << 20);
    let mut authority = AuthorityDouble::new();
    for key in 0..8 {
        authority.add_dirty(chunk_snapshot_estimated(key, 1, SaveUrgency::Autosave, 1));
    }
    let report = store
        .poll_tick(1000, SaveBudget::default(), &mut authority)
        .unwrap();
    let first_flights = authority.in_flight_keys();
    let first_dirty = authority.dirty_keys();
    let capacity = store.last_error();
    for tick in 1001..1010 {
        store.drive_workers();
        store
            .poll_tick(tick, SaveBudget::default(), &mut authority)
            .unwrap();
    }
    let acked = authority.acked.clone();
    let final_stats = authority.save_stats();
    store.close(far_deadline(&test_clock())).unwrap();
    assert_eq!(report.autosave, 2);
    assert_eq!(first_flights, vec![(chunk_key(0), 1), (chunk_key(1), 1)]);
    assert_eq!(
        first_dirty,
        (0..8).map(|key| (chunk_key(key), 1)).collect::<Vec<_>>()
    );
    assert!(matches!(
        capacity,
        Some(ServerError::Capacity {
            resource: Resource::SaveBytes,
            ..
        })
    ));
    assert_eq!(
        acked,
        (0..8).map(|key| (chunk_key(key), 1)).collect::<Vec<_>>()
    );
    assert_eq!(final_stats, SaveStats::default());
    assert_eq!(
        script
            .borrow()
            .seen_submitted
            .iter()
            .filter(|job| job.iter().any(|(key, _)| matches!(key, SaveKey::Chunk(_))))
            .count(),
        3
    );
}

#[test]
fn capacity_prefix_retry_keeps_tail_attempt_deadline_and_exact_owners() {
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler_with_interval(backend, accepted_limits(), 1000, 20, 1200, 512 << 20);
    let mut authority = AuthorityDouble::new();
    for key in 0..3 {
        authority.add_dirty(chunk_snapshot_estimated(key, 7, SaveUrgency::Autosave, 1));
    }
    store
        .poll_tick(1000, SaveBudget::default(), &mut authority)
        .unwrap();
    script.borrow_mut().fail_next_write = Some(write_error());
    store.drive_workers();
    store
        .poll_tick(1001, SaveBudget::default(), &mut authority)
        .unwrap();
    assert_eq!(store.pending_retry_state(), vec![(1, 1021)]);
    let held = store
        .submit(SaveRequest {
            snapshots: vec![
                chunk_snapshot(9, 1, SaveUrgency::Autosave),
                chunk_snapshot(10, 1, SaveUrgency::Autosave),
            ],
        })
        .unwrap();
    let report = store
        .poll_tick(1021, SaveBudget::default(), &mut authority)
        .unwrap();
    let tail_state = store.pending_retry_state();
    let flights = authority.in_flight_keys();
    store.drive_workers();
    assert!(matches!(
        StoreHandle::poll(&mut store, held),
        server::contracts::SavePoll::Completed(_)
    ));
    store
        .poll_tick(1022, SaveBudget::default(), &mut authority)
        .unwrap();
    store.drive_workers();
    store
        .poll_tick(1023, SaveBudget::default(), &mut authority)
        .unwrap();
    let acked = authority.acked.clone();
    let remaining = store.pending_retry_jobs();
    store.close(far_deadline(&test_clock())).unwrap();
    assert_eq!(report.retry, 1);
    assert_eq!(tail_state, vec![(1, 1021)]);
    assert_eq!(
        flights,
        (0..3).map(|key| (chunk_key(key), 7)).collect::<Vec<_>>()
    );
    assert_eq!(
        acked,
        (0..3).map(|key| (chunk_key(key), 7)).collect::<Vec<_>>()
    );
    assert_eq!(remaining, 0);
    let jobs = &script.borrow().seen_submitted;
    assert!(jobs.contains(&vec![(chunk_key(0), 7)]));
    assert!(jobs.contains(&vec![(chunk_key(1), 7), (chunk_key(2), 7)]));
}

#[test]
fn capacity_prefix_invalid_admission_returns_whole_selection() {
    let (backend, script) = BackendDouble::new();
    let mut store = scheduler(backend, accepted_limits(), 512 << 20);
    let mut authority = AuthorityDouble::new();
    let valid = player_snapshot(1, 1);
    let mut invalid = player_snapshot(2, 1);
    let SaveValue::Player(body) = &mut invalid.value else {
        panic!("player");
    };
    body.display_name = " bad ".into();
    authority.add_dirty(valid.clone());
    authority.add_dirty(invalid.clone());
    let report = store
        .poll_tick(TEST_INTERVAL, SaveBudget::default(), &mut authority)
        .unwrap();
    let error = store.last_error();
    let dirty = authority.dirty_keys();
    let flights = authority.in_flight_keys();
    store.drive_workers();
    store.close(far_deadline(&test_clock())).unwrap();
    assert_eq!(report.autosave, 0);
    assert_eq!(
        error,
        Some(ServerError::InvalidInput {
            field: "save_value"
        })
    );
    assert_eq!(dirty, vec![(valid.key, 1), (invalid.key, 1)]);
    assert!(flights.is_empty());
    assert!(
        script
            .borrow()
            .seen_submitted
            .iter()
            .all(|job| job.iter().all(|(key, _)| matches!(key, SaveKey::Metadata)))
    );
}
