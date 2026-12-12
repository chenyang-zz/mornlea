use super::*;
use domain::{ChunkPos, Dimension, PlayerId};
use protocol::{LoginStart, admit_login};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn login(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    admit_login(inbound).unwrap()
}

/// Go `attachTrustedObserverLocked` refuses a disabled observer with
/// `ErrInvalidSession`; the Rust equivalent is the invalid `session` input.
#[test]
fn disabled_attach_is_invalid_session() {
    let mut state = authority();
    let err = state.attach_trusted_observer().expect_err("disabled");
    assert_eq!(err, ServerError::InvalidInput { field: "session" });
    assert_eq!(state.trusted_observer_count(), 0);
}

/// Go `attachTrustedObserverLocked` returns `ErrInvalidSession` for a
/// non-running server, the same error as the disabled branch.
#[test]
fn attach_on_closing_server_is_invalid_session() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    state.phase = ServerPhase::Closing;
    let err = state.attach_trusted_observer().expect_err("closing");
    assert_eq!(err, ServerError::InvalidInput { field: "session" });
    assert_eq!(state.trusted_observer_count(), 0);
}

/// Go evaluates `lifecycle != serverRunning || !TrustedObserver` before
/// `trustedObserver != nil`, so the first check decides the error:
/// closing and disabled together, or closing with an observer already
/// attached, both return `ErrInvalidSession` (never `ErrSessionExists`).
#[test]
fn attach_check_order_follows_go() {
    let mut state = authority();
    state.phase = ServerPhase::Closing;
    assert!(!state.trusted_observer_enabled());
    assert_eq!(
        state.attach_trusted_observer(),
        Err(ServerError::InvalidInput { field: "session" }),
        "closing and disabled"
    );
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    state.attach_trusted_observer().unwrap();
    state.phase = ServerPhase::Closing;
    assert_eq!(
        state.attach_trusted_observer(),
        Err(ServerError::InvalidInput { field: "session" }),
        "closing with an attached observer"
    );
    state.phase = ServerPhase::Running;
    assert!(matches!(
        state.attach_trusted_observer(),
        Err(ServerError::Capacity {
            resource: Resource::TrustedObservers,
            ..
        })
    ));
}

/// Session-id exhaustion uses the same refusal as player admission.
#[test]
fn attach_with_exhausted_ids_matches_player_refusal() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    state.ids_exhausted = true;
    let observer_err = state.attach_trusted_observer().expect_err("exhausted");
    let player_err = state
        .admit(login(1, "Ada"), TransportKind::Memory)
        .expect_err("exhausted");
    assert_eq!(observer_err, player_err);
    assert!(matches!(
        observer_err,
        ServerError::Capacity {
            resource: Resource::Players,
            ..
        }
    ));
    assert_eq!(state.trusted_observer_count(), 0);
}

#[test]
fn observer_placeholder_id_constructs_without_panic() {
    let id = observer_placeholder_player_id().expect("valid v4 placeholder");
    assert_eq!(id.bytes(), OBSERVER_PLACEHOLDER_BYTES);
}

#[test]
fn attach_does_not_consume_player_slot() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    assert!(state.is_trusted_observer(observer));
    assert_eq!(state.trusted_observer_count(), 1);
    assert_eq!(state.occupied, 0, "observer must not increment occupied");
    for tag in 1..=8u8 {
        state
            .admit(login(tag, &format!("P{tag}")), TransportKind::Memory)
            .expect("eight players still admit beside the observer");
    }
    assert_eq!(state.occupied, 8);
    let ninth = state.admit(login(9, "Ivy"), TransportKind::Memory);
    assert!(matches!(
        ninth,
        Err(ServerError::Capacity {
            resource: Resource::Players,
            ..
        })
    ));
    // No resident player actor for the observer session.
    assert!(
        !state
            .residents
            .actors
            .iter()
            .any(|actor| actor.key == ActorKey::Player(observer))
    );
}

#[test]
fn second_attach_is_capacity() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    state.attach_trusted_observer().unwrap();
    let err = state.attach_trusted_observer().expect_err("cap");
    assert!(matches!(
        err,
        ServerError::Capacity {
            resource: Resource::TrustedObservers,
            limit: MAX_TRUSTED_OBSERVERS,
            observed: 2,
        }
    ));
}

