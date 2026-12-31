use client::contracts::{ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch};
use client::prediction::{MiningFeedback, PredictionReplay};
use client::session::WorldConfirmed;
use domain::items::*;
use domain::mining::MiningMode;
use domain::{
    BlockPos, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, CompanionId, Dimension, FiniteVec3,
    HeldActions, HotbarSlot, InventoryState, InventoryStateParts, LocomotionState, LookAngles,
    MiningState, MotionState, MotionStateParts, Movement, PalettedSection, PlayerControl,
    PlayerControlParts, PlayerId, PlayerState, PlayerStateParts, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts, chunk_block_index,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    ChunkKey, EnvironmentState, InventoryRecord, MiningEntry, RuleCall, RuleEffect, RulePhase,
    RuleTunables, ServerLimits, SessionKey, TransportKind, ViewLease,
};
use server::core::mutation::resolve_companion_mine;
use server::rules::mining as server_mining;
use server::state::{AuthorityState, TickContext};
use storage::{CompanionBody, ItemStack, PlayerLocation, PlayerSave};

const AIR: u16 = 0;
const STONE: u16 = 2;
const DIRT: u16 = 3;
const LEAVES: u16 = 19;
const WATER_SOURCE: u16 = 27;
const WHEAT_STAGE7: u16 = 44;
const DOOR_LOWER: u16 = 62;
const DOOR_UPPER: u16 = 70;
const TORCH: u16 = 71;
const SHORT_GRASS: u16 = 84;
const SAPLING: u16 = 89;

fn uuid(seed: u8) -> [u8; 16] {
    [seed, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]
}
fn admitted(seed: u8) -> protocol::AdmittedLogin {
    let start =
        LoginStart::new(PlayerId::try_from_bytes(uuid(seed)).unwrap(), "Parity", 8).unwrap();
    admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap()
}
fn environment() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}
fn stack(item: u16, count: u8, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count,
        durability,
        components: None,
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
    .unwrap()
}
fn build_world(cells: &[(BlockPos, u16)], revision: u64) -> WorldConfirmed {
    let limits = ClientLimits::try_new().unwrap();
    let mut world = WorldConfirmed::default();
    let mut sections: Box<[PalettedSection; 24]> = Box::new(std::array::from_fn(|_| {
        PalettedSection::single(AIR).unwrap()
    }));
    let mut section_words: std::collections::BTreeMap<usize, Box<[u64]>> = Default::default();
    for &(pos, block) in cells {
        let sy = ((pos.y() + 64) >> 4) as usize;
        let idx = chunk_block_index(pos) as usize % 4096;
        let words = section_words
            .entry(sy)
            .or_insert_with(|| vec![0u64; 1024].into_boxed_slice());
        words[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    }
    for (sy, words) in section_words {
        sections[sy] = PalettedSection::direct(words).unwrap();
    }
    let snapshot = ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(0, 0),
        revision,
        sections,
        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
    })
    .unwrap();
    world.apply_snapshot(&snapshot, &limits).unwrap();
    world
}
fn player_control(primary: bool, jump: bool, yaw: f32, pitch: f32) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump,
        },
        look: LookAngles::try_new(yaw, pitch).unwrap(),
        actions: HeldActions {
            primary,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}
