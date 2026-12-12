use super::*;
use domain::{ChunkPos, Dimension};
fn key(x: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    }
}
fn request(id: u64) -> ChunkRequestId {
    ChunkRequestId::try_new(id).unwrap()
}
fn book(n: i32) -> AcquisitionState {
    let mut b = AcquisitionState::default();
    b.enable();
    b.replace_wants((0..n).map(key).collect()).unwrap();
    b
}
fn missing(key: ChunkKey, generation: u64, request: ChunkRequestId) -> AcquiredChunkEvent {
    AcquiredChunkEvent::Load {
        key,
        generation,
        request,
        result: Ok(None),
    }
}
#[test]
fn load_bound_abort_alias_and_scalar_overflow_leave_original_ownership() {
    let mut b = book(9);
    let reservations: Vec<_> = (0..8).map(|x| b.reserve_load(key(x)).unwrap()).collect();
    assert_eq!(
        b.reserve_load(key(8)),
        Err(ServerError::Capacity {
            resource: Resource::ChunkRequests,
            limit: 8,
            observed: 9
        })
    );
    b.bind_load(reservations[0], request(1)).unwrap();
    assert_eq!(
        b.bind_load(reservations[1], request(1)),
        Err(invalid("chunk_request_identity"))
    );
    assert_eq!(
        b.abort_load(reservations[0], ServerError::Cancelled),
        Err(invalid("chunk_reservation"))
    );
    b.abort_load(reservations[1], ServerError::Cancelled)
        .unwrap();
    let retry = b.reserve_load(key(1)).unwrap();
    assert!(retry.generation() > reservations[1].generation());
    assert_eq!(
        b.bind_load(reservations[1], request(2)),
        Err(invalid("chunk_reservation"))
    );
    b.abort_load(retry, ServerError::Cancelled).unwrap();
    let before = b.ownership_counts();
    b.last_generation = u64::MAX;
    assert_eq!(b.reserve_load(key(1)), Err(invalid("chunk_generation")));
    assert_eq!(b.ownership_counts(), before);
    assert_eq!(b.loads.aliases.get(&request(1)), Some(&(key(0), 1)));
}
#[test]
fn separate_aliases_eight_each_and_sixteen_staged_with_no_history() {
    let mut b = book(17);
    for x in 0..8 {
        let r = b.reserve_load(key(x)).unwrap();
        let id = request(x as u64 + 1);
        b.bind_load(r, id).unwrap();
        b.offer(missing(key(x), r.generation(), id)).unwrap();
    }
    for event in b.drain() {
        assert!(b.settle(&event));
        let (_, key, _, _) = event.identity();
        b.missing(key);
    }
    let mut generations = Vec::new();
    for x in 0..8 {
        let r = b.reserve_generation(key(x)).unwrap();
        b.bind_generation(r, request(x as u64 + 1)).unwrap();
        generations.push(r);
    }
    let r = b.reserve_load(key(16)).unwrap();
    b.bind_load(r, request(99)).unwrap();
    let event = missing(key(16), r.generation(), request(99));
    b.offer(event).unwrap();
    let event = b.drain().pop().unwrap();
    assert!(b.settle(&event));
    b.missing(key(16));
    assert_eq!(
        b.reserve_generation(key(16)),
        Err(ServerError::Capacity {
            resource: Resource::ChunkRequests,
            limit: 8,
            observed: 9
        })
    );
    for (x, r) in generations.iter().enumerate().rev() {
        b.offer(AcquiredChunkEvent::Generated {
            key: r.key(),
            generation: r.generation(),
            request: request(x as u64 + 1),
            result: Err(ServerError::Cancelled),
        })
        .unwrap();
    }
    for x in (8..16).rev() {
        let r = b.reserve_load(key(x)).unwrap();
        let id = request(x as u64 - 7);
        b.bind_load(r, id).unwrap();
        b.offer(missing(key(x), r.generation(), id)).unwrap();
    }
    assert_eq!(b.ownership_counts(), (17, 8, 8, 16, 8, 8));
    let refused = b
        .offer(missing(
            key(8),
            b.facts(key(8)).unwrap().generation,
            request(1),
        ))
        .unwrap_err();
    assert_eq!(
        refused.error,
        ServerError::Capacity {
            resource: Resource::ChunkResults,
            limit: 16,
            observed: 17
        }
    );
    b.replace_wants(BTreeSet::new()).unwrap();
    let events = b.drain();
    let keys: Vec<_> = events.iter().map(|event| event.identity().1).collect();
    assert_eq!(keys, (8..16).chain(0..8).map(key).collect::<Vec<_>>());
    for event in events {
        assert!(b.settle(&event));
        let (_, key, _, _) = event.identity();
        b.failed(key, ServerError::Cancelled);
    }
    assert_eq!(b.ownership_counts(), (0, 0, 0, 0, 0, 0));
}
#[test]
fn wanted_and_managed_limits_refuse_before_mutation() {
    let mut b = book(1);
    assert_eq!(
        b.replace_wants((0..36_661).map(key).collect()),
        Err(ServerError::Capacity {
            resource: Resource::ChunkWants,
            limit: 36_660,
            observed: 36_661
        })
    );
    assert_eq!(b.wants, BTreeSet::from([key(0)]));
    for x in 1..=36_676 {
        b.records.insert(
            key(x),
            Record {
                facts: LiveChunkFacts {
                    generation: 1,
                    revision: 1,
                    persisted_revision: 0,
                    needs_rewrite: false,
                    recovered: false,
                    wanted: false,
                    phase: LiveChunkPhase::Unloading,
                },
                request: None,
                error: None,
                estimate: Some(4096),
            },
        );
    }
    assert_eq!(
        b.reserve_load(key(0)),
        Err(ServerError::Capacity {
            resource: Resource::ResidentChunks,
            limit: 36_676,
            observed: 36_677
        })
    );
    assert_eq!(b.last_generation, 0);
    assert_eq!(b.loads.reserved, 0);
}
#[test]
fn wrong_outer_source_request_and_duplicate_preserve_expected_alias() {
    let mut b = book(2);
    let r = b.reserve_load(key(0)).unwrap();
    b.bind_load(r, request(1)).unwrap();
    for event in [
        missing(key(1), r.generation(), request(1)),
        missing(key(0), r.generation() + 1, request(1)),
        missing(key(0), r.generation(), request(2)),
        AcquiredChunkEvent::Generated {
            key: key(0),
            generation: r.generation(),
            request: request(1),
            result: Err(ServerError::Cancelled),
        },
    ] {
        let identity = event.identity();
        let rejected = b.offer(event).unwrap_err();
        assert_eq!(rejected.error, invalid("chunk_completion_identity"));
        assert_eq!(rejected.event.identity(), identity);
    }
    b.offer(missing(key(0), r.generation(), request(1)))
        .unwrap();
    assert_eq!(
        b.offer(missing(key(0), r.generation(), request(1)))
            .unwrap_err()
            .error,
        invalid("chunk_completion_identity")
    );
    assert_eq!(
        b.loads.aliases.get(&request(1)),
        Some(&(key(0), r.generation()))
    );
    let stale = missing(key(0), r.generation() + 1, request(1));
    assert!(!b.settle(&stale));
    assert_eq!(b.loads.reserved, 1);
}
