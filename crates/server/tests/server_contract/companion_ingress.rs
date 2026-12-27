use domain::{BlockPos, CompanionId};
use server::contracts::{
    AgentRequestId, CompanionAction, CompanionActionEnvelope, CompanionActionEnvelopeParts,
    Resource, RunId, ServerError, SnapshotId,
};
use server::core::companion_ingress::{
    CompanionIngress, CompanionTaskGate, CompanionTaskGateParts, SessionlessCandidate,
};

fn assert_sessionless<C: SessionlessCandidate>() {}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn companion(tag: u8) -> CompanionId {
    CompanionId::try_from_bytes(uuid(tag)).unwrap()
}

fn gate_for(id: CompanionId) -> CompanionTaskGate {
    let tag = id.bytes()[0];
    CompanionTaskGate::try_new(CompanionTaskGateParts {
        companion_id: id,
        request_id: AgentRequestId::try_from_bytes(uuid(tag.wrapping_add(0xA0))).unwrap(),
        run_id: RunId::try_from_bytes(uuid(tag.wrapping_add(0xB0))).unwrap(),
        snapshot_id: SnapshotId::try_from_bytes(uuid(tag.wrapping_add(0xC0))).unwrap(),
        snapshot_digest: [0xAB; 32],
        generation: 5,
        attempt: 7,
    })
    .unwrap()
}

fn envelope_for(id: CompanionId, gate: &CompanionTaskGate) -> CompanionActionEnvelope {
    CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: id,
        source_tick: 10,
        request_id: gate.request_id(),
        run_id: gate.run_id(),
        snapshot_id: gate.snapshot_id(),
        generation: gate.generation(),
        attempt: gate.attempt(),
        snapshot_digest: gate.snapshot_digest(),
        action: CompanionAction::MineRelease,
    })
    .unwrap()
}

fn expect_invalid(error: ServerError, field: &'static str) {
    assert_eq!(error, ServerError::InvalidInput { field });
}

#[test]
fn wrong_attempt_digest_and_cap() {
    let mut ingress = CompanionIngress::try_new().unwrap();
    let tick = 100;
    let gate = gate_for(companion(0x11));

    let mut wrong_attempt = envelope_for(companion(0x11), &gate);
    wrong_attempt.attempt += 1;
    expect_invalid(
        ingress.admit(&gate, tick, wrong_attempt).unwrap_err(),
        "companion_attempt",
    );
    let mut wrong_digest = envelope_for(companion(0x11), &gate);
    wrong_digest.snapshot_digest = [0xCD; 32];
    expect_invalid(
        ingress.admit(&gate, tick, wrong_digest).unwrap_err(),
        "snapshot_digest",
    );
    assert_eq!(ingress.pending(), 0);

    for tag in 1..=4u8 {
        let id = companion(tag);
        let candidate_gate = gate_for(id);
        let receipt = ingress
            .admit(&candidate_gate, tick, envelope_for(id, &candidate_gate))
            .unwrap();
        assert_eq!(receipt.tick(), tick);
        assert_eq!(receipt.arrival_index(), u64::from(tag - 1));
    }
    assert_eq!(ingress.pending(), 4);

    let overflow_gate = gate_for(companion(9));
    let fifth = envelope_for(companion(9), &overflow_gate);
    assert_eq!(
        ingress.admit(&overflow_gate, tick, fifth).unwrap_err(),
        ServerError::Capacity {
            resource: Resource::Commands,
            limit: 4,
            observed: 5,
        }
    );
    assert_eq!(ingress.pending(), 4);

    let drained = ingress.drain();
    assert_eq!(drained.len(), 4);
    for (position, queued) in drained.iter().enumerate() {
        assert_eq!(queued.arrival_index, position as u64);
    }
    let next_gate = gate_for(companion(0x21));
    let next = envelope_for(companion(0x21), &next_gate);
    assert_eq!(
        ingress
            .admit(&next_gate, tick, next)
            .unwrap()
            .arrival_index(),
        4
    );
}

#[test]
fn valid_and_duplicate() {
    let mut ingress = CompanionIngress::try_new().unwrap();
    let tick = 40;
    let gate = gate_for(companion(0x31));
    let candidate = envelope_for(companion(0x31), &gate);

    let receipt = ingress.admit(&gate, tick, candidate.clone()).unwrap();
    assert_eq!(receipt.tick(), tick);
    assert_eq!(receipt.arrival_index(), 0);
    assert_eq!(ingress.pending(), 1);

    let duplicate = envelope_for(companion(0x31), &gate);
    expect_invalid(
        ingress.admit(&gate, tick, duplicate).unwrap_err(),
        "companion_action",
    );
    assert_eq!(ingress.pending(), 1);

    let drained = ingress.drain();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].arrival_index, 0);
    assert_eq!(drained[0].envelope, candidate);
    let next_gate = gate_for(companion(0x32));
    let next = envelope_for(companion(0x32), &next_gate);
    assert_eq!(
        ingress
            .admit(&next_gate, tick, next)
            .unwrap()
            .arrival_index(),
        1
    );
}

#[test]
fn cancelled_generation_nan_invalid_target() {
    assert_sessionless::<CompanionActionEnvelope>();

    let mut ingress = CompanionIngress::try_new().unwrap();
    let tick = 60;
    let gate = gate_for(companion(0x41));

    let mut cancelled = envelope_for(companion(0x41), &gate);
    cancelled.generation = gate.generation() - 1;
    expect_invalid(
        ingress.admit(&gate, tick, cancelled).unwrap_err(),
        "companion_generation",
    );
    assert_eq!(ingress.pending(), 0);

    let mut nan = envelope_for(companion(0x41), &gate);
    nan.action = CompanionAction::Move {
        move_x: 1,
        move_z: 0,
        jump: false,
        yaw: f32::NAN,
    };
    expect_invalid(ingress.admit(&gate, tick, nan).unwrap_err(), "yaw");
    assert_eq!(ingress.pending(), 0);

    let mut above = envelope_for(companion(0x41), &gate);
    above.action = CompanionAction::MineHold {
        target: BlockPos::new(0, 320, 0),
    };
    expect_invalid(ingress.admit(&gate, tick, above).unwrap_err(), "target");
    let mut below = envelope_for(companion(0x41), &gate);
    below.action = CompanionAction::Place {
        target: BlockPos::new(0, -65, 0),
        block: 1,
    };
    expect_invalid(ingress.admit(&gate, tick, below).unwrap_err(), "target");
    assert_eq!(ingress.pending(), 0);

    let valid = envelope_for(companion(0x41), &gate);
    assert_eq!(
        ingress.admit(&gate, tick, valid).unwrap().arrival_index(),
        0
    );
}