fn client_base(pos: [f32; 3], yaw: f32, pitch: f32, on_ground: bool) -> PlayerState {
    PlayerState::new(PlayerStateParts {
        server_tick: 1,
        last_input_sequence: 0,
        dimension: Dimension::OVERWORLD,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(pos).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground,
        }),
        look: LookAngles::try_new(yaw, pitch).unwrap(),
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
        .unwrap(),
        world: WorldState::try_new(WorldStateParts {
            day_phase_offset: 0,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 15,
        })
        .unwrap(),
    })
}
fn inv_state(slot: u8, held: ItemStack, arrows: bool) -> InventoryState {
    let mut hotbar = [domain::ItemStack::EMPTY; domain::items::HOTBAR_SLOTS];
    hotbar[usize::from(slot)] =
        domain::ItemStack::try_new(held.item, held.count, held.durability).unwrap();
    let mut backpack = [domain::ItemStack::EMPTY; domain::items::BACKPACK_SLOTS];
    if arrows {
        backpack[0] = domain::ItemStack::try_new(ITEM_ARROW, 1, 0).unwrap();
    }
    InventoryState::try_new(InventoryStateParts {
        selected: HotbarSlot::new(slot).unwrap(),
        hotbar,
        backpack,
        armor: [domain::ItemStack::EMPTY; domain::items::ARMOR_SLOTS],
        carried: domain::ItemStack::EMPTY,
    })
    .unwrap()
}
fn setup_server_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    pos: [f32; 3],
    look: LookAngles,
    on_ground: bool,
    inv: InventoryRecord,
    cells: &[(BlockPos, u16)],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Environment(environment())).unwrap();
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground,
            }),
            look,
            SurvivalState::try_new(SurvivalStateParts {
                health: 20,
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Player(PlayerSave {
                player_id: storage::PlayerId::from_bytes(uuid(session.get() as u8)),
                revision: 1,
                display_name: "Parity".into(),
                current: PlayerLocation {
                    dimension: 0,
                    position: pos,
                },
                yaw: look.yaw(),
                pitch: look.pitch(),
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
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
        key: actor,
        controls: Some(player_control(true, false, look.yaw(), look.pitch())),
        locomotion: LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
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
    .unwrap();
    ctx.preload_inventory(actor, inv);
    ctx.preload_block(obs(
        BlockPos::new(pos[0] as i32, pos[1] as i32 + 1, pos[2] as i32),
        AIR,
    ));
    for &(bpos, block) in cells {
        ctx.preload_block(obs(bpos, block));
    }
    actor
}
fn server_mining_state(ctx: &TickContext<'_>, actor: ActorKey) -> MiningState {
    let view = ctx.read();
    match view.mining(actor).map(|p| &p.state) {
        None => MiningState::Idle,
        Some(MiningEntry::Cooldown { remaining }) => MiningState::Cooldown(*remaining),
        Some(MiningEntry::Active {
            target,
            progress,
            harvestable,
            ..
        }) => MiningState::Active(
            domain::ActiveMining::try_new(domain::ActiveMiningParts {
                target: *target,
                progress: *progress,
                harvestable: *harvestable,
            })
            .unwrap(),
        ),
    }
}
fn assert_mining_bit_equal(actual: MiningState, expected: MiningState, label: &str) {
    match (actual, expected) {
        (MiningState::Idle, MiningState::Idle) => {}
        (MiningState::Cooldown(a), MiningState::Cooldown(b)) => assert_eq!(a, b, "{label}"),
        (MiningState::Active(a), MiningState::Active(b)) => {
            assert_eq!(a.target(), b.target(), "{label} target");
            assert_eq!(
                a.progress().to_bits(),
                b.progress().to_bits(),
                "{label} bits"
            );
            assert_eq!(a.harvestable(), b.harvestable(), "{label} harvestable");
        }
        (a, b) => panic!("{label}: {a:?} != {b:?}"),
    }
}
fn sync_server_motion_from_client(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
    pos: [f64; 3],
    on_ground: bool,
) {
    let mut rec = ctx.read().actor(actor).unwrap().clone();
    rec.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new(pos.map(|v| v as f32)).unwrap(),
        velocity: rec.motion.velocity(),
        on_ground,
    });
    ctx.stage(RuleEffect::Actor(rec)).unwrap();
}
struct ParityCase {
    seed: u8,
    block: u16,
    held: ItemStack,
    expected_ticks: u32,
    expected_delay: u8,
    expected_wear: u16,
    pitch: f32,
    release_after_break: bool,
}

fn run_case(case: ParityCase) {
    let ParityCase {
        seed,
        block,
        held,
        expected_ticks,
        expected_delay,
        expected_wear,
        pitch,
        release_after_break,
    } = case;
    let pos = [0.5, 64.0, 0.5];
    let target = BlockPos::new(0, 65, 1);
    let floor = BlockPos::new(0, 63, 0);
    let yaw = std::f32::consts::PI;
    let look = LookAngles::try_new(yaw, pitch).unwrap();
    let cells = vec![(floor, STONE), (target, block)];
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let session = state.admit(admitted(seed), TransportKind::Memory).unwrap();
    let mut ctx = TickContext::restage_full(&mut state);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = held.clone();
    let actor = setup_server_player(&mut ctx, session, pos, look, true, inv, &cells);
    let world = build_world(&cells, 1);
    let epoch = SessionEpoch::try_new(1).unwrap();
    let mut client = PredictionReplay::try_new(epoch, ClientLimits::try_new().unwrap()).unwrap();
    client
        .apply_world(
            &ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).unwrap(),
            &client_base(pos, yaw, pitch, true),
            &world,
        )
        .unwrap();
    client.observe_inventory(&inv_state(0, held.clone(), false));
    let call = RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(actor),
        command: None,
        internal: None,
    };
    let ctrl = player_control(true, false, yaw, pitch);
    for tick in 1..=expected_ticks {
        server_mining::run(&mut ctx, call).unwrap();
        client.begin_frame();
        client.admit_through(u64::from(tick)).unwrap();
        client
            .predict_world(u64::from(tick), ctrl, &world, Dimension::OVERWORLD)
            .unwrap();
        assert_mining_bit_equal(
            client.predicted_mining(),
            server_mining_state(&ctx, actor),
            &format!("block={block} held={} tick={tick}", held.item),
        );
        if tick < expected_ticks {
            assert_eq!(ctx.read().block(Dimension::OVERWORLD, target), Some(block));
        } else {
            assert_eq!(ctx.read().block(Dimension::OVERWORLD, target), Some(AIR));
            assert_eq!(
                client.projection().unwrap().mining_feedback(),
                MiningFeedback::Broken { target }
            );
            let want_delay = if expected_delay > 0 {
                MiningState::Cooldown(expected_delay)
            } else {
                MiningState::Idle
            };
            assert_mining_bit_equal(server_mining_state(&ctx, actor), want_delay, "break delay");
            assert_mining_bit_equal(client.predicted_mining(), want_delay, "client break delay");
        }
    }
    if release_after_break {
        let mut rt = ctx.read().runtime(actor).unwrap().clone();
        rt.controls = Some(player_control(false, false, yaw, pitch));
        ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        server_mining::run(&mut ctx, call).unwrap();
        let seq = u64::from(expected_ticks) + 1;
        client.begin_frame();
        client.admit_through(seq).unwrap();
        client
            .predict_world(
                seq,
                player_control(false, false, yaw, pitch),
                &world,
                Dimension::OVERWORLD,
            )
            .unwrap();
        assert_mining_bit_equal(
            server_mining_state(&ctx, actor),
            MiningState::Idle,
            "release server",
        );
        assert_mining_bit_equal(
            client.predicted_mining(),
            MiningState::Idle,
            "release client",
        );
    }
    let final_held = ctx.read().inventory(actor).unwrap().slots[0].clone();
    if expected_wear > 0 && held.durability <= expected_wear {
        assert_eq!(final_held.durability, 0);
        assert_ne!(final_held.item, held.item);
    } else {
        assert_eq!(
            final_held.durability,
            held.durability.saturating_sub(expected_wear)
        );
    }
}

