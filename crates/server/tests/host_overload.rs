use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use domain::{ChatBody, ChatIntent, CommandText, Event, EventRecipient, RoutedEvent};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{ServerLimits, SessionKey, TransportKind};
use server::runtime::host_tick::{HostClock, HostTickScheduler, ManualClock, TICK_PERIOD};
use server::runtime::serve::run_paced_loop;
use server::state::AuthorityState;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn admit(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let login = LoginStart::new(domain::PlayerId::try_from_bytes(bytes).unwrap(), name, 8).unwrap();
    state
        .admit(
            admit_login(LoginStart::decode_inbound(&login.encode().unwrap()).unwrap()).unwrap(),
            TransportKind::Memory,
        )
        .unwrap()
}

fn submit_chat(state: &mut AuthorityState, session: SessionKey, text: &str) {
    state
        .submit(
            session,
            PlayIntent::Chat(
                ChatIntent::try_new(CommandText::try_from_canonical(text.to_owned()).unwrap())
                    .unwrap(),
            ),
        )
        .unwrap();
}

fn unknown_chat_names(events: &[RoutedEvent], session: SessionKey) -> Vec<String> {
    events
        .iter()
        .filter(|event| event.recipient() == EventRecipient::Session(session.get()))
        .filter_map(|event| match event.event() {
            Event::Chat(chat) => match chat.body() {
                ChatBody::UnknownCompanion { name } => Some(name.as_str().to_owned()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn real_paced_loop_and_authority_stay_at_twenty_ticks_per_second() {
    let mut state = authority();
    let start_tick = state.next_tick();
    let start_world_time = state.settled_read().unwrap().world_time();
    let scheduler = HostTickScheduler::new(ManualClock::new(Instant::now()));
    let elapsed_ms = Cell::new(0u16);
    let ticks = Cell::new(0u8);

    let metrics = run_paced_loop(
        scheduler,
        |scheduler| {
            if elapsed_ms.get() == 1000 {
                return true;
            }
            scheduler.clock_mut().advance(Duration::from_millis(1));
            elapsed_ms.set(elapsed_ms.get() + 1);
            false
        },
        || {
            state.advance_tick_full().unwrap();
            ticks.set(ticks.get() + 1);
        },
        None,
    );

    assert_eq!(ticks.get(), 20);
    assert_eq!(metrics.dropped_ticks, 0);
    assert_eq!(state.next_tick(), start_tick + 20);
    assert_eq!(
        state.settled_read().unwrap().world_time(),
        start_world_time + 20
    );
}

#[test]
fn dropped_ticks_keep_ordered_session_actions_and_never_catch_up_later() {
    let mut state = authority();
    let first = admit(&mut state, 1, "Ada");
    let second = admit(&mut state, 2, "Bea");
    let start_tick = state.next_tick();
    let start_world_time = state.settled_read().unwrap().world_time();
    let state = RefCell::new(state);
    let scheduler = HostTickScheduler::new(ManualClock::new(Instant::now()));
    let phase = Cell::new(0u8);
    let mut executed_at = Vec::new();
    let origin = scheduler.clock().now();
    let elapsed = Cell::new(Duration::ZERO);
    let outcomes = RefCell::new(Vec::new());

    let metrics = run_paced_loop(
        scheduler,
        |scheduler| {
            match phase.get() {
                0 => scheduler.clock_mut().advance(TICK_PERIOD),
                1 => {
                    let mut state = state.borrow_mut();
                    submit_chat(&mut state, first, "@zulu dig");
                    submit_chat(&mut state, second, "@delta dig");
                    submit_chat(&mut state, first, "@alpha dig");
                    submit_chat(&mut state, second, "@echo dig");
                    scheduler.clock_mut().advance(TICK_PERIOD * 5);
                }
                2 => {}
                3 => scheduler
                    .clock_mut()
                    .advance(TICK_PERIOD - Duration::from_millis(1)),
                4 => scheduler.clock_mut().advance(Duration::from_millis(1)),
                5 => return true,
                _ => unreachable!(),
            }
            elapsed.set(scheduler.clock().now().duration_since(origin));
            phase.set(phase.get() + 1);
            false
        },
        || {
            let mut state = state.borrow_mut();
            let publication = state.advance_tick_full().unwrap();
            executed_at.push(elapsed.get());
            outcomes.borrow_mut().push((
                unknown_chat_names(&publication.events, first),
                unknown_chat_names(&publication.events, second),
            ));
        },
        None,
    );

    assert_eq!(metrics.dropped_ticks, 3);

    assert_eq!(
        executed_at,
        [
            TICK_PERIOD,
            TICK_PERIOD * 6,
            TICK_PERIOD * 6,
            TICK_PERIOD * 7
        ]
    );
    assert_eq!(
        state.borrow().next_tick(),
        start_tick + 4,
        "only the four executed host ticks advance the authority"
    );
    assert_eq!(
        state.borrow().settled_read().unwrap().world_time(),
        start_world_time + 4,
        "dropped wall-clock ticks do not advance world time"
    );
    assert_eq!(
        outcomes.borrow().as_slice(),
        &[
            (vec![], vec![]),
            (
                vec!["zulu".to_owned(), "alpha".to_owned()],
                vec!["delta".to_owned(), "echo".to_owned()]
            ),
            (vec![], vec![]),
            (vec![], vec![]),
        ],
        "the first executed tick after overload drains every queued one-shot in each session's order"
    );
}
