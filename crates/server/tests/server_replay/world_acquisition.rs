use domain::{ChunkPos, Dimension, Season, Weather, WorldState, WorldStateParts};
use server::contracts::{
    ChunkKey, ChunkRequestId, ChunkResult, Expected, FixtureState, Observed, PhaseReport, RuleCall,
    RulePhase, RuleReject, ServerError, TickBudget, TickCounters,
};
use server::core::mailbox::{self, ChunkAdmission};
use server::rules::world_acquisition::{self, AcquireOutcome, AcquireRefusal, ChunkWants};
use server::state::{AuthorityState, TickContext};
use storage::Chunk;

use super::{assert_expected, canonical_state_sha256, limits};

fn key(x: i32, z: i32) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, z),
    }
}

fn request_id(raw: u64) -> ChunkRequestId {
    ChunkRequestId::try_new(raw).expect("request id")
}

fn completion(request: u64, generation: u64, item: ChunkKey) -> ChunkResult {
    ChunkResult {
        request: request_id(request),
        key: item,
        generation,
        result: Ok(Chunk {
            sections: Vec::new(),
            biomes: storage::uniform_biome_sections(0),
            drops: Vec::new(),
            furnaces: Vec::new(),
            chests: Vec::new(),
        }),
    }
}

fn failed_completion(request: u64, generation: u64, item: ChunkKey) -> ChunkResult {
    ChunkResult {
        request: request_id(request),
        key: item,
        generation,
        result: Err(ServerError::Cancelled),
    }
}

fn fixture_state() -> FixtureState {
    FixtureState {
        runtime: Vec::new(),
        actors: Vec::new(),
        chunks: Vec::new(),
        inventories: Vec::new(),
        containers: Vec::new(),
        work: server::contracts::WorkState::default(),
        sleep: server::contracts::SleepState {
            beds: Vec::new(),
            day_phase_offset: 0,
            pending_offset: None,
        },
        projectiles: Vec::new(),
        drops: Vec::new(),
        world: world(),
    }
}

fn world() -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset: 0,
        world_time_ticks: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .expect("fixture world")
}

fn expected_initial() -> Expected {
    Expected {
        events: Vec::new(),
        state_sha256: canonical_state_sha256(&fixture_state()),
        class: None,
        counters: TickCounters::default(),
    }
}

fn run_phase(call: RuleCall<'_>) -> (Result<PhaseReport, ServerError>, Observed) {
    let mut authority = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context =
        TickContext::from_fixture(&mut authority, &fixture_state(), TickBudget::full());
    let report = world_acquisition::run(&mut context, call);
    let failed = report.is_err();
    let state = context.snapshot_state(world());
    (
        report,
        Observed {
            events: context.events().to_vec(),
            counters: TickCounters {
                executed_tick: context.read().tick(),
                ..TickCounters::default()
            },
            state_sha256: canonical_state_sha256(&state),
            class: if failed {
                Some(RuleReject::StaleObservation)
            } else {
                None
            },
        },
    )
}

fn acquire_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Acquire,
        actor: None,
        command: None,
        internal: None,
    }
}

fn authority(ready_chunk_results: usize) -> AuthorityState {
    AuthorityState::try_new(
        server::contracts::ServerLimits::try_new(1, 4096, 512, ready_chunk_results, 64, 1_048_576)
            .expect("limits"),
        7,
    )
    .expect("authority")
}

fn overlay_hash(authority: &mut AuthorityState) -> [u8; 32] {
    let context = TickContext::from_fixture(authority, &fixture_state(), TickBudget::full());
    canonical_state_sha256(&context.snapshot_state(world()))
}

fn apply_drained(wants: &mut ChunkWants, authority: &mut AuthorityState) -> PhaseReport {
    let drained = authority.drain_chunks(64);
    world_acquisition::apply_drained(wants, &drained)
}

