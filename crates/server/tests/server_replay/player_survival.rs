use domain::survival::{INITIAL_SATURATION, MAX_AIR_SUPPLY, MAX_HEALTH, MAX_HUNGER};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, HeldActions, HotbarSlot, LookAngles, MotionState,
    MotionStateParts, Movement, PlayerControl, PlayerControlParts, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    BowProgress, ChunkKey, EatingProgress, EnvironmentState, FixtureState, InventoryRecord,
    PhaseReport, RuleCall, RuleEffect, RulePhase, RuleTunables, ServerError, ServerLimits,
    SessionKey, SleepState, TickBudget, TransportKind, WorkState,
};
use server::rules::player_survival::{
    self as provider, DROWN_DAMAGE, EXHAUSTION_THRESHOLD, MELEE_EXHAUSTION, SPRINT_JUMP_EXHAUSTION,
    calculate_fall_damage,
};
use server::state::{ActionKind, AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

const WATER: u16 = 27;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority")
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn harness_context(authority: &mut AuthorityState) -> TickContext<'_> {
    TickContext::restage_full(authority)
}

fn environment_with(difficulty: u8) -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 100,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 100,
        difficulty,
        tunables: RuleTunables::source_defaults(),
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    BlockObservation::try_new(key, 1, 1, pos, block).expect("obs")
}

fn player_body(position: [f32; 3]) -> PlayerSave {
    PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Ada".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position,
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: MAX_HEALTH,
        hunger: MAX_HUNGER,
        saturation: INITIAL_SATURATION,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: std::array::from_fn(|_| ItemStack::default()),
    }
}

fn player_actor(
    session: SessionKey,
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
    health: f32,
    air_supply: i16,
    hunger: u8,
) -> ActorRecord {
    let mut body = player_body(position);
    body.health = health;
    body.hunger = hunger;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new(velocity).expect("velocity"),
            on_ground,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            oxygen: air_supply.clamp(0, MAX_AIR_SUPPLY) as u16,
            hunger,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Player(body),
    )
    .expect("player actor")
}

struct StageRuntimeRequest {
    actor: ActorKey,
    air_supply: i16,
    fall_distance: f32,
    exhaustion: f32,
    saturation: f32,
    food_timer: u16,
    peaceful_tick: u8,
    eating: Option<EatingProgress>,
    controls: Option<PlayerControl>,
}

fn stage_runtime(context: &mut TickContext<'_>, request: StageRuntimeRequest) {
    let StageRuntimeRequest {
        actor,
        air_supply,
        fall_distance,
        exhaustion,
        saturation,
        food_timer,
        peaceful_tick,
        eating,
        controls,
    } = request;
    context
        .stage(RuleEffect::Runtime(ActorRuntime {
            drag: None,
            key: actor,
            controls,
            locomotion: domain::LocomotionState::default(),
            has_view: false,
            reset: false,
            combat: Default::default(),
            hurt_cooldown: 0,
            burn_cooldown: 0,
            air_supply,
            fall_distance,
            exhaustion,
            saturation,
            food_timer,
            peaceful_tick,
            freeze_ticks: 0,
            eating,
            bow: None,
            path: None,
            aux: ActorAux::Player {
                respawn: None,
                workbench: None,
            },
            item_cooldowns: Default::default(),
        }))
        .expect("runtime");
}

fn action_control(
    move_x: i8,
    move_z: i8,
    jump: bool,
    sprinting: bool,
    sneaking: bool,
) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x,
            move_z,
            jump,
        },
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting,
            sneaking,
        },
    })
}

fn call(phase: RulePhase, actor: ActorKey) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: Some(actor),
        command: None,
        internal: None,
    }
}

fn world_record() -> WorldState {
    WorldState::try_new(WorldStateParts {
        world_time_ticks: 0,
        day_phase_offset: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 20,
    })
    .expect("world")
}

fn fixture_state(actor: ActorRecord) -> FixtureState {
    FixtureState {
        runtime: Vec::new(),
        actors: vec![actor],
        chunks: Vec::new(),
        inventories: Vec::new(),
        containers: Vec::new(),
        work: WorkState::default(),
        sleep: SleepState {
            beds: Vec::new(),
            day_phase_offset: 0,
            pending_offset: None,
        },
        projectiles: Vec::new(),
        drops: Vec::new(),
        world: world_record(),
    }
}