#[test]
fn parity_tools_bare_hand_broken_instant_sword_and_release() {
    for (
        seed,
        block,
        held,
        expected_ticks,
        expected_delay,
        expected_wear,
        pitch,
        release_after_break,
    ) in [
        (
            1,
            STONE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            12,
            5,
            1,
            0.0,
            true,
        ),
        (
            2,
            STONE,
            stack(ITEM_IRON_PICKAXE, 1, 100),
            8,
            5,
            1,
            0.0,
            false,
        ),
        (3, STONE, ItemStack::default(), 151, 5, 0, 0.0, false),
        (
            4,
            STONE,
            stack(ITEM_BROKEN_STONE_PICKAXE, 1, 0),
            151,
            5,
            0,
            0.0,
            false,
        ),
        (
            15,
            STONE,
            stack(ITEM_WOODEN_PICKAXE, 1, 59),
            23,
            5,
            1,
            0.0,
            false,
        ),
        (
            16,
            domain::blocks::OAK_LOG,
            stack(ITEM_IRON_AXE, 1, 100),
            10,
            5,
            1,
            0.0,
            false,
        ),
        (17, LEAVES, stack(ITEM_SHEARS, 1, 100), 1, 0, 1, 0.0, false),
        (
            18,
            domain::blocks::PUMPKIN,
            stack(ITEM_IRON_SWORD, 1, 100),
            20,
            5,
            2,
            0.0,
            false,
        ),
        (
            14,
            domain::blocks::STONE_BRICK,
            ItemStack::default(),
            151,
            5,
            0,
            0.0,
            false,
        ),
        (
            5,
            TORCH,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            1,
            0,
            0,
            -0.5,
            false,
        ),
        (
            6,
            WHEAT_STAGE7,
            stack(ITEM_STONE_HOE, 1, 40),
            1,
            0,
            0,
            -0.5,
            false,
        ),
        (
            7,
            SHORT_GRASS,
            stack(ITEM_STONE_PICKAXE, 1, 40),
            1,
            0,
            0,
            0.0,
            false,
        ),
        (
            8,
            SAPLING,
            stack(ITEM_STONE_PICKAXE, 1, 40),
            1,
            0,
            0,
            0.0,
            false,
        ),
        (9, LEAVES, stack(ITEM_IRON_HOE, 1, 40), 1, 0, 1, 0.0, false),
        (
            10,
            DIRT,
            stack(ITEM_WOODEN_SWORD, 1, 2),
            15,
            5,
            2,
            0.0,
            false,
        ),
        (
            11,
            TORCH,
            stack(ITEM_WOODEN_SWORD, 1, 2),
            1,
            0,
            0,
            -0.5,
            false,
        ),
    ] {
        run_case(ParityCase {
            seed,
            block,
            held,
            expected_ticks,
            expected_delay,
            expected_wear,
            pitch,
            release_after_break,
        });
    }
}

