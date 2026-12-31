use domain::items::{ITEM_BONE_MEAL, ITEM_ROTTEN_FLESH};
use domain::survival::advance_fall_distance;
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, Dimension, FiniteVec3,
    HeldActions, LookAngles, MotionState, MotionStateParts, Movement, PlayerControl,
    PlayerControlParts, Season, SurvivalState, SurvivalStateParts, Weather, WorldState,
    WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    ChunkKey, EnvironmentState, FixtureState, InventoryRecord, RuleCall, RuleEffect, RulePhase,
    RuleTunables, ServerLimits, SessionKey, SleepState, TickBudget, TransportKind, WorkState,
};
use server::rules::player_survival::{
    FoodData, SurvivalDifficulty, calculate_fall_damage, food_properties, step_air_supply,
};
use server::rules::{crops, eating, environment, player_survival, sleep, tools};
use server::state::{AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

const AIR: u16 = 0;
const DIRT: u16 = 3;
const FARMLAND_DRY: u16 = 35;
const FARMLAND_WET: u16 = 36;
const WHEAT_0: u16 = 37;
const WHEAT_7: u16 = 44;
const WATER: u16 = 27;
const SAPLING: u16 = 89;
const SNOW_LAYER_2: u16 = 86;
const SNOW_LAYER_1: u16 = 85;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority")
}

fn login(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted")
}

fn env(
    weather: Weather,
    difficulty: u8,
    world_time: u64,
    day_phase_offset: u16,
    season_offset: u32,
) -> EnvironmentState {
    EnvironmentState {
        seed: 42,
        next_tick: 0,
        world_time,
        day_phase_offset,
        season_offset,
        weather,
        weather_remaining: 1000,
        difficulty,
        tunables: RuleTunables::source_defaults(),
    }
}

fn obs(pos: BlockPos, block: u16) -> BlockObservation {
    BlockObservation::try_new(
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        },
        1,
        1,
        pos,
        block,
    )
    .expect("obs")
}

fn player_record(
    session: SessionKey,
    position: [f32; 3],
    on_ground: bool,
    health: f32,
    hunger: u8,
) -> ActorRecord {
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            hunger,
            oxygen: 300,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(id),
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
            health,
            hunger,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: std::array::from_fn(|_| ItemStack::default()),
        }),
    )
    .expect("player")
}

fn player_runtime(
    actor: ActorKey,
    air_supply: i16,
    fall_distance: f32,
    saturation: f32,
    eating: bool,
) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: actor,
        controls: Some(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: LookAngles::try_new(0.0, 0.0).expect("look"),
            actions: HeldActions {
                primary: false,
                eating,
                sprinting: false,
                sneaking: false,
            },
        })),
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply,
        fall_distance,
        exhaustion: 0.0,
        saturation,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }
}

fn fixture(actors: Vec<ActorRecord>) -> FixtureState {
    FixtureState {
        runtime: Vec::new(),
        actors,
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
        world: WorldState::try_new(WorldStateParts {
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 20,
        })
        .expect("world"),
    }
}

#[test]
fn survival_rules_cover_rotten_flesh_drowning_and_damage_wakes_sleeper() {
    assert_eq!(food_properties(ITEM_ROTTEN_FLESH).unwrap().saturation, 0.8);
    assert_eq!(step_air_supply(-19, true), (0, 2.0));
    assert_eq!(step_air_supply(100, false), (104, 0.0));

    let mut food = FoodData {
        food: 0,
        saturation: 0.0,
        exhaustion: 0.0,
        timer: 79,
    };
    assert_eq!(
        food.tick(1.0, SurvivalDifficulty::Normal, true)
            .starvation_damage,
        0.0
    );
    food.timer = 79;
    assert_eq!(
        food.tick(1.0, SurvivalDifficulty::Hard, true)
            .starvation_damage,
        1.0
    );

    let mut state = authority();
    let session = state.admit(login(1, "Ada"), TransportKind::Memory).unwrap();
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::restage_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(Weather::Clear, 0, 100, 0, 0)))
        .unwrap();
    ctx.stage(RuleEffect::Actor(player_record(
        session,
        [0.5, 10.0, 0.5],
        true,
        20.0,
        10,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(
        actor, 300, 0.0, 0.0, true,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_ROTTEN_FLESH,
        count: 1,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(actor, inv);
    for _ in 0..32 {
        eating::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::Eating,
                actor: Some(actor),
                command: None,
                internal: None,
            },
        )
        .unwrap();
    }
    assert_eq!(ctx.read().actor(actor).unwrap().survival.hunger(), 14);
    assert_eq!(ctx.read().runtime(actor).unwrap().saturation, 0.8);
}

#[test]
fn fall_distance_accumulation_water_reset_and_trample_thresholds() {
    let (d, _) = advance_fall_distance(0.0, -2.0, false, false);
    let (d, _) = advance_fall_distance(d, 1.0, false, false);
    let (rest, landed) = advance_fall_distance(d, -2.0, true, false);
    assert_eq!((rest, landed), (0.0, Some(4.0)));
    assert_eq!(calculate_fall_damage(4.0), 1.0);
    assert_eq!(advance_fall_distance(4.0, -1.0, false, true), (0.0, None));

    let mut state = authority();
    let session = state.admit(login(2, "Bea"), TransportKind::Memory).unwrap();
    let actor = ActorKey::Player(session);
    let pos = [4.5, 10.0, 4.5];
    let farmland_pos = BlockPos::new(4, 9, 4);

    for (start_fall, want_block) in [(0.4, FARMLAND_DRY), (2.0, DIRT)] {
        let initial = fixture(vec![player_record(
            session,
            [4.5, 10.2, 4.5],
            false,
            20.0,
            20,
        )]);
        let mut ctx = TickContext::from_fixture(&mut state, &initial, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(Weather::Clear, 0, 100, 0, 0)))
            .unwrap();
        ctx.stage(RuleEffect::Actor(player_record(
            session, pos, true, 20.0, 20,
        )))
        .unwrap();
        ctx.stage(RuleEffect::Runtime(player_runtime(
            actor, 300, start_fall, 5.0, false,
        )))
        .unwrap();
        ctx.preload_block(obs(farmland_pos, FARMLAND_DRY));
        ctx.preload_block(obs(BlockPos::new(4, 10, 4), AIR));
        player_survival::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerPostPhysics,
                actor: Some(actor),
                command: None,
                internal: None,
            },
        )
        .unwrap();
        let mut schedule = crops::FootprintSchedule::new();
        crops::settle_tramples(&mut schedule, &mut ctx).unwrap();
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, farmland_pos),
            Some(want_block)
        );
    }
}