#[test]
fn center_applies_only_at_tick_boundary() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    let center = ChunkPos::new(4, -2);
    state
        .set_trusted_observer_center(observer, Dimension::OVERWORLD, center)
        .unwrap();
    assert!(
        state.applied_trusted_observer_center(observer).is_none(),
        "pending center is not applied before a tick"
    );
    {
        let _ctx = TickContext::for_tick(&mut state, TickBudget::full());
    }
    let applied = state
        .applied_trusted_observer_center(observer)
        .expect("applied after tick boundary");
    assert_eq!(applied.0, Dimension::OVERWORLD);
    assert_eq!(applied.1, center);
    assert_eq!(applied.2, 1);
}

#[test]
fn attach_detach_center_refuse_during_tick() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    let ctx = TickContext::for_tick(&mut state, TickBudget::full());
    assert!(matches!(
        ctx.authority.attach_trusted_observer(),
        Err(ServerError::InvalidState { .. })
    ));
    assert!(matches!(
        ctx.authority.detach_trusted_observer(observer),
        Err(ServerError::InvalidState { .. })
    ));
    assert!(matches!(
        ctx.authority.set_trusted_observer_center(
            observer,
            Dimension::OVERWORLD,
            ChunkPos::new(0, 0)
        ),
        Err(ServerError::InvalidState { .. })
    ));
    drop(ctx);
    state.detach_trusted_observer(observer).unwrap();
    assert_eq!(state.trusted_observer_count(), 0);
    assert_eq!(state.occupied, 0);
}

#[test]
fn set_center_when_disabled_is_typed_refusal() {
    let mut state = authority();
    let err = state.set_trusted_observer_center(
        SessionKey::from_raw(1).unwrap(),
        Dimension::OVERWORLD,
        ChunkPos::new(0, 0),
    );
    assert!(matches!(
        err,
        Err(ServerError::InvalidInput {
            field: TRUSTED_OBSERVER_DISABLED
        })
    ));
}

/// Go `setTrustedObserverCenterLocked` folds a non-running server into
/// `ErrTrustedObserverDisabled`.
#[test]
fn set_center_on_closing_server_is_disabled_refusal() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    state.phase = ServerPhase::Closing;
    let err =
        state.set_trusted_observer_center(observer, Dimension::OVERWORLD, ChunkPos::new(0, 0));
    assert_eq!(
        err,
        Err(ServerError::InvalidInput {
            field: TRUSTED_OBSERVER_DISABLED
        })
    );
}

/// Go `setTrustedObserverCenterLocked` checks lifecycle before the
/// dimension, so a closing server refuses a non-overworld center as
/// disabled rather than as an invalid center.
#[test]
fn set_center_check_order_follows_go() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    let nether = Dimension::new(1).unwrap();
    assert_eq!(
        state.set_trusted_observer_center(observer, nether, ChunkPos::new(0, 0)),
        Err(ServerError::InvalidInput {
            field: "trusted_observer_center"
        })
    );
    state.phase = ServerPhase::Closing;
    assert_eq!(
        state.set_trusted_observer_center(observer, nether, ChunkPos::new(0, 0)),
        Err(ServerError::InvalidInput {
            field: TRUSTED_OBSERVER_DISABLED
        })
    );
}

#[test]
fn retire_player_does_not_detach_observer() {
    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    let player = state.admit(login(1, "Ada"), TransportKind::Memory).unwrap();
    state.retire(player, CloseReason::PeerGone).unwrap();
    assert!(state.is_trusted_observer(observer));
    assert_eq!(state.occupied, 0);
}

#[test]
fn publish_saturation_detaches_only_the_observer() {
    use crate::core::publication::PreparedFrame;
    use protocol::{CommandRejected, ProtocolCodec, ServerPacket};

    let mut state = authority();
    state.set_trusted_observer_enabled(true).unwrap();
    let observer = state.attach_trusted_observer().unwrap();
    let player = state.admit(login(1, "Ada"), TransportKind::Memory).unwrap();
    let limit = state.limits().session_outbox();
    let mut codec = ProtocolCodec::new().unwrap();
    let packet = ServerPacket::CommandRejected(CommandRejected::new(1, 1).unwrap());
    for _ in 0..limit {
        let frame = PreparedFrame::encode(&mut codec, &packet).unwrap();
        let outcome = state.enqueue_prepared(observer, frame).unwrap();
        assert_eq!(outcome, crate::core::publication::EnqueueOutcome::Queued);
    }
    let overflow = PreparedFrame::encode(&mut codec, &packet).unwrap();
    let outcome = state.enqueue_prepared(observer, overflow).unwrap();
    assert_eq!(outcome, crate::core::publication::EnqueueOutcome::Closed);
    assert!(
        !state.is_trusted_observer(observer),
        "saturated observer must detach"
    );
    assert!(
        state.session(player).is_some(),
        "player session must survive observer saturation"
    );
    assert_eq!(state.occupied, 1);
}
