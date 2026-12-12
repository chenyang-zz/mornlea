use super::super::contracts::ServerLimits;
use super::commands::admit_command_with;
use super::interaction::route_interaction_with;
use super::*;
use domain::{Command, CommandEnvelopeParts};
use std::cell::RefCell;
thread_local! {
    static CALLS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static FIRST: std::cell::Cell<Result<(),ServerError>> = const { std::cell::Cell::new(Ok(())) };
    static SECOND: std::cell::Cell<Result<(),ServerError>> = const { std::cell::Cell::new(Ok(())) };
}
fn report() -> PhaseReport {
    PhaseReport {
        examined: 1,
        applied: 0,
        carried: 0,
        rejected: 0,
    }
}
fn first(_: &mut TickContext<'_>, _: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    CALLS.with(|c| c.borrow_mut().push(1));
    FIRST.with(|r| r.get().map(|()| report()))
}
fn second(_: &mut TickContext<'_>, _: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    CALLS.with(|c| c.borrow_mut().push(2));
    SECOND.with(|r| r.get().map(|()| report()))
}
fn third(_: &mut TickContext<'_>, _: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    CALLS.with(|c| c.borrow_mut().push(3));
    Ok(report())
}
fn fourth(_: &mut TickContext<'_>, _: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    CALLS.with(|c| c.borrow_mut().push(4));
    Ok(report())
}
fn invalid(_: &mut TickContext<'_>, _: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    Err(ServerError::InvalidInput { field: "gate" })
}
fn reset(result: Result<(), ServerError>) {
    CALLS.with(|c| c.borrow_mut().clear());
    FIRST.with(|r| r.set(result));
    SECOND.with(|r| r.set(Ok(())));
}
fn calls(expected: &[u8]) {
    CALLS.with(|c| assert_eq!(&*c.borrow(), expected));
}
fn fixture() -> (AuthorityState, CommandEnvelope) {
    let mut a = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let id = domain::PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1])
        .unwrap();
    let start = protocol::LoginStart::new(id, "Ada", 8).unwrap();
    let session = a
        .admit(
            protocol::admit_login(
                protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap(),
            )
            .unwrap(),
            super::super::contracts::TransportKind::Memory,
        )
        .unwrap();
    let envelope = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::CloseContainer,
    })
    .unwrap();
    (a, envelope)
}
fn online(players: u8) -> AuthorityState {
    let mut a = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let mut residents = super::super::state::ResidentTickState::default();
    for tag in 1..=players {
        let mut bytes = [0; 16];
        bytes[0] = tag;
        bytes[6] = 0x40;
        bytes[8] = 0x80;
        let save = storage::PlayerSave {
            player_id: storage::PlayerId::from_bytes(bytes),
            revision: 1,
            display_name: "Ada".to_owned(),
            current: storage::PlayerLocation {
                dimension: 0,
                position: [8.5, 65.0, 8.5],
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory: storage::Inventory::default(),
            health: 20,
            hunger: 20,
            saturation_milli: 5_000,
            exhaustion_milli: 0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [storage::ItemStack::default(); 4],
        };
        let session = SessionKey::from_raw(u64::from(tag)).unwrap();
        let seeded = super::super::login_seed::seed_player(session, &save).unwrap();
        assert_eq!(seeded.actor.lifecycle, ActorLifecycle::Active);
        residents.actors.push(seeded.actor);
    }
    a.commit_residents(residents);
    a
}
#[test]
fn projectile_scopes_cover_every_online_player_up_to_the_limit() {
    let mut a = online(MAX_PLAYERS);
    let context = TickContext::for_tick(&mut a, TickBudget::full());
    assert_eq!(
        projectile_scopes(&context).unwrap().len(),
        usize::from(MAX_PLAYERS)
    );
}
#[test]
fn projectile_scopes_refuse_players_beyond_the_limit_instead_of_truncating() {
    let mut a = online(MAX_PLAYERS + 1);
    let context = TickContext::for_tick(&mut a, TickBudget::full());
    assert_eq!(
        projectile_scopes(&context).unwrap_err(),
        ServerError::Capacity {
            resource: Resource::Players,
            limit: usize::from(MAX_PLAYERS),
            observed: usize::from(MAX_PLAYERS) + 1,
        }
    );
}
#[test]
fn invalid_input_reaches_next_gate_and_unowned_admission_defers() {
    let (mut a, envelope) = fixture();
    let mut context = TickContext::for_tick(&mut a, TickBudget::full());
    reset(Err(ServerError::InvalidInput { field: "gate" }));
    assert_eq!(
        route_interaction_with(&mut context, &envelope, [first, second, third]),
        Ok(())
    );
    calls(&[1, 2]);
    reset(Err(ServerError::InvalidInput { field: "gate" }));
    assert_eq!(
        admit_command_with(&mut context, &envelope, [first, second, third, fourth]),
        Ok(())
    );
    calls(&[1, 2, 3, 4]);
    assert_eq!(
        admit_command_with(&mut context, &envelope, [invalid; 4]),
        Ok(())
    );
    let deferred_phase = RulePhase::Interaction;
    assert_eq!(context.deferred(deferred_phase), vec![envelope]);
    assert_eq!(
        route_interaction_with(&mut context, &envelope, [invalid; 3]),
        Ok(())
    );
    assert!(context.events().is_empty());
}
#[test]
fn hard_gate_errors_stop_every_later_admission_and_route() {
    let errors = [
        ServerError::Capacity {
            resource: Resource::Commands,
            limit: 4096,
            observed: 4097,
        },
        ServerError::Internal {
            invariant: "injected gate",
        },
        ServerError::Disconnected,
        ServerError::StaleSession {
            session: SessionKey::from_raw(999_999).unwrap(),
        },
    ];
    let (mut a, envelope) = fixture();
    let mut context = TickContext::for_tick(&mut a, TickBudget::full());
    for error in errors {
        reset(Err(error));
        assert_eq!(
            admit_command_with(&mut context, &envelope, [first, second, third, fourth]),
            Err(error),
            "every hard admission error propagates"
        );
        calls(&[1]);
        reset(Err(error));
        assert_eq!(
            route_interaction_with(&mut context, &envelope, [first, second, third]),
            Err(error),
            "every hard route error propagates"
        );
        calls(&[1]);
    }
}
#[test]
fn routing_ok_owns_once_while_admission_ok_keeps_all_roles() {
    let (mut a, envelope) = fixture();
    let mut context = TickContext::for_tick(&mut a, TickBudget::full());
    reset(Ok(()));
    assert_eq!(
        route_interaction_with(&mut context, &envelope, [first, second, third]),
        Ok(())
    );
    calls(&[1]);
    reset(Ok(()));
    assert_eq!(
        admit_command_with(&mut context, &envelope, [first, second, third, fourth]),
        Ok(())
    );
    calls(&[1, 2, 3, 4]);
    reset(Ok(()));
    let error = ServerError::Disconnected;
    SECOND.with(|r| r.set(Err(error)));
    assert_eq!(
        admit_command_with(&mut context, &envelope, [first, second, third, fourth]),
        Err(error),
        "later hard error stops remaining roles"
    );
    calls(&[1, 2]);
}
