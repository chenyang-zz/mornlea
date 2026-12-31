use super::*;
use domain::{BlockPos, FiniteVec3, HotbarSlot, MiningState, MotionStateParts};
use storage::ItemStack;

fn fixture() -> (SeededPlayer, EnvironmentState) {
    let player =
        PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let seeded = seed_player(
        SessionKey::from_raw(1).unwrap(),
        &canonical_player(player, "Ada").unwrap(),
    )
    .unwrap();
    let environment = EnvironmentState {
        seed: 0,
        next_tick: 1,
        world_time: 72_000,
        day_phase_offset: 7_800,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 5_000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    };
    (seeded, environment)
}

fn login(authority: &mut AuthorityState, tag: u8) -> SessionKey {
    let player =
        PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let start = protocol::LoginStart::new(player, "Ada", 8).unwrap();
    let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    let session = authority
        .admit(
            protocol::admit_login(inbound).unwrap(),
            TransportKind::Memory,
        )
        .unwrap();
    let mut context = TickContext::for_tick(authority, TickBudget::full());
    context.stage_login(seed_player(session, &canonical_player(player, "Ada").unwrap()).unwrap());
    context.stage(RuleEffect::Environment(fixture().1)).unwrap();
    context.commit_carried();
    drop(context);
    session
}

#[test]
fn reconnect_history_never_enters_live_projection_index() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    for _ in 0..32 {
        let session = login(&mut authority, 1);
        assert_eq!(authority.residents.player_slots.len(), 1);
        authority.retire(session, CloseReason::PeerGone).unwrap();
        assert!(authority.residents.player_slots.is_empty());
        assert!(authority.residents.actors.is_empty());
    }
    let current = login(&mut authority, 1);
    assert_eq!(authority.residents.actors.len(), 1);
    assert_eq!(authority.residents.player_slots.len(), 1);
    let events = authority.project_player_updates(5);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].recipient(),
        EventRecipient::Session(current.get())
    );
}

#[test]
fn post_commit_slow_receiver_retirement_still_evicts_the_actor() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    let session = login(&mut authority, 1);
    authority.take_outbox(session, 512, 1_048_576).unwrap();
    let invalid = domain::PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 2,
            move_z: 0,
            jump: false,
        },
        look: domain::LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: domain::HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    for sequence in 1..=4_096 {
        authority
            .accept(
                session,
                protocol::PlayIntent::Sequenced {
                    sequence,
                    command: domain::Command::PlayerInput(invalid),
                },
            )
            .unwrap();
    }
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(authority.sessions[&session].phase, SessionPhase::Retired);
    assert!(!authority.tick_running);
    assert!(authority.tick_failure.is_none());
    assert!(!authority.residents.player_slots.contains_key(&session));
    assert!(
        authority
            .residents
            .actors
            .iter()
            .all(|actor| actor.key != ActorKey::Player(session))
    );
}

#[test]
fn invalid_private_projection_retires_only_its_recipient() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    let broken = login(&mut authority, 1);
    let healthy = login(&mut authority, 2);
    authority.residents.mining.insert(
        ActorKey::Player(broken),
        MiningProgress {
            actor: ActorKey::Player(broken),
            dimension: Dimension::OVERWORLD,
            state: MiningEntry::Cooldown { remaining: 9 },
            last_tick: 5,
        },
    );
    let events = authority.project_player_updates(5);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].recipient(),
        EventRecipient::Session(healthy.get())
    );
    assert_eq!(
        authority.session(broken).unwrap().phase,
        SessionPhase::Retired
    );
    assert_eq!(
        authority.session(healthy).unwrap().phase,
        SessionPhase::Active
    );
    assert!(!authority.residents.player_slots.contains_key(&broken));
}