#[test]
fn farmland_bonemeal_and_preserved_mornlea_mechanics() {
    let mut state = authority();
    let session = state.admit(login(3, "Cal"), TransportKind::Memory).unwrap();
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::restage_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(Weather::Clear, 0, 100, 0, 0)))
        .unwrap();
    ctx.stage(RuleEffect::Actor(player_record(
        session,
        [0.5, 10.0, 0.5],
        true,
        20.0,
        20,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(
        actor, 300, 0.0, 5.0, false,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_BONE_MEAL,
        count: 4,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(actor, inv);
    let crop_pos = BlockPos::new(0, 10, 1);
    ctx.preload_block(obs(BlockPos::new(0, 11, 0), AIR));
    ctx.preload_block(obs(BlockPos::new(0, 11, 1), AIR));
    ctx.preload_block(obs(BlockPos::new(0, 10, 0), AIR));
    ctx.preload_block(obs(BlockPos::new(0, 9, 1), FARMLAND_WET));
    ctx.preload_block(obs(crop_pos, WHEAT_0));
    let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::BoneMeal(LookAngles::try_new(std::f32::consts::PI, -0.92).unwrap()),
    })
    .unwrap();
    tools::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: Some(&cmd),
            internal: None,
        },
    )
    .unwrap();
    let grown = ctx.read().block(Dimension::OVERWORLD, crop_pos).unwrap();
    assert!((WHEAT_0 + 2..=WHEAT_7).contains(&grown), "got {grown}");

    let sapling_pos = BlockPos::new(1, 10, 0);
    ctx.preload_block(obs(BlockPos::new(1, 9, 0), DIRT));
    ctx.preload_block(obs(sapling_pos, SAPLING));
    ctx.preload_block(obs(BlockPos::new(2, 9, 2), WATER));

    environment::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::EnvironmentEnd,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .unwrap();
    assert_eq!(ctx.read().world().unwrap().world_time_ticks(), 101);

    let sleep_record = SleepState {
        beds: Vec::new(),
        day_phase_offset: 5_000,
        pending_offset: None,
    };
    let settled =
        sleep::settle(&mut ctx, &sleep_record, &[session], &[session], &[session]).unwrap();
    assert!(settled.sleeping.is_empty());
    drop(ctx);

    let mut snow_ctx = TickContext::from_fixture(
        &mut state,
        &fixture(vec![player_record(
            session,
            [0.5, 10.0, 0.5],
            true,
            20.0,
            20,
        )]),
        TickBudget::full(),
    );
    snow_ctx
        .stage(RuleEffect::Environment(env(Weather::Rain, 0, 100, 0, 0)))
        .unwrap();
    snow_ctx
        .stage(RuleEffect::Actor(player_record(
            session,
            [1.5, 10.0, 0.5],
            true,
            20.0,
            20,
        )))
        .unwrap();
    snow_ctx.preload_block(obs(BlockPos::new(1, 10, 0), SNOW_LAYER_2));
    let mut snow_schedule = crops::FootprintSchedule::new();
    let report = crops::settle_snow_footprints(&mut snow_schedule, &mut snow_ctx).unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(
        snow_ctx
            .read()
            .block(Dimension::OVERWORLD, BlockPos::new(1, 10, 0)),
        Some(SNOW_LAYER_1)
    );
}
