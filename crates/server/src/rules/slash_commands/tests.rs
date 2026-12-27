use super::*;
use crate::core::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, ChunkKey, InventoryRecord, RuleEffect,
    ServerLimits, SessionKey, TickBudget, TransportKind,
};
use crate::core::state::{AuthorityState, TickContext};
use crate::core::world::ReadyChunk;
use domain::{
    BlockPos, ChatBody, ChatIntent, ChunkPos, CommandText, Dimension, Event, EventRecipient,
    LookAngles, MotionState, MotionStateParts, PlayerId, SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use storage::{PlayerLocation, PlayerSave};

fn player_id(tag: u8) -> PlayerId {
    PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]).unwrap()
}

fn admit_player_with_health(
    state: &mut AuthorityState,
    tag: u8,
    name: &str,
    health: u8,
) -> (SessionKey, PlayerId) {
    let id = player_id(tag);
    let login = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(id.bytes()),
        revision: 1,
        display_name: name.to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 65.0, 0.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: f32::from(health),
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
            health,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap();
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.stage(RuleEffect::Actor(actor)).unwrap();
    ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
    (session, id)
}

fn flat_chunk_with_blocks(blocks: &[(BlockPos, u16)]) -> storage::Chunk {
    let mut section_cells = [[0u16; 4096]; 24];
    for x in 0..16 {
        for z in 0..16 {
            section_cells[4][z * 16 + x] = domain::blocks::STONE;
        }
    }
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) / 16) as usize;
        let ly = ((pos.y() + 64) % 16) as usize;
        let lx = pos.x().rem_euclid(16) as usize;
        let lz = pos.z().rem_euclid(16) as usize;
        section_cells[sec][ly * 256 + lz * 16 + lx] = block;
    }
    let sections = section_cells
        .iter()
        .map(|cells| {
            if cells.iter().all(|&b| b == cells[0]) {
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Single,
                    bits: 0,
                    single: cells[0],
                    palette: Vec::new(),
                    packed: Vec::new(),
                }
            } else {
                let mut packed = vec![0u64; 1024];
                for (i, &block) in cells.iter().enumerate() {
                    packed[i / 4] |= u64::from(block) << ((i % 4) * 15);
                }
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
    storage::Chunk {
        sections,
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn preload_chunk(state: &mut AuthorityState, pos: ChunkPos, blocks: &[(BlockPos, u16)]) {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos,
    };
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key, 1, 1, flat_chunk_with_blocks(blocks)).unwrap(),
    );
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn test_authority() -> (AuthorityState, SessionKey) {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let (session, _) = admit_player_with_health(&mut state, 1, "Ada", 20);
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
        parse_slash_command("/difficulty"),
        Ok(SlashCommand::DifficultyQuery)
    );
    assert_eq!(
        parse_slash_command("/DIFFICULTY"),
        Ok(SlashCommand::DifficultyQuery)
    );
    assert_eq!(
        parse_slash_command("/difficulty peaceful"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Peaceful))
    );
    assert_eq!(
        parse_slash_command("/difficulty easy"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Easy))
    );
    assert_eq!(
        parse_slash_command("/difficulty EASY"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Easy))
    );
    assert_eq!(
        parse_slash_command("/difficulty normal"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Normal))
    );
    assert_eq!(
        parse_slash_command("/difficulty hard"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Hard))
    );
    assert_eq!(
        parse_slash_command("/difficulty extreme"),
        Err("Usage: /difficulty [peaceful|easy|normal|hard]")
    );
    assert_eq!(
        parse_slash_command("/difficulty easy extra"),
        Err("Usage: /difficulty [peaceful|easy|normal|hard]")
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
        "/difficulty easy extra",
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
    preload_chunk(&mut state, ChunkPos::new(0, -1), &[]);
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

    let offset = day_phase_offset_for(1_234, 60_000, 13_000);
    let effective = display_time(1_234, offset, 60_000);
    assert!((12_999..=13_001).contains(&effective));
}