fn player_health(context: &TickContext<'_>, actor: ActorKey) -> f32 {
    let record = context.read().actor(actor).expect("actor");
    match &record.body {
        ActorBody::Player(save) => save.health,
        _ => unreachable!(),
    }
}

#[test]
fn drowning_steps_to_minus_twenty_and_refills_by_four() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let mut context = harness_context(&mut state);
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            false,
            20.0,
            -19,
            20,
        )))
        .unwrap();
    context.preload_block(observation(BlockPos::new(0, 11, 0), WATER));
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: -19,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 5.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );

    provider::run(&mut context, call(RulePhase::PlayerPrePhysicsOxygen, actor)).unwrap();
    assert_eq!(player_health(&context, actor), 20.0 - DROWN_DAMAGE);
    assert_eq!(context.read().runtime(actor).unwrap().air_supply, 0);
    assert!(context.events().is_empty());

    context.preload_block(observation(BlockPos::new(0, 11, 0), 0));
    provider::run(&mut context, call(RulePhase::PlayerPrePhysicsOxygen, actor)).unwrap();
    assert_eq!(context.read().runtime(actor).unwrap().air_supply, 4);
}

#[test]
fn fast_and_slow_regen_and_difficulty_starvation_match_horizon() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);

    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            true,
            10.0,
            300,
            20,
        )))
        .unwrap();
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 6.0,
            food_timer: 9,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );
    provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
    assert_eq!(player_health(&context, actor), 11.0);
    assert_eq!(context.read().runtime(actor).unwrap().exhaustion, 6.0);
    assert_eq!(context.read().runtime(actor).unwrap().food_timer, 0);
    drop(context);

    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            true,
            10.0,
            300,
            18,
        )))
        .unwrap();
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 0.0,
            food_timer: 79,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );
    provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
    assert_eq!(player_health(&context, actor), 11.0);
    assert_eq!(context.read().runtime(actor).unwrap().exhaustion, 6.0);
    drop(context);

    for (diff, health, want_health) in [
        (1, 20.0, 20.0),
        (3, 10.0, 10.0),
        (0, 1.0, 1.0),
        (2, 1.0, 0.0),
    ] {
        let mut context = harness_context(&mut state);
        context
            .stage(RuleEffect::Environment(environment_with(diff)))
            .unwrap();
        context
            .stage(RuleEffect::Actor(player_actor(
                session,
                [0.5, 10.0, 0.5],
                [0.0; 3],
                true,
                health,
                300,
                0,
            )))
            .unwrap();
        stage_runtime(
            &mut context,
            StageRuntimeRequest {
                actor,
                air_supply: 300,
                fall_distance: 0.0,
                exhaustion: 0.0,
                saturation: 0.0,
                food_timer: 79,
                peaceful_tick: 1,
                eating: None,
                controls: None,
            },
        );
        provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
        assert_eq!(player_health(&context, actor), want_health, "diff {diff}");
    }
}

#[test]
fn peaceful_passive_recovery_heals_every_twenty_and_feeds_every_ten() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment_with(1)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            true,
            10.0,
            300,
            10,
        )))
        .unwrap();
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 0.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );

    for _ in 0..10 {
        provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
    }
    assert_eq!(player_health(&context, actor), 10.0);
    assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 11);

    for _ in 0..10 {
        provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
    }
    assert_eq!(player_health(&context, actor), 11.0);
    assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 12);
}