#[test]
fn parity_airborne_capped_water_slot_switch_and_suppression() {
    let pos = [0.5, 64.0, 0.5];
    let target = BlockPos::new(0, 65, 1);
    let head = BlockPos::new(0, 65, 0);
    let cap = BlockPos::new(0, 66, 0);
    let floor = BlockPos::new(0, 63, 0);
    let yaw = std::f32::consts::PI;
    let cells = vec![
        (floor, STONE),
        (target, STONE),
        (head, WATER_SOURCE),
        (cap, STONE),
    ];
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let session = state.admit(admitted(20), TransportKind::Memory).unwrap();
    let mut ctx = TickContext::restage_full(&mut state);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_STONE_PICKAXE, 1, 100);
    inv.slots[1] = stack(ITEM_STONE_PICKAXE, 1, 100);
    let actor = setup_server_player(
        &mut ctx,
        session,
        pos,
        LookAngles::try_new(yaw, 0.0).unwrap(),
        false,
        inv.clone(),
        &cells,
    );
    let world = build_world(&cells, 1);
    let epoch = SessionEpoch::try_new(1).unwrap();
    let mut client = PredictionReplay::try_new(epoch, ClientLimits::try_new().unwrap()).unwrap();
    client
        .apply_world(
            &ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).unwrap(),
            &client_base(pos, yaw, 0.0, false),
            &world,
        )
        .unwrap();
    client.observe_inventory(&inv_state(0, stack(ITEM_STONE_PICKAXE, 1, 100), false));
    let call = RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(actor),
        command: None,
        internal: None,
    };
    let ctrl = player_control(true, false, yaw, 0.0);
    client.begin_frame();
    client.admit_through(1).unwrap();
    let w1 = client
        .predict_world(1, ctrl, &world, Dimension::OVERWORLD)
        .unwrap();
    sync_server_motion_from_client(&mut ctx, actor, w1.pose().position(), w1.on_ground());
    server_mining::run(&mut ctx, call).unwrap();
    assert_mining_bit_equal(
        client.predicted_mining(),
        server_mining_state(&ctx, actor),
        "combined airborne + capped water",
    );
    let mut switched = inv.clone();
    switched.selected = HotbarSlot::new(1).unwrap();
    ctx.preload_inventory(actor, switched);
    client.select_slot(HotbarSlot::new(1).unwrap(), ITEM_STONE_PICKAXE);
    client.begin_frame();
    client.admit_through(2).unwrap();
    let w2 = client
        .predict_world(2, ctrl, &world, Dimension::OVERWORLD)
        .unwrap();
    sync_server_motion_from_client(&mut ctx, actor, w2.pose().position(), w2.on_ground());
    server_mining::run(&mut ctx, call).unwrap();
    assert_mining_bit_equal(
        client.predicted_mining(),
        server_mining_state(&ctx, actor),
        "slot switch reset",
    );
    client.set_container_open(true);
    let lease = ViewLease::new(
        session,
        domain::ContainerRef::try_new(ChunkPos::new(0, 0), domain::ContainerKind::Chest, 0, 1)
            .unwrap(),
    );
    ctx.stage(RuleEffect::Viewer {
        session,
        view: Some(lease),
    })
    .unwrap();
    server_mining::run(&mut ctx, call).unwrap();
    client.begin_frame();
    client.admit_through(3).unwrap();
    client
        .predict_world(3, ctrl, &world, Dimension::OVERWORLD)
        .unwrap();
    assert_mining_bit_equal(
        client.predicted_mining(),
        MiningState::Idle,
        "container suppression",
    );
    assert_mining_bit_equal(
        server_mining_state(&ctx, actor),
        MiningState::Idle,
        "server container",
    );
    client.set_container_open(false);
    ctx.stage(RuleEffect::Viewer {
        session,
        view: None,
    })
    .unwrap();
    for (seq, bow_item) in [(4, ITEM_BOW), (5, ITEM_BROKEN_BOW)] {
        let mut bow_inv = InventoryRecord::empty();
        let bow_stack = stack(bow_item, 1, if bow_item == ITEM_BOW { 100 } else { 0 });
        bow_inv.slots[0] = bow_stack.clone();
        ctx.preload_inventory(actor, bow_inv);
        client.observe_inventory(&inv_state(0, bow_stack, bow_item == ITEM_BOW));
        server_mining::run(&mut ctx, call).unwrap();
        client.begin_frame();
        client.admit_through(seq).unwrap();
        client
            .predict_world(seq, ctrl, &world, Dimension::OVERWORLD)
            .unwrap();
        assert_mining_bit_equal(
            client.predicted_mining(),
            MiningState::Idle,
            "bow suppression",
        );
        assert_mining_bit_equal(
            server_mining_state(&ctx, actor),
            MiningState::Idle,
            "server bow",
        );
    }
}

