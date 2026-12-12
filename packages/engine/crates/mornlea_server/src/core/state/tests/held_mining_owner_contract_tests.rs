use super::*;
use protocol::{LoginStart, admit_login};

#[test]
fn held_mining_contract_retained_zero_quota_and_missing_owner() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(1, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut bytes = [0u8; 16];
    bytes[0] = 1;
    bytes[6] = 64;
    bytes[8] = 128;
    let start = LoginStart::new(PlayerId::try_from_bytes(bytes).unwrap(), "Ada", 8).unwrap();
    let login =
        admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap();
    let session = authority.admit(login, TransportKind::Memory).unwrap();
    assert_eq!(authority.sessions[&session].last_input_sequence, 0);
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    let hard = ServerError::Internal {
        invariant: "held mining rejection owner",
    };
    assert_eq!(
        context.record_held_mining_rejection(session, RejectReason::DropCapacity),
        Err(hard)
    );
    context.begin_command_rejections(0).unwrap();
    context
        .record_held_mining_rejection(session, RejectReason::DropCapacity)
        .unwrap();
    assert_eq!(
        context.record_held_mining_rejection(session, RejectReason::DropCapacity),
        Err(ServerError::Capacity {
            resource: Resource::Players,
            limit: 1,
            observed: 2
        })
    );
    assert_eq!(
        context.take_command_rejections().unwrap(),
        vec![RoutedEvent::new(
            EventRecipient::Session(session.get()),
            domain::Event::CommandRejected(domain::CommandRejection::new(
                0,
                RejectReason::DropCapacity
            ))
        )]
    );
    assert_eq!(
        context.record_held_mining_rejection(session, RejectReason::DropCapacity),
        Err(hard)
    );
}
