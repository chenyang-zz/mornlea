use std::thread;
use std::time::{Duration, Instant};

use domain::{ChunkPos, Dimension, WorldState};
use server::contracts::{
    ChunkKey, ChunkRequestId, Deadline, GenerationPoll, GenerationPort, TickBudget, WorkerLifecycle,
};
use server::core::generation_worker::GenerationPool;
use server::core::world::PreparedChunk;
use server::state::{AuthorityState, TickContext};
use sha2::{Digest, Sha256};
use storage::{Chunk, checked_section};

fn key(dimension: Dimension, x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(x, z),
    }
}
fn deadline() -> Deadline {
    Deadline::at(Instant::now() + Duration::from_secs(5))
}
fn poll_actual(pool: &mut GenerationPool, request: ChunkRequestId) -> PreparedChunk {
    let until = deadline();
    loop {
        match pool.poll_generation(request) {
            GenerationPoll::Ready(prepared) => return prepared,
            GenerationPoll::Failed(error) => panic!("actual generation failed: {error:?}"),
            GenerationPoll::Pending => {
                assert!(!until.expired(Instant::now()), "actual provider deadline");
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
fn dense_hash(prepared: PreparedChunk, expected: ChunkKey, generation: u64) -> (String, Chunk) {
    assert_eq!(prepared.key(), expected);
    assert_eq!(prepared.generation(), generation);
    assert_eq!(prepared.revision(), 1);
    assert_eq!(prepared.persisted_revision(), 0);
    assert!(!prepared.needs_rewrite());
    assert!(!prepared.recovered());
    let (ready, persisted, rewrite, recovered) = prepared.into_parts();
    assert_eq!((persisted, rewrite, recovered), (0, false, false));
    let mut authority = AuthorityState::try_new(super::limits(), 42).unwrap();
    let mut observation = TickContext::harness(&mut authority, TickBudget::full());
    observation.preload_ready_chunk(ready);
    let snapshot = observation.snapshot_state(
        WorldState::try_new(domain::WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: domain::Weather::Clear,
            season: domain::Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .unwrap(),
    );
    assert_eq!(snapshot.chunks.len(), 1);
    let (actual_key, actual_generation, revision, chunk) = &snapshot.chunks[0];
    assert_eq!(
        (*actual_key, *actual_generation, *revision),
        (expected, generation, 1)
    );
    (hash_chunk(chunk), chunk.clone())
}
fn hash_chunk(chunk: &Chunk) -> String {
    assert_eq!(chunk.sections.len(), 24);
    assert_eq!(
        chunk.drops,
        std::iter::repeat_with(Default::default)
            .take(32)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        chunk.furnaces,
        std::iter::repeat_with(Default::default)
            .take(32)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        chunk.chests,
        std::iter::repeat_with(Default::default)
            .take(16)
            .collect::<Vec<_>>()
    );
    let mut digest = Sha256::new();
    for section in &chunk.sections {
        let checked = checked_section(section).unwrap();
        for cell in 0..4096 {
            digest.update(checked.block_at(cell).unwrap().to_le_bytes());
        }
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn public_pool_matches_origin_negative_goldens_with_independent_ids_and_reuse() {
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        false,
        2,
    )
    .unwrap();
    let origin = key(Dimension::OVERWORLD, 0, 0);
    let negative = key(Dimension::OVERWORLD, -1, -1);
    let first = pool.start_generation(origin, 17).unwrap();
    let second = pool.start_generation(negative, 29).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        dense_hash(poll_actual(&mut pool, second), negative, 29).0,
        "402b8957078c62b7771ca62a10474513eed4896bd5035048ec5ccdb979dc5ed9"
    );
    assert_eq!(
        dense_hash(poll_actual(&mut pool, first), origin, 17).0,
        "18854381892b55dbd97f31526a4c7761526ede9f57d1305567bf41684f600c06"
    );
    assert!(matches!(
        pool.poll_generation(first),
        GenerationPoll::Pending
    ));
    assert_eq!(pool.owned_jobs(), 0);
    for generation in [31, 32] {
        let request = pool.start_generation(negative, generation).unwrap();
        assert!(request.get() > second.get());
        assert_eq!(
            dense_hash(poll_actual(&mut pool, request), negative, generation).0,
            "402b8957078c62b7771ca62a10474513eed4896bd5035048ec5ccdb979dc5ed9"
        );
    }
    pool.close(deadline()).unwrap();
    pool.close(deadline()).unwrap();
    assert_eq!(pool.owned_jobs(), 0);
}

#[test]
fn public_pool_generates_deterministic_depths_caves_and_preserves_prepared_facts() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../testdata/runtime-migration/server/worldgen-seeding.json"
    ))
    .unwrap();
    let legacy = fixture["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["seed"].as_i64() == Some(42) && row["dimension"].as_u64() == Some(1))
        .unwrap();
    let fluid = legacy["fluid"].as_bool().unwrap();
    let mut pool = GenerationPool::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        fluid,
        1,
    )
    .unwrap();
    let depths = key(
        Dimension::DEPTHS,
        legacy["position"][0].as_i64().unwrap() as i32,
        legacy["position"][1].as_i64().unwrap() as i32,
    );
    let mut first_hash = None;
    for generation in [41, 42] {
        let request = pool.start_generation(depths, generation).unwrap();
        let prepared = poll_actual(&mut pool, request);
        let (hash, chunk) = dense_hash(prepared, depths, generation);
        assert_ne!(hash, legacy["dense_sha256"].as_str().unwrap());
        let mut dense = Vec::with_capacity(98_304);
        for section in &chunk.sections {
            let checked = checked_section(section).unwrap();
            for cell in 0..4096 {
                dense.push(checked.block_at(cell).unwrap());
            }
        }
        for lz in 0..16 {
            for lx in 0..16 {
                assert_eq!(dense[lz * 16 + lx], domain::blocks::BEDROCK);
                for y in 127..320 {
                    assert_eq!(
                        dense[(y + 64) * 256 + lz * 16 + lx],
                        domain::blocks::BEDROCK
                    );
                }
            }
        }
        assert!(dense.contains(&domain::blocks::AIR));
        assert!(dense.contains(&domain::blocks::STONE));
        assert!(dense.iter().all(|&b| matches!(
            b,
            domain::blocks::AIR
                | domain::blocks::STONE
                | domain::blocks::BEDROCK
                | domain::blocks::COAL_ORE
                | domain::blocks::IRON_ORE
        )));
        if let Some(prev) = &first_hash {
            assert_eq!(&hash, prev);
        } else {
            first_hash = Some(hash);
        }
    }
    pool.close(deadline()).unwrap();
    assert_eq!(pool.owned_jobs(), 0);
}