#[test]
fn fall_distance_accumulates_resets_in_water_and_deals_horizon_damage() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let initial = fixture_state(player_actor(
        session,
        [0.5, 12.0, 0.5],
        [0.0; 3],
        false,
        20.0,
        300,
        20,
    ));
    let mut context = TickContext::from_fixture(&mut state, &initial, TickBudget::full());
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            true,
            20.0,
            300,
            20,
        )))
        .unwrap();
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 3.0,
            exhaustion: 0.0,
            saturation: 5.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );
    provider::run(&mut context, call(RulePhase::PlayerPostPhysics, actor)).unwrap();
    assert_eq!(
        player_health(&context, actor),
        20.0 - calculate_fall_damage(5.0)
    );
    assert_eq!(context.read().runtime(actor).unwrap().fall_distance, 0.0);
    assert!(
        !context
            .events()
            .iter()
            .any(|event| matches!(event.event(), domain::Event::CombatHit(_)))
    );
    drop(context);

    let initial = fixture_state(player_actor(
        session,
        [0.5, 12.0, 0.5],
        [0.0; 3],
        false,
        20.0,
        300,
        20,
    ));
    let mut context = TickContext::from_fixture(&mut state, &initial, TickBudget::full());
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            true,
            20.0,
            300,
            20,
        )))
        .unwrap();
    context.preload_block(observation(BlockPos::new(0, 10, 0), WATER));
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 6.0,
            exhaustion: 0.0,
            saturation: 5.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );
    provider::run(&mut context, call(RulePhase::PlayerPostPhysics, actor)).unwrap();
    assert_eq!(player_health(&context, actor), 20.0);
    assert_eq!(context.read().runtime(actor).unwrap().fall_distance, 0.0);
}

#[test]
fn damage_interrupts_bow_without_inventory_or_projectile_effects() {
    for (name, phase, hunger, air, fall, damage) in [
        (
            "starvation",
            RulePhase::PlayerRegenStarvation,
            0,
            300,
            0.0,
            true,
        ),
        (
            "drowning",
            RulePhase::PlayerPrePhysicsOxygen,
            20,
            -19,
            0.0,
            true,
        ),
        ("fall", RulePhase::PlayerPostPhysics, 20, 300, 4.0, true),
        (
            "safe fall",
            RulePhase::PlayerPostPhysics,
            20,
            300,
            3.0,
            false,
        ),
    ] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let actor = ActorKey::Player(session);
        let mut context = harness_context(&mut state);
        context
            .stage(RuleEffect::Environment(environment_with(0)))
            .unwrap();
        context
            .stage(RuleEffect::Actor(player_actor(
                session,
                [0.5, 10.0, 0.5],
                [0.0; 3],
                true,
                20.0,
                air,
                hunger,
            )))
            .unwrap();
        stage_runtime(
            &mut context,
            StageRuntimeRequest {
                actor,
                air_supply: air,
                fall_distance: fall,
                exhaustion: 0.0,
                saturation: 0.0,
                food_timer: 79,
                peaceful_tick: 0,
                eating: None,
                controls: None,
            },
        );
        let bow = Some(BowProgress {
            slot: HotbarSlot::new(0).unwrap(),
            ticks: 15,
        });
        let mut runtime = context.read().runtime(actor).unwrap().clone();
        runtime.bow = bow;
        context.stage(RuleEffect::Runtime(runtime)).unwrap();
        if name == "drowning" {
            context.preload_block(observation(BlockPos::new(0, 11, 0), WATER));
        }
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: 62,
            count: 1,
            durability: 100,
            components: None,
        };
        context.preload_inventory(actor, inv.clone());
        let projectiles = context.resident_snapshot().projectiles;

        provider::run(&mut context, call(phase, actor)).unwrap();
        assert_eq!(
            context.read().runtime(actor).unwrap().bow,
            if damage { None } else { bow },
            "{name}"
        );
        assert_eq!(context.read().inventory(actor), Some(&inv), "{name}");
        assert_eq!(
            context.resident_snapshot().projectiles,
            projectiles,
            "{name}"
        );
    }
}

#[test]
fn survival_fluid_minimum_refuses_without_effect_and_keeps_charges() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let initial = fixture_state(player_actor(
        session,
        [i32::MIN as f32, 10.0, 0.5],
        [0.0; 3],
        false,
        20.0,
        300,
        20,
    ));
    let mut context = TickContext::from_fixture(&mut state, &initial, TickBudget::full());
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            false,
            20.0,
            300,
            20,
        )))
        .unwrap();
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 5.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: None,
        },
    );
    context.note_charge(actor, ActionKind::Melee).unwrap();
    assert_eq!(
        provider::run(&mut context, call(RulePhase::PlayerPostPhysics, actor)),
        Err(ServerError::InvalidInput { field: "actor" })
    );
    assert_eq!(context.take_charges(), vec![(actor, ActionKind::Melee)]);
}