#[test]
fn non_operator_can_query_and_help_but_mutating_commands_are_denied() {
    let (mut state, first) = test_authority();
    let (second, second_id) = admit_player_with_health(&mut state, 2, "Bob", 20);
    preload_chunk(&mut state, ChunkPos::new(0, 0), &[]);
    assert!(state.is_operator(player_id(1)));
    assert!(!state.is_operator(second_id));

    send_chat(&mut state, second, "/help");
    send_chat(&mut state, second, "/time query");
    for denied in [
        "/time set night",
        "/weather rain",
        "/difficulty hard",
        "/give stone 4",
        "/tp 4.5 65.0 4.5",
    ] {
        send_chat(&mut state, second, denied);
    }
    let tick = state.advance_tick_full().unwrap();
    let replies = speech_events(&tick.events);
    assert_eq!(replies.len(), 7);
    assert!(
        replies
            .iter()
            .all(|(recipient, _)| *recipient == EventRecipient::Session(second.get())),
        "non-operator responses stay sender-only"
    );
    assert_eq!(replies[0].1, HELP_TEXT);
    assert!(replies[1].1.starts_with("Time is "));
    for (_, text) in &replies[2..] {
        assert_eq!(text, "Permission denied: operator privileges required.");
    }
    let env = state.residents().environment.expect("environment");
    assert_eq!(env.weather, Weather::Clear);
    assert_eq!(env.difficulty, SurvivalDifficulty::Normal.to_wire());
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(second)].slots[0],
        ItemStack::default()
    );
    let bob_pos = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(second))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(bob_pos, [0.5, 65.0, 0.5]);

    state.set_operator(second_id, true);
    state.set_operator(player_id(1), false);
    assert!(state.is_operator(second_id));
    assert!(!state.is_operator(player_id(1)));

    send_chat(&mut state, first, "/weather rain");
    send_chat(&mut state, second, "/weather rain");
    let promoted = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&promoted.events),
        vec![
            (
                EventRecipient::Session(first.get()),
                "Permission denied: operator privileges required.".to_owned(),
            ),
            (EventRecipient::Broadcast, "Weather set to rain.".to_owned()),
        ]
    );
}

#[test]
fn failed_prepared_login_does_not_consume_first_operator_assignment() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();

    let login = |tag: u8, name: &str| {
        let id = player_id(tag);
        let start = protocol::LoginStart::new(id, name, 8).unwrap();
        let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
        (id, protocol::admit_login(inbound).unwrap())
    };

    let (failed_id, failed_login) = login(1, "FailedFirst");
    let failed_session = state.prepare(failed_login, TransportKind::Memory).unwrap();
    assert!(!state.is_operator(failed_id));
    state
        .retire(failed_session, crate::contracts::CloseReason::PeerGone)
        .unwrap();
    assert!(!state.is_operator(failed_id));

    let (first_active_id, first_active_login) = login(2, "FirstActive");
    let first_active_session = state
        .prepare(first_active_login, TransportKind::Memory)
        .unwrap();
    assert!(!state.is_operator(first_active_id));
    state.install(first_active_session, None).unwrap();
    assert!(!state.is_operator(first_active_id));
    state.activate(first_active_session).unwrap();
    assert!(state.is_operator(first_active_id));

    let (second_active_id, second_active_login) = login(3, "SecondActive");
    let second_active_session = state
        .prepare(second_active_login, TransportKind::Memory)
        .unwrap();
    state.install(second_active_session, None).unwrap();
    state.activate(second_active_session).unwrap();
    assert!(!state.is_operator(second_active_id));
}

