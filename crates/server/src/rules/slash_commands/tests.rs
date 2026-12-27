use super::*;
use crate::core::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, InventoryRecord, RuleEffect, ServerLimits,
    SessionKey, TickBudget, TransportKind,
};
use crate::core::state::{AuthorityState, TickContext};
use domain::{
    ChatBody, ChatIntent, CommandText, Dimension, Event, EventRecipient, LookAngles, MotionState,
    MotionStateParts, PlayerId, SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use storage::{PlayerLocation, PlayerSave};

fn test_authority() -> (AuthorityState, SessionKey) {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let player_id =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let login = LoginStart::new(player_id, "Ada", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(player_id.bytes()),
        revision: 1,
        display_name: "Ada".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 65.0, 0.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    };
    let actor = ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap();
    let mut ctx = TickContext::restage(&mut state, TickBudget::full());
    ctx.stage(RuleEffect::Actor(actor)).unwrap();
    ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
    (state, session)
}

fn send_chat(state: &mut AuthorityState, session: SessionKey, text: &str) {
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

fn speech_events(events: &[domain::RoutedEvent]) -> Vec<(EventRecipient, String)> {
    events
        .iter()
        .filter_map(|event| match event.event() {
            Event::Chat(chat) => match chat.body() {
                ChatBody::Speech { text, .. } => {
                    Some((event.recipient(), text.as_str().to_owned()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn parser_validates_all_slash_commands_and_rejects_invalid_boundaries() {
    assert_eq!(parse_slash_command("/help"), Ok(SlashCommand::Help));
    assert_eq!(
        parse_slash_command("/time set day"),
        Ok(SlashCommand::TimeSet(1_000))
    );
    assert_eq!(
        parse_slash_command("/time set noon"),
        Ok(SlashCommand::TimeSet(6_000))
    );
    assert_eq!(
        parse_slash_command("/time set night"),
        Ok(SlashCommand::TimeSet(13_000))
    );
    assert_eq!(
        parse_slash_command("/time set midnight"),
        Ok(SlashCommand::TimeSet(18_000))
    );
    assert_eq!(
        parse_slash_command("/time set 4200"),
        Ok(SlashCommand::TimeSet(4_200))
    );
    assert_eq!(
        parse_slash_command("/time query"),
        Ok(SlashCommand::TimeQuery)
    );
    assert_eq!(
        parse_slash_command("/weather rain"),
        Ok(SlashCommand::Weather(Weather::Rain))
    );
    assert_eq!(
        parse_slash_command("/difficulty hard"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Hard))
    );
    assert_eq!(
        parse_slash_command("/give bone_meal 16"),
        Ok(SlashCommand::Give(ItemStack {
            item: ITEM_BONE_MEAL,
            count: 16,
            durability: 0,
        }))
    );
    assert_eq!(
        parse_slash_command("/give 10"),
        Ok(SlashCommand::Give(ItemStack {
            item: ITEM_STONE_PICKAXE,
            count: 1,
            durability: 131,
        }))
    );
    assert!(matches!(
        parse_slash_command("/tp 10 70 -5.5"),
        Ok(SlashCommand::Teleport(_))
    ));

    for invalid in [
        "/unknown",
        "/help extra",
        "/time set -1",
        "/weather fog",
        "/difficulty extreme",
        "/give 0 1",
        "/give 66 1",
        "/give nonexistent 1",
        "/give stone 0",
        "/give stone 65",
        "/give stone_pickaxe 2",
        "/tp 0 400 0",
        "/tp nan 64 0",
        "/tp 1 2",
    ] {
        assert!(parse_slash_command(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn slash_commands_mutate_world_inventory_and_teleport_with_reset_flag() {
    let (mut state, session) = test_authority();
    send_chat(&mut state, session, "/help");
    let help_tick = state.advance_tick_full().unwrap();
    let replies = speech_events(&help_tick.events);
    assert_eq!(
        replies,
        vec![(EventRecipient::Session(session.get()), HELP_TEXT.to_owned())]
    );

    send_chat(&mut state, session, "/time set night");
    send_chat(&mut state, session, "/weather thunder");
    send_chat(&mut state, session, "/difficulty hard");
    send_chat(&mut state, session, "/give iron_ingot 12");
    send_chat(&mut state, session, "/tp 12.5 72.0 -8.25");
    let tick = state.advance_tick_full().unwrap();

    let env = state.residents().environment.expect("environment");
    assert_eq!(env.weather, Weather::Thunder);
    assert_eq!(env.difficulty, SurvivalDifficulty::Hard.to_wire());
    assert_eq!(
        display_time(env.world_time - 1, env.day_phase_offset, env.season_offset),
        13_000
    );

    let inv = state.residents().inventories[&ActorKey::Player(session)];
    assert_eq!(
        inv.slots[0],
        ItemStack {
            item: ITEM_IRON_INGOT,
            count: 12,
            durability: 0,
        }
    );

    let player_state = tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert!(player_state.reset(), "/tp must publish reset=true");
    assert_eq!(player_state.motion().position().get(), [12.5, 72.0, -8.25]);
    assert!(
        !state.residents().runtimes[&ActorKey::Player(session)].reset,
        "reset clears after publication"
    );

    send_chat(&mut state, session, "/time query");
    let query_tick = state.advance_tick_full().unwrap();
    let query_replies = speech_events(&query_tick.events);
    assert_eq!(query_replies.len(), 1);
    assert_eq!(query_replies[0].0, EventRecipient::Session(session.get()));
    assert!(query_replies[0].1.starts_with("Time is "));

    // Verify season-aware phase alignment under peak-summer non-12000 day arc.
    let offset = day_phase_offset_for(1_234, 60_000, 13_000);
    let effective = display_time(1_234, offset, 60_000);
    assert!((12_999..=13_001).contains(&effective));
}