#[test]
fn parity_companion_clears_both_door_halves() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut ctx = TickContext::restage_full(&mut state);
    let id = CompanionId::try_from_bytes(uuid(30)).unwrap();
    let actor = ActorKey::Companion(id);
    let lower = BlockPos::new(0, 65, 2);
    let upper = BlockPos::new(0, 66, 2);
    ctx.stage(RuleEffect::Environment(environment())).unwrap();
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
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
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Companion(CompanionBody {
                id: storage::PlayerId::from_bytes(uuid(30)),
                dimension: 0,
                position: [0.5, 64.0, 0.5],
                yaw: 0.0,
                pitch: 0.0,
                inventory: storage::Inventory::default(),
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.preload_inventory(actor, InventoryRecord::empty());
    ctx.preload_block(obs(BlockPos::new(0, 65, 0), AIR));
    ctx.preload_block(obs(BlockPos::new(0, 65, 1), AIR));
    ctx.preload_block(obs(lower, DOOR_LOWER));
    ctx.preload_block(obs(upper, DOOR_UPPER));
    let resolved = resolve_companion_mine(id, lower, &ctx.read()).unwrap();
    let outcome = ctx.transaction().try_mine(resolved).unwrap();
    assert_eq!(outcome.changed.len(), 2);
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, lower), Some(AIR));
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, upper), Some(AIR));
}

