use client::contracts::{ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch};
use client::prediction::PredictionReplay;
use client::session::WorldConfirmed;
use domain::{
    BlockPos, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, Command, CommandEnvelope,
    CommandEnvelopeParts, Dimension, FiniteVec3, HeldActions, LocomotionState, LookAngles,
    MiningState, MotionState, MotionStateParts, Movement, PalettedSection, PlayerControl,
    PlayerControlParts, PlayerId, PlayerPose, PlayerState, PlayerStateParts, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts, chunk_block_index,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    ChunkKey, EnvironmentState, InventoryRecord, RuleCall, RuleEffect, RulePhase, RuleTunables,
    ServerLimits, SessionKey, TransportKind,
};
use server::rules::{player_motion, player_survival, projectiles};
use server::state::{AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

const AIR: u16 = 0;
const STONE: u16 = 2;
const GRASS: u16 = 4;
const WATER_SOURCE: u16 = 27;
const WATER_FLOW_1: u16 = 28;
const WATER_FLOW_2: u16 = 29;
const THICK_SNOW_87: u16 = 87;
const THICK_SNOW_88: u16 = 88;

fn admitted(tag: u8) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, "Parity", 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encode")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn environment() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn player_record(
    session: SessionKey,
    position: [f32; 3],
    velocity: [f32; 3],
    on_ground: bool,
) -> ActorRecord {
    let mut id_bytes = [0u8; 16];
    id_bytes[0] = 1;
    id_bytes[6] = 0x40;
    id_bytes[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new(velocity).expect("vel"),
            on_ground,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(id_bytes),
            revision: 1,
            display_name: "Parity".to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position,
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
            armor: std::array::from_fn(|_| ItemStack::default()),
        }),
    )
    .expect("actor")
}

fn control(
    move_x: i8,
    move_z: i8,
    jump: bool,
    sprinting: bool,
    sneaking: bool,
    pitch: f32,
) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x,
            move_z,
            jump,
        },
        look: LookAngles::try_new(0.0, pitch).expect("look"),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting,
            sneaking,
        },
    })
}

fn build_client_world(blocks: &dyn Fn(i32, i32, i32) -> u16) -> WorldConfirmed {
    let limits = ClientLimits::try_new().expect("limits");
    let mut world = WorldConfirmed::default();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut sections = Box::new(std::array::from_fn(|_| {
                PalettedSection::single(AIR).unwrap()
            }));
            for sy in 3..=5 {
                let mut words = vec![0u64; 1024];
                let mut any = false;
                for y in 0..16 {
                    let wy = (sy as i32) * 16 - 64 + y;
                    for z in 0..16 {
                        let wz = cz * 16 + z;
                        for x in 0..16 {
                            let wx = cx * 16 + x;
                            let id = blocks(wx, wy, wz);
                            if id != AIR {
                                any = true;
                                let index =
                                    chunk_block_index(BlockPos::new(wx, wy, wz)) as usize % 4096;
                                words[index / 4] |= u64::from(id) << ((index % 4) * 15);
                            }
                        }
                    }
                }
                if any {
                    sections[sy] = PalettedSection::direct(words.into_boxed_slice()).unwrap();
                }
            }
            world
                .apply_snapshot(
                    &ChunkSnapshot::try_new(ChunkSnapshotParts {
                        dimension: Dimension::OVERWORLD,
                        chunk: ChunkPos::new(cx, cz),
                        revision: 1,
                        sections,
                        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
                    })
                    .unwrap(),
                    &limits,
                )
                .unwrap();
        }
    }
    world
}

fn initial_player_state(position: [f32; 3], velocity: [f32; 3], on_ground: bool) -> PlayerState {
    PlayerState::new(PlayerStateParts {
        server_tick: 1,
        last_input_sequence: 0,
        dimension: Dimension::OVERWORLD,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new(velocity).expect("vel"),
            on_ground,
        }),
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        locomotion: LocomotionState::default(),
        ready: true,
        reset: false,
        mining: MiningState::Idle,
        survival: SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        })
        .expect("world"),
    })
}