#[test]
fn oxygen_preserves_raw_sprint_intent_and_sibling_runtime() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.0, 0.5],
            [0.0; 3],
            false,
            20.0,
            211,
            5,
        )))
        .unwrap();
    let raw = action_control(0, 1, false, true, false);
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 211,
            fall_distance: 12.0,
            exhaustion: 1.25,
            saturation: 8.5,
            food_timer: 71,
            peaceful_tick: 11,
            eating: Some(EatingProgress {
                slot: HotbarSlot::new(2).unwrap(),
                item: 36,
                ticks: 11,
            }),
            controls: Some(raw),
        },
    );
    let mut before = context.read().runtime(actor).unwrap().clone();
    before.bow = Some(BowProgress {
        slot: HotbarSlot::new(3).unwrap(),
        ticks: 15,
    });
    context.stage(RuleEffect::Runtime(before.clone())).unwrap();
    provider::run(&mut context, call(RulePhase::PlayerPrePhysicsOxygen, actor)).unwrap();
    assert_eq!(
        context.read().runtime(actor),
        Some(&ActorRuntime {
            air_supply: 215,
            ..before
        })
    );
}

#[test]
fn melee_and_jump_exhaustion_accumulate_before_regen_drain() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let initial = fixture_state(player_actor(
        session,
        [0.5, 10.0, 0.5],
        [0.0; 3],
        true,
        20.0,
        300,
        6,
    ));
    let mut context = TickContext::from_fixture(&mut state, &initial, TickBudget::full());
    context
        .stage(RuleEffect::Environment(environment_with(0)))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 10.5, 0.5],
            [0.0; 3],
            false,
            20.0,
            300,
            6,
        )))
        .unwrap();
    let raw = action_control(0, 1, true, true, false);
    stage_runtime(
        &mut context,
        StageRuntimeRequest {
            actor,
            air_supply: 300,
            fall_distance: 0.0,
            exhaustion: 3.97,
            saturation: 0.0,
            food_timer: 0,
            peaceful_tick: 0,
            eating: None,
            controls: Some(raw),
        },
    );
    let mut runtime = context.read().runtime(actor).unwrap().clone();
    runtime.locomotion.sprinting = true;
    context.stage(RuleEffect::Runtime(runtime)).unwrap();
    context.note_charge(actor, ActionKind::Melee).unwrap();

    let report = provider::run(&mut context, call(RulePhase::PlayerPostPhysics, actor)).unwrap();
    assert_eq!(
        report,
        PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        }
    );
    let expected = 3.97 + MELEE_EXHAUSTION + SPRINT_JUMP_EXHAUSTION;
    assert!((context.read().runtime(actor).unwrap().exhaustion - expected).abs() < 1.0e-5);
    assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 6);

    provider::run(&mut context, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
    assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 5);
    assert!(
        (context.read().runtime(actor).unwrap().exhaustion - (expected - EXHAUSTION_THRESHOLD))
            .abs()
            < 1.0e-5
    );
}

#[test]
fn biome_temperature_freezes_in_snowy_plains_and_keeps_desert_warm_in_rain() {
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
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    };

    let run_ticks = |biome: domain::BiomeId, y: f32, world_time: u64, season_offset: u32| {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut ctx = TickContext::harness_full(&mut state);
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(
            server::core::world::ReadyChunk::try_new(key, 1, 1, biome_chunk(biome)).unwrap(),
        );
        let mut env = environment_with(0);
        env.world_time = world_time;
        env.season_offset = season_offset;
        env.weather = Weather::Rain;
        ctx.stage(RuleEffect::Environment(env)).unwrap();
        let actor = ActorKey::Player(session);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, y, 0.5],
            [0.0; 3],
            true,
            MAX_HEALTH,
            MAX_AIR_SUPPLY,
            MAX_HUNGER,
        )))
        .unwrap();
        for _ in 0..3 {
            provider::run(&mut ctx, call(RulePhase::PlayerRegenStarvation, actor)).unwrap();
        }
        ctx.read().runtime(actor).unwrap().freeze_ticks
    };

    assert_eq!(run_ticks(domain::BiomeId::PLAINS, 64.0, 6_000, 282_000), 0);
    assert_eq!(
        run_ticks(domain::BiomeId::SNOWY_PLAINS, 64.0, 6_000, 282_000),
        3
    );
    assert_eq!(run_ticks(domain::BiomeId::DESERT, 64.0, 6_000, 282_000), 0);
    assert_eq!(run_ticks(domain::BiomeId::DESERT, 73.0, 216_000, 0), 0);
}