#[test]
fn parity_creative_instant_break_bedrock_cooldown_and_sword_guard() {
    let pos = [0.5, 64.0, 0.5];
    let target = BlockPos::new(0, 65, 1);
    let floor = BlockPos::new(0, 63, 0);
    let yaw = std::f32::consts::PI;
    let look = LookAngles::try_new(yaw, 0.0).unwrap();
    let chunk_key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let hold = player_control(true, false, yaw, 0.0);
    let release = player_control(false, false, yaw, 0.0);

    for (seed, block, test_release) in [
        (40u8, STONE, true),
        (41, domain::blocks::OBSIDIAN, false),
        (42, domain::blocks::BEDROCK, false),
    ] {
        let held = stack(ITEM_IRON_PICKAXE, 1, 250);
        let cells = vec![(floor, STONE), (target, block)];
        let mut state = AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap();
        let session = state.admit(admitted(seed), TransportKind::Memory).unwrap();
        let mut ctx = TickContext::restage_full(&mut state);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = held.clone();
        let actor = setup_server_player(&mut ctx, session, pos, look, true, inv, &cells);
        ctx.set_mining_mode(session, MiningMode::Creative);
        let world = build_world(&cells, 1);
        let epoch = SessionEpoch::try_new(1).unwrap();
        let mut client =
            PredictionReplay::try_new(epoch, ClientLimits::try_new().unwrap()).unwrap();
        client
            .apply_world(
                &ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).unwrap(),
                &client_base(pos, yaw, 0.0, true),
                &world,
            )
            .unwrap();
        client.observe_inventory(&inv_state(0, held.clone(), false));
        client.set_mining_mode(MiningMode::Creative);
        let call = RuleCall {
            phase: RulePhase::MiningStep,
            actor: Some(actor),
            command: None,
            internal: None,
        };

        server_mining::run(&mut ctx, call).unwrap();
        client.begin_frame();
        client.admit_through(1).unwrap();
        client
            .predict_world(1, hold, &world, Dimension::OVERWORLD)
            .unwrap();

        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(AIR),
            "creative should instant-break block {block}"
        );
        assert!(ctx.read().drops(chunk_key).is_empty());
        assert_eq!(ctx.read().inventory(actor).unwrap().slots[0], held);
        assert_eq!(
            client.projection().unwrap().mining_feedback(),
            MiningFeedback::Broken { target }
        );
        assert_mining_bit_equal(
            server_mining_state(&ctx, actor),
            MiningState::Cooldown(5),
            &format!("creative break server block={block}"),
        );
        assert_mining_bit_equal(
            client.predicted_mining(),
            MiningState::Cooldown(5),
            &format!("creative break client block={block}"),
        );

        if test_release {
            let mut rt = ctx.read().runtime(actor).unwrap().clone();
            rt.controls = Some(release);
            ctx.stage(RuleEffect::Runtime(rt)).unwrap();
            server_mining::run(&mut ctx, call).unwrap();
            client.begin_frame();
            client.admit_through(2).unwrap();
            client
                .predict_world(2, release, &world, Dimension::OVERWORLD)
                .unwrap();
            assert_mining_bit_equal(
                server_mining_state(&ctx, actor),
                MiningState::Idle,
                "creative release server",
            );
            assert_mining_bit_equal(
                client.predicted_mining(),
                MiningState::Idle,
                "creative release client",
            );
        } else {
            for (seq, expected) in [
                (2u64, MiningState::Cooldown(4)),
                (3, MiningState::Cooldown(3)),
                (4, MiningState::Cooldown(2)),
                (5, MiningState::Cooldown(1)),
                (6, MiningState::Idle),
            ] {
                server_mining::run(&mut ctx, call).unwrap();
                client.begin_frame();
                client.admit_through(seq).unwrap();
                client
                    .predict_world(seq, hold, &world, Dimension::OVERWORLD)
                    .unwrap();
                assert_mining_bit_equal(
                    server_mining_state(&ctx, actor),
                    expected,
                    &format!("creative cooldown server block={block} seq={seq}"),
                );
                assert_mining_bit_equal(
                    client.predicted_mining(),
                    expected,
                    &format!("creative cooldown client block={block} seq={seq}"),
                );
            }
        }
    }

    for (idx, (sword, durability, block)) in [
        (ITEM_DIAMOND_SWORD, 1561u16, STONE),
        (ITEM_DIAMOND_SWORD, 1561, domain::blocks::BEDROCK),
        (ITEM_WOODEN_SWORD, 59, STONE),
        (ITEM_WOODEN_SWORD, 59, domain::blocks::BEDROCK),
    ]
    .into_iter()
    .enumerate()
    {
        let held = stack(sword, 1, durability);
        let cells = vec![(floor, STONE), (target, block)];
        let mut state = AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap();
        let session = state
            .admit(admitted(50 + idx as u8), TransportKind::Memory)
            .unwrap();
        let mut ctx = TickContext::restage_full(&mut state);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = held.clone();
        let actor = setup_server_player(&mut ctx, session, pos, look, true, inv, &cells);
        ctx.set_mining_mode(session, MiningMode::Creative);
        let world = build_world(&cells, 1);
        let epoch = SessionEpoch::try_new(1).unwrap();
        let mut client =
            PredictionReplay::try_new(epoch, ClientLimits::try_new().unwrap()).unwrap();
        client
            .apply_world(
                &ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).unwrap(),
                &client_base(pos, yaw, 0.0, true),
                &world,
            )
            .unwrap();
        client.observe_inventory(&inv_state(0, held.clone(), false));
        client.set_mining_mode(MiningMode::Creative);
        let call = RuleCall {
            phase: RulePhase::MiningStep,
            actor: Some(actor),
            command: None,
            internal: None,
        };

        server_mining::run(&mut ctx, call).unwrap();
        client.begin_frame();
        client.admit_through(1).unwrap();
        client
            .predict_world(1, hold, &world, Dimension::OVERWORLD)
            .unwrap();

        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(block),
            "creative sword {sword} must leave block {block} untouched"
        );
        assert!(ctx.read().drops(chunk_key).is_empty());
        assert_eq!(ctx.read().inventory(actor).unwrap().slots[0], held);
        assert_mining_bit_equal(
            server_mining_state(&ctx, actor),
            MiningState::Idle,
            &format!("creative sword server sword={sword} block={block}"),
        );
        assert_mining_bit_equal(
            client.predicted_mining(),
            MiningState::Idle,
            &format!("creative sword client sword={sword} block={block}"),
        );
        assert_eq!(
            client.projection().unwrap().mining_feedback(),
            MiningFeedback::Idle
        );
    }
}
