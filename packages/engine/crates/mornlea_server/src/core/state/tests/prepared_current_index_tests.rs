use super::*;
use crate::core::publication::{EnqueueOutcome, PreparedFrame};
use domain::{CommandRejection, Event};
use protocol::{LoginStart, admit_login};

#[test]
fn sequential_reservations_keep_one_current_key_and_skip_retained_history() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(1, 4096, 2, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut history = Vec::new();
    for ordinal in 0u16..256 {
        CURRENT_PUBLICATION_VISITS.with(|visits| visits.set(0));
        CURRENT_DUPLICATE_VISITS.with(|visits| visits.set(0));
        let mut bytes = [0u8; 16];
        bytes[..2].copy_from_slice(&ordinal.to_le_bytes());
        bytes[6] = 0x40;
        bytes[8] = 0x80;
        let player = PlayerId::try_from_bytes(bytes).unwrap();
        let start = LoginStart::new(player, "Ada", 8).unwrap();
        let login =
            admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
        let key = if ordinal % 2 == 0 {
            state.prepare(login, TransportKind::Memory).unwrap()
        } else {
            state.admit(login, TransportKind::Memory).unwrap()
        };
        assert_eq!(
            state.current_sessions.iter().copied().collect::<Vec<_>>(),
            vec![key]
        );
        let packet = ServerPacket::CommandRejected(
            protocol::CommandRejected::new(u64::from(ordinal), 1).unwrap(),
        );
        if ordinal % 2 == 0 {
            assert_eq!(
                state
                    .enqueue_prepared(
                        key,
                        PreparedFrame::encode(&mut ProtocolCodec::new().unwrap(), &packet)
                            .unwrap()
                    )
                    .unwrap(),
                EnqueueOutcome::Closed
            );
        }
        state
            .publish(TickPublication {
                tick: 0,
                events: vec![RoutedEvent::new(
                    EventRecipient::Broadcast,
                    Event::CommandRejected(CommandRejection::new(
                        u64::from(ordinal),
                        RejectReason::InvalidRay,
                    )),
                )],
                control: vec![],
                counters: TickCounters::default(),
            })
            .unwrap();
        assert_eq!(state.sessions[&key].outbox.len(), 1);
        CURRENT_PUBLICATION_VISITS.with(|visits| assert_eq!(visits.get(), 1));
        CURRENT_DUPLICATE_VISITS.with(|visits| assert_eq!(visits.get(), 0));
        for old in &history {
            assert_eq!(state.sessions[old].phase, SessionPhase::Retired);
            assert_eq!(state.sessions[old].outbox.len(), 1);
        }
        state.retire(key, CloseReason::PeerGone).unwrap();
        assert!(state.current_sessions.is_empty());
        assert_eq!(state.occupied, 0);
        history.push(key);
    }
    assert_eq!(state.sessions.len(), 256);
}
#[test]
fn duplicate_player_lookup_uses_only_current_prepared_membership() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 2, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let login = || {
        let start = LoginStart::new(player, "Ada", 8).unwrap();
        admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap()
    };
    for _ in 0..256 {
        let key = state.prepare(login(), TransportKind::Memory).unwrap();
        state.retire(key, CloseReason::PeerGone).unwrap();
    }
    CURRENT_DUPLICATE_VISITS.with(|visits| visits.set(0));
    let key = state.prepare(login(), TransportKind::Memory).unwrap();
    CURRENT_DUPLICATE_VISITS.with(|visits| assert_eq!(visits.get(), 0));
    assert_eq!(
        state.prepare(login(), TransportKind::Memory),
        Err(ServerError::InvalidInput { field: "player_id" })
    );
    CURRENT_DUPLICATE_VISITS.with(|visits| assert_eq!(visits.get(), 1));
    assert_eq!(
        state.current_sessions.iter().copied().collect::<Vec<_>>(),
        vec![key]
    );
    assert_eq!(state.sessions.len(), 257);
}