#[test]
fn dead_player_cannot_use_give_or_teleport() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let (session, _) = admit_player_with_health(&mut state, 1, "Ada", 0);
    preload_chunk(&mut state, ChunkPos::new(0, 0), &[]);

    send_chat(&mut state, session, "/give stone 8");
    send_chat(&mut state, session, "/tp 4.5 65.0 4.5");
    let tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&tick.events),
        vec![
            (
                EventRecipient::Session(session.get()),
                "Cannot use this command while dead.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Cannot use this command while dead.".to_owned(),
            ),
        ]
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[0],
        ItemStack::default()
    );
    let pos = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(pos, [0.5, 65.0, 0.5]);
}

#[test]
fn safe_teleport_rejects_unloaded_and_obstructed_targets_and_wakes_sleepers() {
    let (mut state, session) = test_authority();
    let (_awake, _) = admit_player_with_health(&mut state, 2, "Bob", 20);
    preload_chunk(
        &mut state,
        ChunkPos::new(0, 0),
        &[(BlockPos::new(5, 66, 5), domain::blocks::STONE)],
    );
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.set_sleeping(vec![session]);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    send_chat(&mut state, session, "/tp 64.5 65.0 64.5");
    send_chat(&mut state, session, "/tp 5.5 65.0 5.5");
    let refused = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&refused.events),
        vec![
            (
                EventRecipient::Session(session.get()),
                "Target chunk is not loaded.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Target position is obstructed.".to_owned(),
            ),
        ]
    );
    assert!(
        state.residents().sleeping.contains(&session),
        "refused teleport keeps sleeping state"
    );
    let pos_after_refusal = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(pos_after_refusal, [0.5, 65.0, 0.5]);

    send_chat(&mut state, session, "/tp 8.5 65.0 8.5");
    let accepted = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&accepted.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Teleported to 8.5 65.0 8.5.".to_owned(),
        )]
    );
    assert!(
        !state.residents().sleeping.contains(&session),
        "successful teleport wakes sleeping player"
    );
    let player_state = accepted
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert!(player_state.reset());
    assert_eq!(player_state.motion().position().get(), [8.5, 65.0, 8.5]);
}

#[test]
fn difficulty_query_and_easy_update_enforce_permissions_and_persist() {
    let (mut state, operator) = test_authority();
    let (guest, _) = admit_player_with_health(&mut state, 2, "Bob", 20);

    send_chat(&mut state, guest, "/difficulty");
    send_chat(&mut state, operator, "/difficulty");
    send_chat(&mut state, guest, "/difficulty easy");
    let initial_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&initial_tick.events),
        vec![
            (
                EventRecipient::Session(guest.get()),
                "Difficulty is normal.".to_owned(),
            ),
            (
                EventRecipient::Session(operator.get()),
                "Difficulty is normal.".to_owned(),
            ),
            (
                EventRecipient::Session(guest.get()),
                "Permission denied: operator privileges required.".to_owned(),
            ),
        ]
    );
    assert_eq!(
        state
            .residents()
            .environment
            .expect("environment")
            .difficulty,
        SurvivalDifficulty::Normal.to_wire()
    );

    send_chat(&mut state, operator, "/difficulty easy");
    let update_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&update_tick.events),
        vec![(
            EventRecipient::Broadcast,
            "Difficulty set to easy.".to_owned(),
        )]
    );
    assert_eq!(
        state
            .residents()
            .environment
            .expect("environment")
            .difficulty,
        SurvivalDifficulty::Easy.to_wire()
    );
    match state.metadata_snapshot().value {
        crate::contracts::SaveValue::Metadata(metadata) => {
            assert_eq!(metadata.difficulty, SurvivalDifficulty::Easy.to_wire());
        }
        other => panic!("expected metadata snapshot, got {other:?}"),
    }

    send_chat(&mut state, guest, "/difficulty");
    send_chat(&mut state, operator, "/difficulty");
    let query_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&query_tick.events),
        vec![
            (
                EventRecipient::Session(guest.get()),
                "Difficulty is easy.".to_owned(),
            ),
            (
                EventRecipient::Session(operator.get()),
                "Difficulty is easy.".to_owned(),
            ),
        ]
    );
}