fn assert_parity_sequence(
    label: &str,
    start_pos: [f32; 3],
    start_vel: [f32; 3],
    start_ground: bool,
    blocks: impl Fn(i32, i32, i32) -> u16,
    inputs: &[PlayerControl],
) -> (MotionState, LocomotionState, f32) {
    let client_world = build_client_world(&blocks);
    let epoch = SessionEpoch::try_new(1).expect("epoch");
    let mut replay =
        PredictionReplay::try_new(epoch, ClientLimits::try_new().expect("limits")).expect("replay");
    let key = ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key");
    replay
        .apply_world(
            &key,
            &initial_player_state(start_pos, start_vel, start_ground),
            &client_world,
        )
        .expect("apply initial");

    let mut auth = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("auth");
    let session = auth
        .admit(admitted(1), TransportKind::Memory)
        .expect("session");
    let actor_key = ActorKey::Player(session);
    let mut ctx = TickContext::restage_full(&mut auth);
    ctx.stage(RuleEffect::Environment(environment()))
        .expect("env");
    ctx.stage(RuleEffect::Actor(player_record(
        session,
        start_pos,
        start_vel,
        start_ground,
    )))
    .expect("actor");
    for x in -16..=16 {
        for z in -16..=16 {
            for y in -1..=6 {
                let id = blocks(x, y, z);
                let pos = BlockPos::new(x, y, z);
                let chunk_key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: ChunkPos::new(x >> 4, z >> 4),
                };
                ctx.preload_block(
                    BlockObservation::try_new(chunk_key, 1, 1, pos, id).expect("obs"),
                );
            }
        }
    }

    let mut last_motion = ctx.read().actor(actor_key).unwrap().motion;
    let mut last_locomotion = LocomotionState::default();
    let mut last_eye_height = 1.62;
    for (idx, &input) in inputs.iter().enumerate() {
        let seq = (idx + 1) as u64;
        let env = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: idx as u64,
            session: session.get(),
            sequence: seq,
            arrival_index: 0,
            command: Command::PlayerInput(input),
        })
        .expect("env");
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&env),
                internal: None,
            },
        )
        .expect("server intake");
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerMotion,
                actor: Some(actor_key),
                command: None,
                internal: None,
            },
        )
        .expect("server step");

        replay.begin_frame();
        replay.admit_through(seq).expect("admit");
        let witness = replay
            .predict_world(seq, input, &client_world, Dimension::OVERWORLD)
            .expect("client step");

        let server_motion = ctx.read().actor(actor_key).expect("actor").motion;
        let server_loc = ctx.read().runtime(actor_key).expect("runtime").locomotion;
        let client_pos = witness.pose().position().map(|v| v as f32);
        let client_vel = witness.velocity();
        let client_loc = replay.predicted_locomotion().expect("predicted locomotion");

        assert_eq!(
            server_motion.position().get().map(f32::to_bits),
            client_pos.map(f32::to_bits),
            "{label} tick {seq}: position drift server={:?} client={:?}",
            server_motion.position().get(),
            client_pos
        );
        assert_eq!(
            server_motion.velocity().get().map(f32::to_bits),
            client_vel.map(f32::to_bits),
            "{label} tick {seq}: velocity drift server={:?} client={:?}",
            server_motion.velocity().get(),
            client_vel
        );
        assert_eq!(
            server_motion.on_ground(),
            witness.on_ground(),
            "{label} tick {seq}: on_ground drift"
        );
        assert_eq!(
            server_loc, client_loc,
            "{label} tick {seq}: locomotion drift"
        );
        last_motion = server_motion;
        last_locomotion = server_loc;
        last_eye_height = replay.projection().expect("projection").eye_height();
    }
    (last_motion, last_locomotion, last_eye_height)
}

#[test]
fn flat_ground_walk_and_stop_match_bit_for_bit() {
    let inputs = [
        control(0, 1, false, false, false, 0.0),
        control(0, 1, false, false, false, 0.0),
        control(0, 1, false, false, false, 0.0),
        control(0, 0, false, false, false, 0.0),
        control(0, 0, false, false, false, 0.0),
    ];
    let (motion, loc, eye) = assert_parity_sequence(
        "walk_stop",
        [0.5, 1.0, 0.5],
        [0.0; 3],
        true,
        |_, y, _| {
            if y == 0 { GRASS } else { AIR }
        },
        &inputs,
    );
    assert!(motion.position().get()[2] < 0.5);
    assert_eq!(loc.pose, PlayerPose::Standing);
    assert_eq!(eye, 1.62);
}

