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
        PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1])
            .unwrap();
    let start = protocol::LoginStart::new(player, "Ada", 8).unwrap();
    let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    let session = authority
        .admit(
            protocol::admit_login(inbound).unwrap(),
            TransportKind::Memory,
        )
        .unwrap();
    let mut context = TickContext::for_tick(authority, TickBudget::full());
    context
        .stage_login(seed_player(session, &canonical_player(player, "Ada").unwrap()).unwrap());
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
    // Reconnect history never accumulates resident actors.
    assert_eq!(authority.residents.actors.len(), 1);
    assert_eq!(authority.residents.player_slots.len(), 1);
    let events = authority.project_player_updates(5);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].recipient(),
        EventRecipient::Session(current.get())
    );
}

/// The slow-receiver retirement runs after the reduced tick returns its
/// resident loan, so the between-ticks guard admits it and the player's
/// actor leaves the roster in that same `advance_tick`.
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
            target: BlockPos::new(1, 65, 0),
            observed_block: 17,
            tool_slot: HotbarSlot::new(0).unwrap(),
            tool: ItemStack::default(),
            elapsed: 4,
            required: u32::MAX,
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
        item: 59,
        count: 1,
        durability: 240,
    };
    let ActorBody::Player(body) = &mut seeded.actor.body else {
        unreachable!()
    };
    body.saturation_milli = 0;
    let mut progress = MiningProgress {
        actor: seeded.actor.key,
        dimension: seeded.actor.dimension,
        target: BlockPos::new(1, 65, 0),
        observed_block: 17,
        tool_slot: HotbarSlot::new(0).unwrap(),
        tool: ItemStack::default(),
        elapsed: 4,
        required: 15,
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
    )
    .unwrap();
    assert_eq!(state.survival().armor_points(), 6);
    assert!(state.survival().saturation_zero());
    let MiningState::Active(mining) = state.mining() else {
        panic!("unfinished mining must publish")
    };
    assert_eq!(mining.target(), progress.target);
    assert_eq!(mining.progress(), 4);
    assert_eq!(mining.required(), 15);
    assert!(mining.harvestable());
    progress.required = u32::MAX;
    assert_eq!(
        super::super::player_publication::project(
            9,
            7,
            &seeded.actor,
            None,
            None,
            Some(&progress),
            &environment
        ),
        Err(ServerError::InvalidInput {
            field: "mining_publication"
        })
    );
}