#[test]
fn wanted_cancel_duplicate() {
    let (report, observed) = run_phase(RuleCall {
        phase: RulePhase::Publish,
        ..acquire_call()
    });
    assert_eq!(
        report,
        Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        })
    );
    assert_eq!(observed.class, None);
    assert_expected(&observed, &expected_initial());
    let (report, observed) = run_phase(acquire_call());
    assert_eq!(
        report,
        Ok(PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        })
    );
    assert_expected(&observed, &expected_initial());

    let mut authority = authority(64);
    let before = canonical_state_sha256(&fixture_state());
    let mut wants = ChunkWants::new();
    let item = key(2, -4);
    wants.want(item, 3, request_id(1));
    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(1, 3, item)),
        Ok(ChunkAdmission::Admitted)
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(drained.len(), 1);
    assert_eq!(
        world_acquisition::apply(&mut wants, drained.first().expect("record")),
        AcquireOutcome::Installed,
        "the matching generation-3 completion installs exactly once"
    );
    let replayed = [completion(1, 3, item)];
    assert_eq!(
        world_acquisition::apply_drained(&mut wants, &replayed),
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1
        },
        "the same completion never installs twice"
    );
    assert_eq!(
        world_acquisition::apply(&mut wants, replayed.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::AlreadyConsumed)
    );

    wants.want(key(4, -4), 3, request_id(2));
    mailbox::cancel_chunk_request(&mut authority, request_id(2));
    assert_eq!(
        wants.forget(key(4, -4)),
        Some(request_id(2)),
        "unsubscribe returns the issued request for the tombstone"
    );
    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(2, 3, key(4, -4))),
        Ok(ChunkAdmission::CancelledDiscarded)
    );
    assert_eq!(authority.chunk_discard_counts(), (1, 0));
    assert!(
        authority.drain_chunks(64).is_empty(),
        "a cancelled completion is never queued for install"
    );

    wants.want(key(6, -4), 3, request_id(3));
    assert_eq!(wants.forget(key(6, -4)), Some(request_id(3)));
    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(3, 3, key(6, -4))),
        Ok(ChunkAdmission::Admitted)
    );
    assert_eq!(
        apply_drained(&mut wants, &mut authority),
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1
        }
    );
    let orphan = [completion(3, 3, key(6, -4))];
    assert_eq!(
        world_acquisition::apply(&mut wants, orphan.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::NotWanted)
    );

    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(4, 2, item)),
        Ok(ChunkAdmission::Admitted)
    );
    assert_eq!(
        apply_drained(&mut wants, &mut authority),
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1
        }
    );
    let stale = [completion(4, 2, item)];
    assert_eq!(
        world_acquisition::apply(&mut wants, stale.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::StaleGeneration {
            wanted: 3,
            found: 2
        })
    );
    assert_eq!(
        overlay_hash(&mut authority),
        before,
        "every refusal path leaves the world hash unchanged"
    );
}

#[test]
fn ready_result_cap_plus_one() {
    let mut authority = authority(64);
    let before = canonical_state_sha256(&fixture_state());
    for request in 1..=64u64 {
        assert_eq!(
            mailbox::admit_chunk_result(
                &mut authority,
                completion(request, 1, key(request as i32, 0))
            ),
            Ok(ChunkAdmission::Admitted),
            "the first 64 pending results are admitted"
        );
    }
    let plus_one = completion(65, 1, key(65, 0));
    let returned = match mailbox::admit_chunk_result(&mut authority, plus_one.clone()) {
        Err(owned) => owned,
        Ok(_) => panic!("the 65th pending result must be refused whole"),
    };
    assert_eq!(
        returned, plus_one,
        "refusal returns the producer's owned record unchanged"
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(drained.len(), 64, "exactly the cap is queued");
    assert!(
        drained.iter().all(|record| record.request.get() != 65),
        "the refused completion never reaches the install queue"
    );
    assert_eq!(
        overlay_hash(&mut authority),
        before,
        "the cap refusal leaves the world hash unchanged with no partial install"
    );
}

#[test]
fn drained_repeat_not_reinstalled() {
    let mut authority = authority(64);
    let before = canonical_state_sha256(&fixture_state());
    let mut wants = ChunkWants::new();
    let item = key(0, 0);
    wants.want(item, 3, request_id(1));

    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(1, 3, item)),
        Ok(ChunkAdmission::Admitted)
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(drained.len(), 1);
    assert_eq!(
        world_acquisition::apply(&mut wants, drained.first().expect("record")),
        AcquireOutcome::Installed
    );
    assert!(
        authority.drain_chunks(64).is_empty(),
        "the predecessor completion was drained"
    );

    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, completion(1, 3, item)),
        Ok(ChunkAdmission::Admitted),
        "the mailbox re-admission is the gap this install gate pins"
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(drained.len(), 1);
    assert_eq!(
        world_acquisition::apply_drained(&mut wants, &drained),
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 1
        },
        "the drained replay never installs a second time"
    );
    assert_eq!(
        world_acquisition::apply(&mut wants, drained.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::AlreadyConsumed)
    );
    assert_eq!(overlay_hash(&mut authority), before);

    let retry_key = key(2, 0);
    wants.want(retry_key, 5, request_id(9));
    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, failed_completion(9, 5, retry_key)),
        Ok(ChunkAdmission::Admitted)
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(
        world_acquisition::apply(&mut wants, drained.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::Failed)
    );
    assert_eq!(
        wants.want_at(retry_key),
        Some((5, request_id(9))),
        "a failed completion keeps the want for the retry"
    );
    assert_eq!(
        mailbox::admit_chunk_result(&mut authority, failed_completion(9, 5, retry_key)),
        Ok(ChunkAdmission::Admitted)
    );
    let drained = authority.drain_chunks(64);
    assert_eq!(
        world_acquisition::apply(&mut wants, drained.first().expect("record")),
        AcquireOutcome::Refused(AcquireRefusal::AlreadyConsumed)
    );
    assert_eq!(
        overlay_hash(&mut authority),
        before,
        "failed and repeated completions leave the world hash unchanged"
    );
}