#[test]
fn double_tap_sprint_and_sprint_jump_match_bit_for_bit() {
    let inputs = [
        control(0, 1, false, false, false, 0.0),
        control(0, 0, false, false, false, 0.0),
        control(0, 1, false, false, false, 0.0),
        control(0, 1, true, false, false, 0.0),
        control(0, 1, false, false, false, 0.0),
    ];
    let (motion, loc, _) = assert_parity_sequence(
        "double_tap_sprint_jump",
        [0.5, 1.0, 0.5],
        [0.0; 3],
        true,
        |_, y, _| if y == 0 { GRASS } else { AIR },
        &inputs,
    );
    assert!(loc.sprinting, "double-tap W should engage sprint");
    assert!(
        motion.position().get()[1] > 1.0,
        "sprint jump should lift off"
    );
}

#[test]
fn thick_snow_tiers_match_bit_for_bit() {
    for snow in [THICK_SNOW_87, THICK_SNOW_88] {
        let inputs = [
            control(0, 1, false, false, false, 0.0),
            control(0, 1, false, false, false, 0.0),
        ];
        assert_parity_sequence(
            "thick_snow",
            [0.5, 1.0, 0.5],
            [0.0; 3],
            true,
            move |_, y, _| {
                if y == 0 {
                    GRASS
                } else if y == 1 {
                    snow
                } else {
                    AIR
                }
            },
            &inputs,
        );
    }
}

#[test]
fn cliff_sneak_edge_backoff_matches_bit_for_bit() {
    let inputs = [
        control(1, 0, false, false, true, 0.0),
        control(1, 0, false, false, true, 0.0),
        control(1, 0, false, false, true, 0.0),
        control(1, 0, false, false, true, 0.0),
    ];
    let (motion, loc, eye) = assert_parity_sequence(
        "edge_backoff",
        [0.8, 1.0, 0.5],
        [0.0; 3],
        true,
        |x, y, z| {
            if y == 0 && x == 0 && z == 0 {
                GRASS
            } else {
                AIR
            }
        },
        &inputs,
    );
    assert!(motion.on_ground());
    assert_eq!(loc.pose, PlayerPose::Crouching);
    assert_eq!(eye, 1.27);
}

#[test]
fn water_current_push_matches_bit_for_bit() {
    let inputs = [
        control(0, 0, false, false, false, 0.0),
        control(0, 0, false, false, false, 0.0),
        control(0, 0, false, false, false, 0.0),
    ];
    let (motion, _, _) = assert_parity_sequence(
        "water_current",
        [0.5, 1.0, 0.5],
        [0.0; 3],
        true,
        |x, y, z| {
            if y == 0 {
                STONE
            } else if y == 1 && z == 0 {
                match x {
                    -1 => WATER_SOURCE,
                    0 => WATER_FLOW_1,
                    1 => WATER_FLOW_2,
                    _ => AIR,
                }
            } else {
                AIR
            }
        },
        &inputs,
    );
    assert!(motion.position().get()[0] > 0.5, "water current pushes +X");
}

#[test]
fn underwater_tunnel_swim_pose_and_eye_height_match_bit_for_bit() {
    let inputs = [
        control(0, 1, false, true, false, 0.0),
        control(0, 1, false, true, false, 0.0),
        control(0, 1, false, true, false, 0.0),
        control(0, 1, false, true, false, 0.0),
    ];
    let (_, loc, eye) = assert_parity_sequence(
        "underwater_swim",
        [0.5, 1.0, 0.5],
        [0.0; 3],
        true,
        |x, y, z| {
            if y == 0 {
                STONE
            } else if x == 0 && (y == 1 || y == 2) && (-5..=1).contains(&z) {
                WATER_SOURCE
            } else if (((x == -1 || x == 1) && (y == 1 || y == 2)) || y == 3)
                && (-5..=1).contains(&z)
            {
                STONE
            } else {
                AIR
            }
        },
        &inputs,
    );
    assert_eq!(loc.pose, PlayerPose::Swimming);
    assert_eq!(eye, 0.4);
}