#[test]
fn final_temperature_matches_source_solstice_and_altitude_anchors() {
    for (time, offset, y, weather, expected) in [
        (72_000, 7_800, 64.0, Weather::Clear, 30),
        (72_000, 7_800, 88.0, Weather::Clear, 0),
        (72_000, 7_800, 88.0, Weather::Rain, -4),
        (72_000, 7_800, 64.0, Weather::Rain, 26),
        (216_000, 4_200, 64.0, Weather::Clear, -8),
        (216_000, 4_200, 319.0, Weather::Thunder, -40),
    ] {
        let (mut seeded, mut environment) = fixture();
        seeded.actor.motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, y, 0.5]).unwrap(),
            velocity: seeded.actor.motion.velocity(),
            on_ground: true,
        });
        environment.world_time = time;
        environment.day_phase_offset = offset;
        environment.weather = weather;
        let state = super::super::player_publication::project(
            9,
            7,
            &seeded.actor,
            Some(&seeded.inventory),
            None,
            None,
            &environment,
            None,
        )
        .unwrap();
        assert_eq!(
            state.world().temperature(),
            expected,
            "time={time} y={y} weather={weather:?}"
        );
    }
}

#[test]
fn final_mining_and_armor_observe_latest_resident_values() {
    let (mut seeded, environment) = fixture();
    seeded.inventory.armor[1] = ItemStack {
        components: None,
        item: 59,
        count: 1,
        durability: 240,
    };
    let ActorBody::Player(body) = &mut seeded.actor.body else {
        unreachable!()
    };
    body.saturation = 0.0;
    let mut progress = MiningProgress {
        actor: seeded.actor.key,
        dimension: seeded.actor.dimension,
        state: MiningEntry::Active {
            target: BlockPos::new(1, 65, 0),
            observed_block: 17,
            tool_slot: HotbarSlot::new(0).unwrap(),
            tool: ItemStack::default(),
            progress: 0.25,
            last_delta: 0.0625,
            harvestable: true,
            ticks: 4,
        },
        last_tick: 9,
    };
    let state = super::super::player_publication::project(
        9,
        7,
        &seeded.actor,
        Some(&seeded.inventory),
        None,
        Some(&progress),
        &environment,
        None,
    )
    .unwrap();
    assert_eq!(state.survival().armor_points(), 6);
    assert!(state.survival().saturation_zero());
    let MiningState::Active(mining) = state.mining() else {
        panic!("unfinished mining must publish")
    };
    assert_eq!(mining.target(), BlockPos::new(1, 65, 0));
    assert_eq!(mining.progress().to_bits(), 0.25_f32.to_bits());
    assert!(mining.harvestable());
    progress.state = MiningEntry::Cooldown { remaining: 9 };
    assert_eq!(
        super::super::player_publication::project(
            9,
            7,
            &seeded.actor,
            None,
            None,
            Some(&progress),
            &environment,
            None,
        ),
        Err(ServerError::InvalidInput {
            field: "mining_publication"
        })
    );
}

#[test]
fn projected_temperature_uses_persisted_chunk_biome_and_dry_rain_immunity() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();
    let snowy_session = login(&mut authority, 1);
    let desert_session = login(&mut authority, 2);

    let biome_chunk = |biome: domain::BiomeId| storage::Chunk {
        sections: vec![
            storage::ContainerSnapshot {
                kind: storage::StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![],
            };
            24
        ],
        biomes: storage::uniform_biome_sections(biome.get()),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    };
    let snowy_key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let desert_key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(1, 0),
    };
    authority.residents.ready.insert(
        snowy_key,
        ReadyChunk::try_new(snowy_key, 1, 1, biome_chunk(domain::BiomeId::SNOWY_PLAINS)).unwrap(),
    );
    authority.residents.ready.insert(
        desert_key,
        ReadyChunk::try_new(desert_key, 1, 1, biome_chunk(domain::BiomeId::DESERT)).unwrap(),
    );
    for (session, x) in [(snowy_session, 0.5), (desert_session, 16.5)] {
        let slot = authority.residents.player_slots[&session];
        authority.residents.actors[slot].motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([x, 64.0, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        });
    }
    let env = authority.residents.environment.as_mut().unwrap();
    env.world_time = 6_000;
    env.day_phase_offset = 0;
    env.season_offset = 282_000;
    env.weather = Weather::Rain;

    let events = authority.project_player_updates(10);
    assert_eq!(events.len(), 2);
    let temp_for = |session: SessionKey| {
        events
            .iter()
            .find(|event| event.recipient() == EventRecipient::Session(session.get()))
            .and_then(|event| match event.event() {
                domain::Event::PlayerState(state) => Some(state.world().temperature()),
                _ => None,
            })
            .expect("player state event")
    };
    assert_eq!(temp_for(snowy_session), -11);
    assert_eq!(temp_for(desert_session), 27);
}
