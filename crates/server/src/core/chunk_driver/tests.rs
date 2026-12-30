use super::*;
use crate::core::{contracts::*, generation_worker::GenerationPool, state::TickContext, world};
use crate::store::{
    disk::{DiskOptions, DiskStore},
    mailbox::StoreMailbox,
    scheduler::{AutosaveScheduler, SchedulerConfig},
};
use domain::{BlockPos, ChunkPos, Dimension};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use storage::{Chunk, ChunkSave, ContainerSnapshot, StorageKind};
fn key(x: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    }
}
fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap()
}
fn deadline() -> Deadline {
    Deadline::after(Instant::now(), Duration::from_secs(10)).unwrap()
}
struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Owners {
    store: AutosaveScheduler<DiskStore>,
    pool: GenerationPool,
    closed: bool,
}
impl Owners {
    fn close(&mut self) -> (Result<(), ServerError>, Result<(), ServerError>) {
        let disk = self.store.close(deadline());
        let cpu = self.pool.close(deadline());
        self.closed = disk.is_ok() && cpu.is_ok();
        (disk, cpu)
    }
}
impl Drop for Owners {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.close();
        }
    }
}
#[test]
fn actual_disk_start_poll_offer_and_acquire_preserve_body_without_cloning_or_materializing() {
    let root = Root(std::env::temp_dir().join(format!(
            "mornlea-driver-counters-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    let mut state = authority();
    let SaveValue::Metadata(metadata) = state.metadata_snapshot().value else {
        panic!("metadata")
    };
    let mut setup = authority();
    let mut ctx = TickContext::harness(&mut setup, TickBudget::full());
    let mut saved = Chunk {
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
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    saved.drops[31].generation = 19;
    saved.furnaces[31].generation = 20;
    saved.chests[15].generation = 21;
    ctx.preload_ready_chunk(world::ReadyChunk::try_new(key(0), 1, 8, saved).unwrap());
    for (pos, block) in [(BlockPos::new(1, 1, 1), 11), (BlockPos::new(2, 80, 2), 9)] {
        let observed = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, block).unwrap()],
            )
            .unwrap();
    }
    let expected = ctx.resident_snapshot().ready_snapshot().remove(0).3;
    drop(ctx);
    let store = AutosaveScheduler::try_new(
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
            DiskStore::open(
                &root.0,
                DiskOptions {
                    create: metadata,
                    region_handle_cap: 1,
                },
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut owners = Owners {
        store,
        pool: GenerationPool::try_new(
            domain::WorldGenSettings::with_defaults(42),
            domain::ChunkPos::new(0, 0),
            false,
            1,
        )
        .unwrap(),
        closed: false,
    };
    let ticket = owners
        .store
        .submit(SaveRequest {
            snapshots: vec![
                OwnedSnapshot::try_new(
                    SaveKey::Chunk(key(0)),
                    9,
                    1,
                    SaveUrgency::Autosave,
                    SaveValue::Chunk(ChunkSave {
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
    let completion = loop {
        owners.store.drive_workers();
        if let SavePoll::Completed(v) = StoreHandle::poll(&mut owners.store, ticket) {
            break v;
        }
        assert!(!until.expired(Instant::now()));
        thread::yield_now();
    };
    state.enable_live_chunks().unwrap();
    state.replace_chunk_wants([key(0)].into()).unwrap();
    world::reset_ready_clones();
    world::reset_materializations();
    let mut driver = ChunkDriver::new();
    driver
        .start_load(&mut state, &mut owners.store, key(0), deadline())
        .unwrap();
    let after_start = (world::ready_clones(), world::materializations());
    let until = deadline();
    let offered = loop {
        owners.store.drive_workers();
        let report = driver.poll(&mut state, &mut owners.store, &mut owners.pool);
        if report.offered == 1 {
            break report;
        }
        assert!(!until.expired(Instant::now()));
        thread::yield_now();
    };
    let after_offer = (world::ready_clones(), world::materializations());
    let tick = state.advance_tick(TickBudget::full());
    let after_tick = (world::ready_clones(), world::materializations());
    let (disk_closed, cpu_closed) = owners.close();
    disk_closed.unwrap();
    cpu_closed.unwrap();
    tick.unwrap();
    assert!(completion.error.is_none());
    assert_eq!(offered.retained, 0);
    assert_eq!(
        (after_start, after_offer, after_tick),
        ((0, 0), (0, 0), (0, 0))
    );
    let mut ctx = TickContext::for_tick(&mut state, TickBudget::full());
    let read = ctx.read();
    assert_eq!(
        read.block(Dimension::OVERWORLD, BlockPos::new(1, 1, 1)),
        Some(11)
    );
    assert_eq!(
        read.block(Dimension::OVERWORLD, BlockPos::new(2, 80, 2)),
        Some(9)
    );
    assert_eq!(read.highest_non_air(Dimension::OVERWORLD, 1, 1), Some(1));
    assert_eq!(read.highest_non_air(Dimension::OVERWORLD, 2, 2), Some(80));
    assert_eq!(read.container_refs(key(0)).len(), 2);
    ctx.commit_carried();
    drop(ctx);
    let SaveValue::ChunkView(view) = state
        .capture_chunk_snapshot(key(0), SaveUrgency::Unload)
        .unwrap()
        .value
    else {
        panic!("capture")
    };
    assert_eq!(view, view.clone());
    assert_eq!(world::ready_clones(), 0);
    assert_eq!(world::materializations(), 0);
    assert_eq!(view.materialize().chunk, expected);
}

struct FaultLoad {
    body: Option<world::PreparedChunk>,
    polls: usize,
}
impl ChunkLoadPort for FaultLoad {
    fn start_chunk(
        &mut self,
        _: ChunkKey,
        _: u64,
        _: Deadline,
    ) -> Result<ChunkRequestId, ServerError> {
        ChunkRequestId::try_new(1)
    }
    fn poll_chunk(&mut self, _: ChunkRequestId) -> ChunkLoadPoll {
        self.polls += 1;
        ChunkLoadPoll::Loaded(self.body.take())
    }
    fn cancel_chunk(&mut self, _: ChunkRequestId) -> Result<(), ServerError> {
        panic!("ambiguous ownership cannot cancel")
    }
}
struct NeverGeneration;
impl GenerationPort for NeverGeneration {
    fn start_generation(&mut self, _: ChunkKey, _: u64) -> Result<ChunkRequestId, ServerError> {
        panic!("no implicit generation")
    }
    fn poll_generation(&mut self, _: ChunkRequestId) -> GenerationPoll {
        panic!("no generation request")
    }
    fn cancel_generation(&mut self, _: ChunkRequestId) -> Result<(), ServerError> {
        panic!("no implicit cancellation")
    }
}
#[test]
fn refused_identity_retains_original_body_and_request_without_cloning() {
    let mut state = authority();
    state.enable_live_chunks().unwrap();
    state.replace_chunk_wants([key(0)].into()).unwrap();
    let mut original = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 2,
                palette: vec![],
                packed: vec![]
            };
            24
        ],
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    original.drops[31].generation = 19;
    original.furnaces[31].generation = 20;
    original.chests[15].generation = 21;
    let body = world::PreparedChunk::try_new(
        key(99),
        17,
        RecoveredChunk {
            chunk: original.clone(),
            revision: 9,
            persisted_revision: 7,
            needs_rewrite: true,
            recovered: true,
        },
    )
    .unwrap();
    let mut loads = FaultLoad {
        body: Some(body),
        polls: 0,
    };
    let mut driver = ChunkDriver::new();
    world::reset_ready_clones();
    world::reset_materializations();
    let request = driver
        .start_load(&mut state, &mut loads, key(0), deadline())
        .unwrap();
    let first = driver.poll(&mut state, &mut loads, &mut NeverGeneration);
    let second = driver.poll(&mut state, &mut loads, &mut NeverGeneration);
    assert_eq!((first.polled, second.polled, loads.polls), (1, 0, 1));
    assert_eq!((world::ready_clones(), world::materializations()), (0, 0));
    let record = driver.loads.remove(&key(0)).unwrap();
    assert_eq!(
        (record.key, record.generation, record.request),
        (key(0), 1, Some(request))
    );
    let Some(AcquiredChunkEvent::Load {
        key: outer,
        generation,
        request: id,
        result: Ok(Some(held)),
    }) = record.event
    else {
        panic!("original held owner")
    };
    assert_eq!((outer, generation, id), (key(0), 1, request));
    assert_eq!(
        (
            held.key(),
            held.generation(),
            held.revision(),
            held.persisted_revision(),
            held.needs_rewrite(),
            held.recovered()
        ),
        (key(99), 17, 9, 7, true, true)
    );
    assert_eq!(
        held.into_parts().0.capture(None, None).materialize().chunk,
        original
    );
}