fn bow_control(move_z: i8, primary: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        actions: HeldActions {
            primary,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

#[test]
fn bow_draw_walk_and_release_matches_server_bit_exact() {
    let blocks = |_, y: i32, _| if y == 0 { GRASS } else { AIR };
    let client_world = build_client_world(&blocks);
    let epoch = SessionEpoch::try_new(1).expect("epoch");
    let mut replay =
        PredictionReplay::try_new(epoch, ClientLimits::try_new().expect("limits")).expect("replay");
    let key = ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key");
    let start_pos = [0.5, 1.0, 0.5];
    replay
        .apply_world(
            &key,
            &initial_player_state(start_pos, [0.0; 3], true),
            &client_world,
        )
        .expect("apply initial");

    let mut hotbar = [domain::ItemStack::EMPTY; domain::items::HOTBAR_SLOTS];
    hotbar[0] = domain::ItemStack::try_new(domain::items::ITEM_BOW, 1, 120).expect("bow");
    hotbar[1] = domain::ItemStack::try_new(domain::items::ITEM_ARROW, 5, 0).expect("arrow");
    replay.observe_inventory(
        &domain::InventoryState::try_new(domain::InventoryStateParts {
            selected: domain::HotbarSlot::new(0).expect("slot"),
            hotbar,
            backpack: [domain::ItemStack::EMPTY; domain::items::BACKPACK_SLOTS],
            armor: [domain::ItemStack::EMPTY; domain::items::ARMOR_SLOTS],
            carried: domain::ItemStack::EMPTY,
        })
        .expect("inventory"),
    );

    let mut auth = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("auth");
    let session = auth
        .admit(admitted(1), TransportKind::Memory)
        .expect("session");
    let actor_key = ActorKey::Player(session);
    let mut ctx = TickContext::restage_full(&mut auth);
    ctx.stage(RuleEffect::Environment(environment()))
        .expect("env");
    ctx.stage(RuleEffect::Actor(player_record(
        session, start_pos, [0.0; 3], true,
    )))
    .expect("actor");
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
        key: actor_key,
        controls: None,
        locomotion: LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 5.0,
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
    }))
    .expect("runtime");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: domain::items::ITEM_BOW,
        count: 1,
        durability: 120,
        components: None,
    };
    inv.slots[1] = ItemStack {
        item: domain::items::ITEM_ARROW,
        count: 5,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(actor_key, inv);
    for x in -16..=16 {
        for z in -16..=16 {
            for y in -1..=6 {
                let id = blocks(x, y, z);
                let chunk_key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: ChunkPos::new(x >> 4, z >> 4),
                };
                ctx.preload_block(
                    BlockObservation::try_new(chunk_key, 1, 1, BlockPos::new(x, y, z), id)
                        .expect("obs"),
                );
            }
        }
    }

    let inputs = [
        bow_control(1, true),
        bow_control(1, true),
        bow_control(1, true),
        bow_control(1, true),
        bow_control(1, true),
        bow_control(1, false),
        bow_control(1, false),
        bow_control(1, false),
    ];
    for (idx, &input) in inputs.iter().enumerate() {
        let seq = (idx + 1) as u64;
        let env = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: idx as u64,
            session: session.get(),
            sequence: seq,
            arrival_index: 0,
            command: Command::PlayerInput(input),
        })
        .expect("env");
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&env),
                internal: None,
            },
        )
        .expect("intake");
        projectiles::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::BowDraw,
                actor: Some(actor_key),
                command: None,
                internal: None,
            },
        )
        .expect("bow draw");
        if idx < 5 {
            assert!(
                ctx.read().runtime(actor_key).expect("rt").bow.is_some(),
                "tick {seq} should have active bow draw"
            );
        } else {
            assert!(
                ctx.read().runtime(actor_key).expect("rt").bow.is_none(),
                "tick {seq} should have released bow"
            );
        }
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerMotion,
                actor: Some(actor_key),
                command: None,
                internal: None,
            },
        )
        .expect("motion");

        replay.begin_frame();
        replay.admit_through(seq).expect("admit");
        let witness = replay
            .predict_world(seq, input, &client_world, Dimension::OVERWORLD)
            .expect("client step");

        let server_motion = ctx.read().actor(actor_key).expect("actor").motion;
        let server_loc = ctx.read().runtime(actor_key).expect("runtime").locomotion;
        let client_pos = witness.pose().position().map(|v| v as f32);
        let client_vel = witness.velocity();
        let client_loc = replay.predicted_locomotion().expect("predicted loc");
        assert_eq!(
            server_motion.position().get().map(f32::to_bits),
            client_pos.map(f32::to_bits),
            "bow tick {seq}: position drift server={:?} client={:?}",
            server_motion.position().get(),
            client_pos
        );
        assert_eq!(
            server_motion.velocity().get().map(f32::to_bits),
            client_vel.map(f32::to_bits),
            "bow tick {seq}: velocity drift server={:?} client={:?}",
            server_motion.velocity().get(),
            client_vel
        );
        assert_eq!(server_motion.on_ground(), witness.on_ground());
        assert_eq!(server_loc, client_loc);
    }
}

#[test]
fn airborne_sneak_fall_past_ledge_matches_server_bit_exact() {
    let blocks = |x: i32, y: i32, z: i32| {
        if x == 0 && y == 0 && z == 0 {
            GRASS
        } else {
            AIR
        }
    };
    let client_world = build_client_world(&blocks);
    let epoch = SessionEpoch::try_new(1).expect("epoch");
    let mut replay =
        PredictionReplay::try_new(epoch, ClientLimits::try_new().expect("limits")).expect("replay");
    let start_pos = [1.2, 3.3, 0.5];
    let start_vel = [0.2, 0.0, 0.0];
    replay
        .apply_world(
            &ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key"),
            &initial_player_state(start_pos, start_vel, false),
            &client_world,
        )
        .expect("apply initial");

    let mut auth = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("auth");
    let session = auth
        .admit(admitted(1), TransportKind::Memory)
        .expect("session");
    let actor_key = ActorKey::Player(session);
    let mut ctx = TickContext::restage_full(&mut auth);
    ctx.stage(RuleEffect::Environment(environment()))
        .expect("env");
    ctx.stage(RuleEffect::Actor(player_record(
        session, start_pos, start_vel, false,
    )))
    .expect("actor");
    for x in -16..=16 {
        for z in -16..=16 {
            for y in -1..=6 {
                let id = blocks(x, y, z);
                let chunk_key = ChunkKey {
                    dimension: Dimension::OVERWORLD,
                    pos: ChunkPos::new(x >> 4, z >> 4),
                };
                ctx.preload_block(
                    BlockObservation::try_new(chunk_key, 1, 1, BlockPos::new(x, y, z), id)
                        .expect("obs"),
                );
            }
        }
    }

    let sneak = control(0, 0, false, false, true, 0.0);
    let mut crossed_ledge_height = false;
    for idx in 0..10 {
        let seq = (idx + 1) as u64;
        let server_tick = (idx + 2) as u64;
        let env = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: idx as u64,
            session: session.get(),
            sequence: seq,
            arrival_index: 0,
            command: Command::PlayerInput(sneak),
        })
        .expect("env");
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&env),
                internal: None,
            },
        )
        .expect("intake");
        player_motion::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerMotion,
                actor: Some(actor_key),
                command: None,
                internal: None,
            },
        )
        .expect("motion");
        player_survival::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerPostPhysics,
                actor: Some(actor_key),
                command: None,
                internal: None,
            },
        )
        .expect("post physics");

        replay.begin_frame();
        replay.admit_through(seq).expect("admit");
        let witness = replay
            .predict_world(seq, sneak, &client_world, Dimension::OVERWORLD)
            .expect("client step");

        let server_actor = ctx.read().actor(actor_key).expect("actor");
        let server_motion = server_actor.motion;
        let server_loc = ctx.read().runtime(actor_key).expect("runtime").locomotion;
        let client_pos = witness.pose().position().map(|v| v as f32);
        let client_vel = witness.velocity();
        let client_loc = replay.predicted_locomotion().expect("predicted loc");
        if server_motion.position().get()[1] < 1.3 {
            crossed_ledge_height = true;
        }
        assert_eq!(
            server_motion.position().get().map(f32::to_bits),
            client_pos.map(f32::to_bits),
            "fall tick {seq}: position drift server={:?} client={:?}",
            server_motion.position().get(),
            client_pos
        );
        assert_eq!(
            server_motion.velocity().get().map(f32::to_bits),
            client_vel.map(f32::to_bits),
            "fall tick {seq}: velocity drift server={:?} client={:?}",
            server_motion.velocity().get(),
            client_vel
        );
        assert_eq!(server_motion.on_ground(), witness.on_ground());
        assert_eq!(server_loc, client_loc);

        let confirmed = PlayerState::new(PlayerStateParts {
            server_tick,
            last_input_sequence: seq,
            dimension: Dimension::OVERWORLD,
            motion: server_motion,
            look: server_actor.look,
            locomotion: server_loc,
            ready: true,
            reset: false,
            mining: MiningState::Idle,
            survival: server_actor.survival,
            world: WorldState::try_new(WorldStateParts {
                day_phase_offset: 0,
                world_time_ticks: 0,
                weather: Weather::Clear,
                season: Season::Spring,
                season_progress: 0,
                temperature: 0,
            })
            .expect("world"),
        });
        replay
            .apply_world(
                &ObservationKey::try_new(epoch, ConfirmedRevision::new(server_tick), 0)
                    .expect("key"),
                &confirmed,
                &client_world,
            )
            .expect("apply server confirmation");
    }
    assert!(
        crossed_ledge_height,
        "test should fall below y=1.3 over the ledge"
    );
}
