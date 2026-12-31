use std::collections::{BTreeMap, BTreeSet};

use domain::blocks::{
    AIR, Axis, BASALT, BLUE_ICE, BlockId, BlockState, CACTUS, COBBLESTONE, FIRE, HorizontalFacing,
    LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE, OAK_FENCE, OAK_LOG, OAK_PLANKS, OBSIDIAN, SAND,
    SOUL_SOIL, STONE, SlabType, StairShape, VerticalHalf, WATER_FALLING, WATER_SOURCE, WHITE_WOOL,
    state_of,
};
use domain::items::{
    ITEM_BASALT, ITEM_BLUE_ICE, ITEM_DIAMOND_PICKAXE, ITEM_EMPTY_BUCKET, ITEM_IRON_PICKAXE,
    ITEM_LAVA_BUCKET, ITEM_OBSIDIAN, ITEM_SOUL_SOIL, ITEM_STONE_PICKAXE,
};
use domain::{
    BlockPos, ChatIntent, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CommandText,
    Dimension, Event, FiniteVec3, HeldActions, LookAngles, MotionState, MotionStateParts, Movement,
    PlacementIntent, PlayerControl, PlayerControlParts, PlayerId, RejectReason, SurvivalState,
    SurvivalStateParts, Weather,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, BlockWrite, ChunkKey, EnvironmentState,
    InventoryRecord, RuleCall, RuleEffect, RulePhase, RuleTunables, RuleTunablesParts,
    ServerLimits, SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::step;
use server::core::world::ReadyChunk;
use server::rules::fluids::{self, FluidSchedule};
use server::rules::{player_survival, random_blocks, supports, tools};
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn env_with(tick: u64, attempts: u8, world_time: u64) -> EnvironmentState {
    let defaults = RuleTunables::source_defaults();
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: defaults.physics(),
        eating_ticks: defaults.eating_ticks(),
        furnace_burn_ticks: defaults.furnace_burn_ticks(),
        furnace_smelt_ticks: defaults.furnace_smelt_ticks(),
        fluid_delay: 5,
        random_attempts: attempts,
        interaction_reach: 6.0,
        eye_height: defaults.eye_height(),
        drop_pickup_delay_ticks: defaults.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: defaults.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: defaults.drop_lifetime_ticks(),
    })
    .unwrap();
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables,
    }
}

fn chunk_key(dim: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: dim,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn make_chunk(cells: &[(BlockPos, u16)]) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: Vec::new(),
            packed: Vec::new(),
        };
        24
    ];
    for &(pos, block) in cells {
        let section = ((pos.y() + 64) / 16) as usize;
        if sections[section].kind == StorageKind::Single {
            sections[section] = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: Vec::new(),
                packed: vec![0; 1024],
            };
        }
        let idx = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[section].packed[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}

fn preload_cells(ctx: &mut TickContext<'_>, dim: Dimension, cells: &[(BlockPos, u16)]) {
    let mut by_chunk: BTreeMap<ChunkPos, Vec<(BlockPos, u16)>> = BTreeMap::new();
    for &(pos, block) in cells {
        by_chunk
            .entry(ChunkPos::new(pos.x() >> 4, pos.z() >> 4))
            .or_default()
            .push((pos, block));
    }
    for (pos, chunk_cells) in by_chunk {
        let key = ChunkKey {
            dimension: dim,
            pos,
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&chunk_cells)).unwrap());
    }
}

fn build_floor(x0: i32, x1: i32, z0: i32, z1: i32, y: i32, cells: &mut Vec<(BlockPos, u16)>) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            cells.push((BlockPos::new(x, y, z), STONE));
        }
    }
}

fn set_block(ctx: &mut TickContext<'_>, dim: Dimension, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(dim, pos).unwrap();
    let write = BlockWrite::try_new(obs, block).unwrap();
    ctx.transaction()
        .try_system(SystemRule::Fluid, vec![write])
        .unwrap();
}

fn player_actor(
    session: SessionKey,
    dimension: Dimension,
    position: [f32; 3],
    look: LookAngles,
    health: f32,
) -> ActorRecord {
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        dimension,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        look,
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            hunger: 20,
            oxygen: 300,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(id),
            revision: 1,
            display_name: "LavaTester".to_owned(),
            current: PlayerLocation {
                dimension: i32::from(dimension.get()),
                position,
            },
            yaw: look.yaw(),
            pitch: look.pitch(),
            safe: None,
            inventory: storage::Inventory::default(),
            health,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: std::array::from_fn(|_| ItemStack::default()),
        }),
    )
    .unwrap()
}

fn admit_session(state: &mut AuthorityState, tag: u8) -> SessionKey {
    let id = PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, tag])
        .unwrap();
    let start = LoginStart::new(id, "LavaPlayer", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn primary_control(look: LookAngles) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn admit_active_player(
    state: &mut AuthorityState,
    tag: u8,
    position: [f32; 3],
    look: LookAngles,
) -> SessionKey {
    let session = admit_session(state, tag);
    let mut ctx = TickContext::restage_full(state);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        Dimension::OVERWORLD,
        position,
        look,
        20.0,
    )))
    .unwrap();
    ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
    session
}

fn tool_envelope(session: SessionKey, sequence: u64, command: Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence,
        arrival_index: 0,
        command,
    })
    .unwrap()
}

fn tool_call(envelope: &CommandEnvelope) -> RuleCall<'_> {
    RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: Some(envelope),
        internal: None,
    }
}

fn support_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Support,
        actor: None,
        command: None,
        internal: None,
    }
}

#[test]
fn overworld_lava_flows_three_blocks_every_30_ticks_without_infinite_source_and_drains() {
    let dim = Dimension::OVERWORLD;
    let mut cells = Vec::new();
    build_floor(0, 12, 0, 12, 9, &mut cells);
    let source = BlockPos::new(6, 10, 6);
    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    preload_cells(&mut ctx, dim, &cells);

    set_block(&mut ctx, dim, source, LAVA_SOURCE);
    let mut schedule = FluidSchedule::new();
    step::feed_fluid_schedule(&mut schedule, &ctx, 0, 5);
    assert_eq!(schedule.fluid_due(dim, source), Some(30));

    for tick in 0..30u64 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(ctx.read().block(dim, BlockPos::new(7, 10, 6)), Some(AIR));

    fluids::update(&mut schedule, &mut ctx, 30, 5).unwrap();
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(7, 10, 6)),
        Some(BlockState::lava(2).unwrap().id())
    );
    assert_eq!(ctx.read().block(dim, BlockPos::new(8, 10, 6)), Some(AIR));

    for tick in 31..=150u64 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(schedule.pending_fluid(dim), 0);
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(7, 10, 6)),
        Some(BlockState::lava(2).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(8, 10, 6)),
        Some(BlockState::lava(4).unwrap().id())
    );
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(9, 10, 6)),
        Some(BlockState::lava(6).unwrap().id())
    );
    assert_eq!(ctx.read().block(dim, BlockPos::new(10, 10, 6)), Some(AIR));

    set_block(&mut ctx, dim, source, AIR);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let p = BlockPos::new(source.x() + dx, 10, source.z() + dz);
        schedule.enqueue_fluid(chunk_key(dim, p), p, 180);
    }
    for tick in 180..=450u64 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(schedule.pending_fluid(dim), 0);
    for d in 1..=3 {
        assert_eq!(
            ctx.read().block(dim, BlockPos::new(6 + d, 10, 6)),
            Some(AIR),
            "drained distance {d}"
        );
    }

    let left = BlockPos::new(4, 10, 4);
    let mid = BlockPos::new(5, 10, 4);
    let right = BlockPos::new(6, 10, 4);
    set_block(&mut ctx, dim, left, LAVA_SOURCE);
    set_block(&mut ctx, dim, right, LAVA_SOURCE);
    set_block(&mut ctx, dim, mid, BlockState::lava(2).unwrap().id());
    schedule.enqueue_fluid(chunk_key(dim, mid), mid, 500);
    fluids::update(&mut schedule, &mut ctx, 500, 5).unwrap();
    assert_ne!(
        ctx.read().block(dim, mid),
        Some(LAVA_SOURCE),
        "lava must not form infinite sources"
    );
}

#[test]
fn depths_fast_lava_flows_seven_blocks_every_10_ticks() {
    let dim = Dimension::DEPTHS;
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let source = BlockPos::new(2, 10, 7);
    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    preload_cells(&mut ctx, dim, &cells);

    set_block(&mut ctx, dim, source, LAVA_SOURCE);
    let mut schedule = FluidSchedule::new();
    step::feed_fluid_schedule(&mut schedule, &ctx, 0, 5);
    assert_eq!(schedule.fluid_due(dim, source), Some(10));

    for tick in 0..10u64 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(ctx.read().block(dim, BlockPos::new(3, 10, 7)), Some(AIR));

    fluids::update(&mut schedule, &mut ctx, 10, 5).unwrap();
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(3, 10, 7)),
        Some(LAVA_FALLING)
    );

    for tick in 11..=120u64 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(schedule.pending_fluid(dim), 0);
    for d in 1..=7 {
        assert_eq!(
            ctx.read().block(dim, BlockPos::new(2 + d, 10, 7)),
            Some(BlockState::lava(d as u8).unwrap().id()),
            "depths lava distance {d}"
        );
    }
    assert_eq!(ctx.read().block(dim, BlockPos::new(10, 10, 7)), Some(AIR));
}

#[test]
fn lava_bucket_scoops_source_pours_source_and_rejects_flowing_lava() {
    let dim = Dimension::OVERWORLD;
    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let mut auth = authority();
    let session = admit_session(&mut auth, 1);
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        dim,
        [0.5, 64.0, 0.5],
        look_east,
        20.0,
    )))
    .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 5, 0, 5, 63, &mut cells);
    let lava_pos = BlockPos::new(2, 65, 0);
    let backing = BlockPos::new(3, 65, 0);
    cells.push((lava_pos, LAVA_SOURCE));
    cells.push((backing, STONE));
    preload_cells(&mut ctx, dim, &cells);

    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_EMPTY_BUCKET,
        count: 1,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(actor, inv);

    let scoop = tool_envelope(session, 1, Command::CollectWater(look_east));
    tools::run(&mut ctx, tool_call(&scoop)).unwrap();
    assert_eq!(ctx.read().block(dim, lava_pos), Some(AIR));
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_LAVA_BUCKET
    );

    let pour = tool_envelope(session, 2, Command::PlaceWater(look_east));
    tools::run(&mut ctx, tool_call(&pour)).unwrap();
    assert_eq!(ctx.read().block(dim, lava_pos), Some(LAVA_SOURCE));
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_EMPTY_BUCKET
    );

    let flowing = BlockState::lava(2).unwrap().id();
    set_block(&mut ctx, dim, lava_pos, flowing);
    let bad_scoop = tool_envelope(session, 3, Command::CollectWater(look_east));
    assert!(tools::run(&mut ctx, tool_call(&bad_scoop)).is_err());
    assert_eq!(ctx.read().block(dim, lava_pos), Some(flowing));
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_EMPTY_BUCKET
    );
    drop(ctx);

    let mut wire = authority();
    let wire_session = admit_active_player(&mut wire, 4, [0.5, 64.0, 0.5], look_east);
    let wire_actor = ActorKey::Player(wire_session);
    {
        let mut ctx = TickContext::restage_full(&mut wire);
        let mut wcells = Vec::new();
        build_floor(0, 5, 0, 5, 63, &mut wcells);
        wcells.push((lava_pos, flowing));
        wcells.push((backing, STONE));
        preload_cells(&mut ctx, dim, &wcells);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: ITEM_EMPTY_BUCKET,
            count: 1,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(wire_actor, inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        wire.commit_residents(residents);
    }
    wire.submit(
        wire_session,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::CollectWater(look_east),
        },
    )
    .unwrap();
    let pub_tick = wire.advance_tick_full().unwrap();
    assert!(pub_tick.events.iter().any(|e| matches!(
        e.event(),
        Event::CommandRejected(rejected) if rejected.reason() == RejectReason::NotFluidSource
    )));
}

#[test]
fn water_lava_reactions_cover_stone_obsidian_cobblestone_and_bucket_pour() {
    let dim = Dimension::OVERWORLD;
    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let top_lava = BlockPos::new(2, 11, 2);
    let below_water = BlockPos::new(2, 10, 2);
    cells.extend([
        (top_lava, LAVA_SOURCE),
        (below_water, WATER_SOURCE),
        (BlockPos::new(1, 11, 2), STONE),
        (BlockPos::new(3, 11, 2), STONE),
        (BlockPos::new(2, 11, 1), STONE),
        (BlockPos::new(2, 11, 3), STONE),
    ]);
    preload_cells(&mut ctx, dim, &cells);

    let mut schedule = FluidSchedule::new();
    set_block(&mut ctx, dim, below_water, WATER_SOURCE);
    assert_eq!(fluids::settle_changed_reactions(&mut ctx, None).unwrap(), 0);
    assert_eq!(ctx.read().block(dim, top_lava), Some(LAVA_SOURCE));
    schedule.enqueue_fluid(chunk_key(dim, top_lava), top_lava, 30);
    fluids::update(&mut schedule, &mut ctx, 30, 5).unwrap();
    assert_eq!(ctx.read().block(dim, below_water), Some(STONE));
    assert_eq!(ctx.read().block(dim, top_lava), Some(LAVA_SOURCE));

    let side_lava = BlockPos::new(6, 10, 6);
    set_block(&mut ctx, dim, side_lava, LAVA_SOURCE);
    set_block(&mut ctx, dim, BlockPos::new(7, 10, 6), WATER_SOURCE);
    assert_eq!(fluids::settle_changed_reactions(&mut ctx, None).unwrap(), 1);
    assert_eq!(ctx.read().block(dim, side_lava), Some(OBSIDIAN));

    let under_water_lava = BlockPos::new(6, 10, 9);
    set_block(&mut ctx, dim, under_water_lava, LAVA_SOURCE);
    set_block(&mut ctx, dim, BlockPos::new(6, 11, 9), WATER_SOURCE);
    assert_eq!(fluids::settle_changed_reactions(&mut ctx, None).unwrap(), 1);
    assert_eq!(ctx.read().block(dim, under_water_lava), Some(OBSIDIAN));

    let flow_lava = BlockPos::new(10, 10, 6);
    let flow_water_src = BlockPos::new(12, 10, 6);
    set_block(&mut ctx, dim, flow_lava, BlockState::lava(2).unwrap().id());
    set_block(&mut ctx, dim, flow_water_src, WATER_SOURCE);
    set_block(&mut ctx, dim, BlockPos::new(12, 10, 5), STONE);
    set_block(&mut ctx, dim, BlockPos::new(12, 10, 7), STONE);
    set_block(&mut ctx, dim, BlockPos::new(13, 10, 6), STONE);
    schedule.enqueue_fluid(chunk_key(dim, flow_water_src), flow_water_src, 35);
    fluids::update(&mut schedule, &mut ctx, 35, 5).unwrap();
    assert_eq!(ctx.read().block(dim, flow_lava), Some(COBBLESTONE));
    drop(ctx);

    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let mut live = authority();
    let session = admit_active_player(&mut live, 2, [0.5, 64.0, 0.5], look_east);
    let actor = ActorKey::Player(session);
    {
        let mut ctx = TickContext::restage_full(&mut live);
        let mut live_cells = Vec::new();
        build_floor(0, 6, 0, 6, 63, &mut live_cells);
        live_cells.push((BlockPos::new(3, 65, 0), STONE));
        live_cells.push((BlockPos::new(2, 65, 1), WATER_SOURCE));
        preload_cells(&mut ctx, dim, &live_cells);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: ITEM_LAVA_BUCKET,
            count: 1,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(actor, inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        live.commit_residents(residents);
    }
    live.submit(
        session,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::PlaceWater(look_east),
        },
    )
    .unwrap();
    live.advance_tick_full().unwrap();
    let ctx = TickContext::restage_full(&mut live);
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(2, 65, 0)),
        Some(OBSIDIAN)
    );
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_EMPTY_BUCKET
    );
}

#[test]
fn basalt_generator_reacts_on_soul_soil_and_blue_ice_including_rescan() {
    let dim = Dimension::OVERWORLD;
    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let preloaded_lava = BlockPos::new(2, 10, 2);
    cells.extend([
        (BlockPos::new(2, 9, 2), SOUL_SOIL),
        (BlockPos::new(3, 10, 2), BLUE_ICE),
        (preloaded_lava, LAVA_SOURCE),
        (BlockPos::new(1, 10, 2), STONE),
        (BlockPos::new(2, 10, 1), STONE),
        (BlockPos::new(2, 10, 3), STONE),
        (BlockPos::new(2, 11, 2), STONE),
    ]);
    preload_cells(&mut ctx, dim, &cells);

    let mut scope = BTreeSet::new();
    scope.insert(chunk_key(dim, preloaded_lava));
    let mut schedule = FluidSchedule::new();
    let rescan = fluids::rescan_active_chunks(&mut schedule, &mut ctx, &scope, 0, 5).unwrap();
    assert!(rescan.applied >= 1);
    assert_eq!(schedule.fluid_due(dim, preloaded_lava), Some(30));
    fluids::update(&mut schedule, &mut ctx, 30, 5).unwrap();
    assert_eq!(ctx.read().block(dim, preloaded_lava), Some(BASALT));

    let flow_src = BlockPos::new(6, 10, 6);
    let flow_target = BlockPos::new(7, 10, 6);
    set_block(&mut ctx, dim, BlockPos::new(7, 9, 6), SOUL_SOIL);
    set_block(&mut ctx, dim, BlockPos::new(8, 10, 6), BLUE_ICE);
    set_block(&mut ctx, dim, BlockPos::new(5, 10, 6), STONE);
    set_block(&mut ctx, dim, BlockPos::new(6, 10, 5), STONE);
    set_block(&mut ctx, dim, BlockPos::new(6, 10, 7), STONE);
    set_block(&mut ctx, dim, flow_src, LAVA_SOURCE);
    schedule.enqueue_fluid(chunk_key(dim, flow_src), flow_src, 60);
    fluids::update(&mut schedule, &mut ctx, 60, 5).unwrap();
    assert_eq!(ctx.read().block(dim, flow_target), Some(BASALT));

    let no_soul = BlockPos::new(10, 10, 10);
    set_block(&mut ctx, dim, BlockPos::new(11, 10, 10), BLUE_ICE);
    set_block(&mut ctx, dim, no_soul, LAVA_SOURCE);
    let no_ice = BlockPos::new(13, 10, 10);
    set_block(&mut ctx, dim, BlockPos::new(13, 9, 10), SOUL_SOIL);
    set_block(&mut ctx, dim, no_ice, LAVA_SOURCE);
    assert_eq!(fluids::settle_changed_reactions(&mut ctx, None).unwrap(), 0);
    assert_eq!(ctx.read().block(dim, no_soul), Some(LAVA_SOURCE));
    assert_eq!(ctx.read().block(dim, no_ice), Some(LAVA_SOURCE));
}

#[test]
fn lava_random_tick_ignition_and_fire_wash_support_and_instant_mine() {
    let dim = Dimension::OVERWORLD;
    let lava = BlockPos::new(8, 64, 8);
    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 63, &mut cells);
    cells.push((lava, LAVA_SOURCE));
    for dz in -1_i32..=1 {
        for dx in -1_i32..=1 {
            if dx == 0 && dz == 0 {
                continue;
            }
            let block = match (dx + dz).rem_euclid(3) {
                0 => OAK_PLANKS,
                1 => OAK_LOG,
                _ => WHITE_WOOL,
            };
            cells.push((BlockPos::new(lava.x() + dx, 64, lava.z() + dz), block));
        }
    }
    preload_cells(&mut ctx, dim, &cells);

    let key = chunk_key(dim, lava);
    let mut ignited_pos = None;
    for tick in 1..=800u64 {
        ctx.stage(RuleEffect::Environment(env_with(tick, 64, 0)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        for y in 65..=67 {
            for z in 6..=10 {
                for x in 6..=10 {
                    let p = BlockPos::new(x, y, z);
                    if ctx.read().block(dim, p) == Some(FIRE) {
                        ignited_pos = Some(p);
                        break;
                    }
                }
            }
        }
        if ignited_pos.is_some() {
            break;
        }
    }
    assert!(
        ignited_pos.is_some(),
        "lava random ticks must ignite air next to flammable blocks"
    );
    drop(ctx);

    let mut upward_auth = authority();
    let mut upward_ctx = TickContext::harness(&mut upward_auth, TickBudget::full());
    let mut upward_cells = Vec::new();
    build_floor(0, 15, 0, 15, 63, &mut upward_cells);
    upward_cells.push((lava, LAVA_SOURCE));
    for dz in -2_i32..=2 {
        for dx in -2_i32..=2 {
            upward_cells.push((BlockPos::new(lava.x() + dx, 67, lava.z() + dz), OAK_PLANKS));
        }
    }
    preload_cells(&mut upward_ctx, dim, &upward_cells);
    let mut upward_ignited = false;
    for tick in 1..=2000u64 {
        upward_ctx
            .stage(RuleEffect::Environment(env_with(tick, 64, 0)))
            .unwrap();
        random_blocks::advance(&mut upward_ctx, &[key]).unwrap();
        for z in 6..=10 {
            for x in 6..=10 {
                if upward_ctx.read().block(dim, BlockPos::new(x, 66, z)) == Some(FIRE) {
                    upward_ignited = true;
                    break;
                }
            }
        }
        if upward_ignited {
            break;
        }
    }
    assert!(
        upward_ignited,
        "lava random ticks must spread fire upward through air to flammable blocks at y+2"
    );
    drop(upward_ctx);

    let mut stone_auth = authority();
    let mut stone_ctx = TickContext::harness(&mut stone_auth, TickBudget::full());
    let mut roof_cells = Vec::new();
    build_floor(0, 15, 0, 15, 63, &mut roof_cells);
    roof_cells.push((lava, LAVA_SOURCE));
    for x in 6..=10 {
        for z in 6..=10 {
            roof_cells.push((BlockPos::new(x, 65, z), STONE));
            roof_cells.push((BlockPos::new(x, 67, z), OAK_PLANKS));
        }
    }
    preload_cells(&mut stone_ctx, dim, &roof_cells);
    for tick in 1..=400u64 {
        stone_ctx
            .stage(RuleEffect::Environment(env_with(tick, 64, 0)))
            .unwrap();
        random_blocks::advance(&mut stone_ctx, &[key]).unwrap();
    }
    for y in 64..=69 {
        for z in 5..=11 {
            for x in 5..=11 {
                assert_ne!(
                    stone_ctx.read().block(dim, BlockPos::new(x, y, z)),
                    Some(FIRE),
                    "stone roof or non-flammable stone must prevent fire at ({x},{y},{z})"
                );
            }
        }
    }
    drop(stone_ctx);

    let mut fire_auth = authority();
    let session = admit_session(&mut fire_auth, 1);
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness(&mut fire_auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
        .unwrap();
    let mut fcells = Vec::new();
    build_floor(0, 15, 0, 15, 63, &mut fcells);
    let water_src = BlockPos::new(2, 64, 2);
    let washed_fire = BlockPos::new(3, 64, 2);
    let floor_fire = BlockPos::new(6, 65, 6);
    let floor_base = BlockPos::new(6, 64, 6);
    let side_fire = BlockPos::new(10, 66, 10);
    let side_plank = BlockPos::new(11, 66, 10);
    fcells.extend([
        (water_src, WATER_SOURCE),
        (washed_fire, FIRE),
        (BlockPos::new(1, 64, 2), STONE),
        (BlockPos::new(2, 64, 1), STONE),
        (BlockPos::new(2, 64, 3), STONE),
        (floor_base, STONE),
        (floor_fire, FIRE),
        (side_plank, OAK_PLANKS),
        (side_fire, FIRE),
    ]);
    preload_cells(&mut ctx, dim, &fcells);

    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(dim, water_src), water_src, 1);
    fluids::update(&mut schedule, &mut ctx, 1, 5).unwrap();
    assert!(
        ctx.read()
            .block(dim, washed_fire)
            .is_some_and(world::is_water),
        "water must wash fire away"
    );
    assert!(ctx.read().drops(chunk_key(dim, washed_fire)).is_empty());

    set_block(&mut ctx, dim, floor_base, AIR);
    set_block(&mut ctx, dim, side_plank, AIR);
    supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(ctx.read().block(dim, floor_fire), Some(AIR));
    assert_eq!(ctx.read().block(dim, side_fire), Some(AIR));
    assert!(ctx.read().drops(chunk_key(dim, floor_fire)).is_empty());

    let mine_fire = BlockPos::new(4, 64, 4);
    set_block(&mut ctx, dim, mine_fire, FIRE);
    let look_down = LookAngles::try_new(0.0, -1.4).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        dim,
        [4.5, 64.0, 4.5],
        look_down,
        20.0,
    )))
    .unwrap();
    ctx.preload_inventory(actor, InventoryRecord::empty());
    let control = primary_control(look_down);
    let mined = resolve_mine(actor, &control, &ctx.read())
        .unwrap()
        .expect("fire breaks immediately");
    ctx.transaction().try_mine(mined).unwrap();
    assert_eq!(ctx.read().block(dim, mine_fire), Some(AIR));
    assert!(ctx.read().drops(chunk_key(dim, mine_fire)).is_empty());
    assert_eq!(domain::mining::block_mining_spec(FIRE).hardness, 0.0);
}

#[test]
fn lava_and_fire_damage_and_warmth_apply_in_player_survival() {
    let dim = Dimension::OVERWORLD;

    for (block, expected_health) in [(LAVA_SOURCE, 16.0), (LAVA_FALLING, 16.0), (FIRE, 19.0)] {
        let mut auth = authority();
        let session = admit_session(&mut auth, 1);
        let actor = ActorKey::Player(session);
        let post_call = RuleCall {
            phase: RulePhase::PlayerPostPhysics,
            actor: Some(actor),
            command: None,
            internal: None,
        };
        let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
            .unwrap();
        let mut cells = Vec::new();
        build_floor(0, 4, 0, 4, 63, &mut cells);
        cells.push((BlockPos::new(2, 64, 2), block));
        preload_cells(&mut ctx, dim, &cells);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            dim,
            [2.5, 64.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            20.0,
        )))
        .unwrap();
        player_survival::run(&mut ctx, post_call).unwrap();
        let health = match &ctx.read().actor(actor).unwrap().body {
            ActorBody::Player(save) => save.health,
            _ => unreachable!(),
        };
        assert_eq!(health, expected_health, "hazard block {block}");
    }

    let mut ledge_auth = authority();
    let session = admit_session(&mut ledge_auth, 2);
    let actor = ActorKey::Player(session);
    let post_call = RuleCall {
        phase: RulePhase::PlayerPostPhysics,
        actor: Some(actor),
        command: None,
        internal: None,
    };
    let mut ctx = TickContext::harness(&mut ledge_auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 4, 0, 4, 63, &mut cells);
    cells.push((BlockPos::new(2, 64, 2), STONE));
    cells.push((BlockPos::new(3, 64, 2), LAVA_SOURCE));
    preload_cells(&mut ctx, dim, &cells);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        dim,
        [2.85, 65.0, 2.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        20.0,
    )))
    .unwrap();
    player_survival::run(&mut ctx, post_call).unwrap();
    let ledge_health = match &ctx.read().actor(actor).unwrap().body {
        ActorBody::Player(save) => save.health,
        _ => unreachable!(),
    };
    assert_eq!(
        ledge_health, 20.0,
        "ledge next to recessed lava must not burn"
    );

    assert_eq!(
        player_survival::nearby_heat_bonus_c(&ctx.read(), dim, [2.85, 65.0, 2.5]),
        player_survival::LAVA_HEAT_BONUS_C
    );
    assert_eq!(world::block_emission(LAVA_SOURCE), 15);
    assert_eq!(world::block_emission(LAVA_FALLING), 15);
    assert_eq!(world::block_emission(LAVA_LEVEL_7), 15);
}

#[test]
fn give_commands_basalt_axis_placement_and_new_block_mining_drops() {
    let dim = Dimension::OVERWORLD;
    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let mut state = authority();
    let session = admit_active_player(&mut state, 3, [0.5, 64.0, 0.5], look_east);
    let actor = ActorKey::Player(session);
    for cmd in [
        "/give lava_bucket",
        "/give obsidian 4",
        "/give basalt 4",
        "/give soul_soil 4",
        "/give blue_ice 4",
    ] {
        state
            .submit(
                session,
                PlayIntent::Chat(
                    ChatIntent::try_new(CommandText::try_from_canonical(cmd.to_owned()).unwrap())
                        .unwrap(),
                ),
            )
            .unwrap();
    }
    state.advance_tick_full().unwrap();
    let inv = &state.residents().inventories[&actor];
    assert_eq!(inv.slots[0].item, ITEM_LAVA_BUCKET);
    assert_eq!(inv.slots[1].item, ITEM_OBSIDIAN);
    assert_eq!(inv.slots[2].item, ITEM_BASALT);
    assert_eq!(inv.slots[3].item, ITEM_SOUL_SOIL);
    assert_eq!(inv.slots[4].item, ITEM_BLUE_ICE);

    let place_cases = [
        (
            [3.0, 66.0, 4.5],
            LookAngles::try_new(-std::f32::consts::FRAC_PI_2, -0.82).unwrap(),
            BlockPos::new(4, 66, 4),
            BlockState::basalt(Axis::Y).id(),
        ),
        (
            [2.0, 64.0, 4.5],
            LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap(),
            BlockPos::new(3, 65, 4),
            BlockState::basalt(Axis::X).id(),
        ),
        (
            [4.5, 64.0, 2.0],
            LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
            BlockPos::new(4, 65, 3),
            BlockState::basalt(Axis::Z).id(),
        ),
    ];
    for (pos, look, expected_pos, expected_block) in place_cases {
        let mut auth = authority();
        let p_session = admit_session(&mut auth, 5);
        let p_actor = ActorKey::Player(p_session);
        let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
            .unwrap();
        let mut cells = Vec::new();
        build_floor(0, 8, 0, 8, 63, &mut cells);
        cells.push((BlockPos::new(4, 65, 4), STONE));
        preload_cells(&mut ctx, dim, &cells);
        ctx.stage(RuleEffect::Actor(player_actor(
            p_session, dim, pos, look, 20.0,
        )))
        .unwrap();
        let mut p_inv = InventoryRecord::empty();
        p_inv.slots[0] = ItemStack {
            item: ITEM_BASALT,
            count: 4,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(p_actor, p_inv);
        let intent = PlacementIntent::try_new(look, 0).unwrap();
        let resolved = resolve_place(p_actor, &intent, &ctx.read()).unwrap();
        ctx.transaction().try_place(resolved).unwrap();
        assert_eq!(ctx.read().block(dim, expected_pos), Some(expected_block));
    }

    for (item, expected_block) in [
        (ITEM_OBSIDIAN, OBSIDIAN),
        (ITEM_SOUL_SOIL, SOUL_SOIL),
        (ITEM_BLUE_ICE, BLUE_ICE),
    ] {
        let mut auth = authority();
        let p_session = admit_session(&mut auth, 6);
        let p_actor = ActorKey::Player(p_session);
        let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
            .unwrap();
        let mut cells = Vec::new();
        build_floor(0, 8, 0, 8, 63, &mut cells);
        cells.push((BlockPos::new(4, 65, 4), STONE));
        preload_cells(&mut ctx, dim, &cells);
        ctx.stage(RuleEffect::Actor(player_actor(
            p_session,
            dim,
            [2.0, 64.0, 4.5],
            look_east,
            20.0,
        )))
        .unwrap();
        let mut p_inv = InventoryRecord::empty();
        p_inv.slots[0] = ItemStack {
            item,
            count: 1,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(p_actor, p_inv);
        let intent = PlacementIntent::try_new(look_east, 0).unwrap();
        let resolved = resolve_place(p_actor, &intent, &ctx.read()).unwrap();
        ctx.transaction().try_place(resolved).unwrap();
        assert_eq!(
            ctx.read().block(dim, BlockPos::new(3, 65, 4)),
            Some(expected_block)
        );
    }

    let target = BlockPos::new(3, 65, 4);
    let mine_control = primary_control(look_east);
    for (block, tool, expected_drop) in [
        (OBSIDIAN, ITEM_STONE_PICKAXE, None),
        (OBSIDIAN, ITEM_IRON_PICKAXE, None),
        (OBSIDIAN, ITEM_DIAMOND_PICKAXE, Some(ITEM_OBSIDIAN)),
        (BASALT, ITEM_STONE_PICKAXE, Some(ITEM_BASALT)),
        (SOUL_SOIL, ITEM_EMPTY_BUCKET, Some(ITEM_SOUL_SOIL)),
        (BLUE_ICE, ITEM_IRON_PICKAXE, None),
    ] {
        let mut auth = authority();
        let m_session = admit_session(&mut auth, 7);
        let m_actor = ActorKey::Player(m_session);
        let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env_with(1, 0, 0)))
            .unwrap();
        let mut cells = Vec::new();
        build_floor(0, 8, 0, 8, 63, &mut cells);
        cells.push((target, block));
        preload_cells(&mut ctx, dim, &cells);
        ctx.stage(RuleEffect::Actor(player_actor(
            m_session,
            dim,
            [1.0, 64.0, 4.5],
            look_east,
            20.0,
        )))
        .unwrap();
        let mut m_inv = InventoryRecord::empty();
        if tool != ITEM_EMPTY_BUCKET {
            m_inv.slots[0] = ItemStack {
                item: tool,
                count: 1,
                durability: domain::durability_max(tool).unwrap_or(0),
                components: None,
            };
        }
        ctx.preload_inventory(m_actor, m_inv);
        let resolved = resolve_mine(m_actor, &mine_control, &ctx.read())
            .unwrap()
            .expect("mine resolved");
        ctx.transaction().try_mine(resolved).unwrap();
        assert_eq!(ctx.read().block(dim, target), Some(AIR));
        let actual_drop = ctx
            .read()
            .drops(chunk_key(dim, target))
            .first()
            .map(|drop| drop.stack.item);
        assert_eq!(actual_drop, expected_drop, "block {block} with tool {tool}");
    }
}

#[test]
fn lava_reactions_respect_active_fluid_scope() {
    let dim = Dimension::OVERWORLD;

    let mut auth_inactive = authority();
    let inactive_lava = BlockPos::new(16, 10, 3);
    let inactive_basalt_lava = BlockPos::new(18, 10, 3);
    {
        let mut ctx = TickContext::harness_full(&mut auth_inactive);
        let mut cells = Vec::new();
        build_floor(16, 20, 0, 6, 9, &mut cells);
        cells.extend([
            (inactive_lava, LAVA_SOURCE),
            (BlockPos::new(17, 10, 3), WATER_SOURCE),
            (BlockPos::new(18, 9, 3), SOUL_SOIL),
            (inactive_basalt_lava, LAVA_SOURCE),
            (BlockPos::new(19, 10, 3), BLUE_ICE),
        ]);
        preload_cells(&mut ctx, dim, &cells);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        auth_inactive.commit_residents(residents);
    }
    auth_inactive.fluid_schedule_mut().enqueue_fluid(
        chunk_key(dim, inactive_lava),
        inactive_lava,
        0,
    );
    auth_inactive.fluid_schedule_mut().enqueue_fluid(
        chunk_key(dim, inactive_basalt_lava),
        inactive_basalt_lava,
        0,
    );
    auth_inactive.advance_tick_full().unwrap();
    let ctx = TickContext::restage_full(&mut auth_inactive);
    assert_eq!(ctx.read().block(dim, inactive_lava), Some(LAVA_SOURCE));
    assert_eq!(
        ctx.read().block(dim, inactive_basalt_lava),
        Some(LAVA_SOURCE)
    );

    let mut auth_border = authority();
    let mut ctx = TickContext::harness(&mut auth_border, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let border_lava = BlockPos::new(15, 10, 5);
    let outside_water = BlockPos::new(16, 10, 5);
    let mut cells = Vec::new();
    build_floor(14, 17, 4, 6, 9, &mut cells);
    cells.extend([(border_lava, LAVA_SOURCE), (outside_water, WATER_SOURCE)]);
    preload_cells(&mut ctx, dim, &cells);

    let mut schedule = FluidSchedule::new();
    let active_only = BTreeSet::from([chunk_key(dim, border_lava)]);
    fluids::rescan_active_chunks(&mut schedule, &mut ctx, &active_only, 0, 5).unwrap();
    schedule.enqueue_fluid(chunk_key(dim, border_lava), border_lava, 0);
    schedule.enqueue_fluid(chunk_key(dim, outside_water), outside_water, 0);
    fluids::update(&mut schedule, &mut ctx, 0, 5).unwrap();
    assert_eq!(ctx.read().block(dim, border_lava), Some(LAVA_SOURCE));
    assert_eq!(ctx.read().block(dim, outside_water), Some(WATER_SOURCE));
}

#[test]
fn bucket_solidification_runs_before_support_sweep_for_fences_and_cactus() {
    let dim = Dimension::OVERWORLD;
    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let mut live = authority();
    let session = admit_active_player(&mut live, 8, [0.5, 64.0, 0.5], look_east);
    let actor = ActorKey::Player(session);
    let pour_pos = BlockPos::new(2, 65, 0);
    let fence_pos = BlockPos::new(2, 65, -1);
    let cactus_pos = BlockPos::new(2, 65, 1);
    {
        let mut ctx = TickContext::restage_full(&mut live);
        let mut cells = Vec::new();
        build_floor(0, 5, -2, 3, 63, &mut cells);
        cells.extend([
            (BlockPos::new(3, 65, 0), STONE),
            (BlockPos::new(2, 66, 0), WATER_SOURCE),
            (fence_pos, OAK_FENCE),
            (BlockPos::new(2, 64, 1), SAND),
            (cactus_pos, CACTUS),
        ]);
        preload_cells(&mut ctx, dim, &cells);
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: ITEM_LAVA_BUCKET,
            count: 1,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(actor, inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        live.commit_residents(residents);
    }
    live.submit(
        session,
        PlayIntent::Sequenced {
            sequence: 1,
            command: Command::PlaceWater(look_east),
        },
    )
    .unwrap();
    live.advance_tick_full().unwrap();

    let ctx = TickContext::restage_full(&mut live);
    assert_eq!(ctx.read().block(dim, pour_pos), Some(OBSIDIAN));
    let fence_block = ctx.read().block(dim, fence_pos).unwrap();
    let fence_conn = state_of(fence_block)
        .and_then(|s| s.connect4())
        .expect("fence connection");
    assert!(
        fence_conn.has(HorizontalFacing::South),
        "fence north of newly formed obsidian must connect in the same tick"
    );
    assert_eq!(
        ctx.read().block(dim, cactus_pos),
        Some(AIR),
        "cactus beside newly formed obsidian must break in the same tick"
    );
}

#[test]
fn replacing_pending_water_with_lava_resets_deadline_to_lava_delay() {
    let dim = Dimension::OVERWORLD;
    let target = BlockPos::new(4, 10, 4);
    let side = BlockPos::new(5, 10, 4);

    let mut auth_collect = authority();
    let mut ctx = TickContext::harness(&mut auth_collect, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 8, 0, 8, 9, &mut cells);
    preload_cells(&mut ctx, dim, &cells);
    let mut schedule = FluidSchedule::new();

    set_block(&mut ctx, dim, target, WATER_SOURCE);
    step::feed_fluid_schedule(&mut schedule, &ctx, 0, 5);
    assert_eq!(schedule.fluid_due(dim, target), Some(5));

    set_block(&mut ctx, dim, target, AIR);
    step::feed_fluid_schedule(&mut schedule, &ctx, 1, 5);
    assert_eq!(schedule.fluid_due(dim, target), None);

    set_block(&mut ctx, dim, target, LAVA_SOURCE);
    step::feed_fluid_schedule(&mut schedule, &ctx, 2, 5);
    assert_eq!(schedule.fluid_due(dim, target), Some(32));
    for tick in 3..32 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(ctx.read().block(dim, side), Some(AIR));
    fluids::update(&mut schedule, &mut ctx, 32, 5).unwrap();
    assert_eq!(
        ctx.read().block(dim, side),
        Some(BlockState::lava(2).unwrap().id())
    );
    drop(ctx);

    let mut auth_direct = authority();
    let mut ctx = TickContext::harness(&mut auth_direct, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 8, 0, 8, 9, &mut cells);
    preload_cells(&mut ctx, dim, &cells);
    let mut schedule = FluidSchedule::new();

    set_block(&mut ctx, dim, target, WATER_FALLING);
    step::feed_fluid_schedule(&mut schedule, &ctx, 0, 5);
    assert_eq!(schedule.fluid_due(dim, target), Some(5));

    set_block(&mut ctx, dim, target, LAVA_SOURCE);
    step::feed_fluid_schedule(&mut schedule, &ctx, 2, 5);
    assert_eq!(schedule.fluid_due(dim, target), Some(32));
    for tick in 3..32 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).unwrap();
    }
    assert_eq!(ctx.read().block(dim, side), Some(AIR));
    fluids::update(&mut schedule, &mut ctx, 32, 5).unwrap();
    assert_eq!(
        ctx.read().block(dim, side),
        Some(BlockState::lava(2).unwrap().id())
    );
}

#[test]
fn lava_bucket_never_waterlogs_dry_containers_and_places_or_rejects_adjacent() {
    let dim = Dimension::OVERWORLD;
    let look_east = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, 0.0).unwrap();
    let dry_top_slab = BlockState::slab(BlockId::OakSlab, SlabType::Top)
        .unwrap()
        .id();
    let dry_bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let dry_stair = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::West,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .id();
    let hit_pos = BlockPos::new(3, 65, 0);
    let adj_pos = BlockPos::new(2, 65, 0);

    for target_container in [dry_top_slab, dry_stair] {
        let mut live = authority();
        let session = admit_active_player(&mut live, 21, [0.5, 64.0, 0.5], look_east);
        let actor = ActorKey::Player(session);
        {
            let mut ctx = TickContext::restage_full(&mut live);
            let mut cells = Vec::new();
            build_floor(0, 5, 0, 5, 63, &mut cells);
            cells.push((hit_pos, target_container));
            preload_cells(&mut ctx, dim, &cells);
            let mut inv = InventoryRecord::empty();
            inv.slots[0] = ItemStack {
                item: ITEM_LAVA_BUCKET,
                count: 1,
                durability: 0,
                components: None,
            };
            ctx.preload_inventory(actor, inv);
            let residents = ctx.resident_snapshot();
            drop(ctx);
            live.commit_residents(residents);
        }
        live.submit(
            session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::PlaceWater(look_east),
            },
        )
        .unwrap();
        let pub_tick = live.advance_tick_full().unwrap();
        assert!(
            pub_tick
                .events
                .iter()
                .any(|e| matches!(e.event(), Event::PlaceBlockSucceeded(_))),
            "lava bucket should place into adjacent air when aimed at {target_container}"
        );
        let view = live.settled_read().unwrap();
        assert_eq!(view.block(dim, hit_pos), Some(target_container));
        assert_eq!(view.block(dim, adj_pos), Some(LAVA_SOURCE));
        assert_eq!(
            view.inventory(actor).unwrap().slots[0].item,
            ITEM_EMPTY_BUCKET
        );
    }

    for blocked_adj in [dry_bottom_slab, WATER_SOURCE] {
        let mut live = authority();
        let session = admit_active_player(&mut live, 22, [0.5, 64.0, 0.5], look_east);
        let actor = ActorKey::Player(session);
        {
            let mut ctx = TickContext::restage_full(&mut live);
            let mut cells = Vec::new();
            build_floor(0, 5, 0, 5, 63, &mut cells);
            cells.extend([(hit_pos, dry_top_slab), (adj_pos, blocked_adj)]);
            preload_cells(&mut ctx, dim, &cells);
            let mut inv = InventoryRecord::empty();
            inv.slots[0] = ItemStack {
                item: ITEM_LAVA_BUCKET,
                count: 1,
                durability: 0,
                components: None,
            };
            ctx.preload_inventory(actor, inv);
            let residents = ctx.resident_snapshot();
            drop(ctx);
            live.commit_residents(residents);
        }
        live.submit(
            session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::PlaceWater(look_east),
            },
        )
        .unwrap();
        let pub_tick = live.advance_tick_full().unwrap();
        assert!(
            pub_tick.events.iter().any(|e| matches!(
                e.event(),
                Event::CommandRejected(rejected) if rejected.reason() == RejectReason::Occupied
            )),
            "lava bucket must reject Occupied when adjacent cell holds {blocked_adj}"
        );
        let view = live.settled_read().unwrap();
        assert_eq!(view.block(dim, hit_pos), Some(dry_top_slab));
        assert_eq!(view.block(dim, adj_pos), Some(blocked_adj));
        assert_eq!(
            view.inventory(actor).unwrap().slots[0].item,
            ITEM_LAVA_BUCKET
        );
    }
}

#[test]
fn waterlogged_containers_harden_adjacent_lava_without_turning_to_stone_under_lava() {
    let dim = Dimension::OVERWORLD;
    let wet_stair = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .with_waterlogged(true)
    .unwrap()
    .id();
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();

    let mut auth = authority();
    let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env_with(0, 0, 0)))
        .unwrap();
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 9, &mut cells);
    let src_lava = BlockPos::new(2, 10, 2);
    let flow_lava = BlockPos::new(6, 10, 2);
    let top_lava = BlockPos::new(10, 11, 2);
    let under_wet_stair = BlockPos::new(10, 10, 2);
    let spread_lava = BlockPos::new(10, 10, 8);
    let side_dry_slab = BlockPos::new(11, 10, 8);
    cells.extend([
        (top_lava, LAVA_SOURCE),
        (under_wet_stair, wet_stair),
        (BlockPos::new(9, 11, 2), STONE),
        (BlockPos::new(11, 11, 2), STONE),
        (BlockPos::new(10, 11, 1), STONE),
        (BlockPos::new(10, 11, 3), STONE),
        (spread_lava, LAVA_SOURCE),
        (side_dry_slab, dry_slab),
        (BlockPos::new(9, 10, 8), STONE),
        (BlockPos::new(10, 10, 7), STONE),
        (BlockPos::new(10, 10, 9), STONE),
    ]);
    preload_cells(&mut ctx, dim, &cells);

    set_block(&mut ctx, dim, src_lava, LAVA_SOURCE);
    set_block(&mut ctx, dim, BlockPos::new(3, 10, 2), wet_stair);
    set_block(&mut ctx, dim, flow_lava, BlockState::lava(2).unwrap().id());
    set_block(&mut ctx, dim, BlockPos::new(7, 10, 2), wet_slab);
    assert_eq!(fluids::settle_changed_reactions(&mut ctx, None).unwrap(), 2);
    assert_eq!(ctx.read().block(dim, src_lava), Some(OBSIDIAN));
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(3, 10, 2)),
        Some(wet_stair)
    );
    assert_eq!(ctx.read().block(dim, flow_lava), Some(COBBLESTONE));
    assert_eq!(
        ctx.read().block(dim, BlockPos::new(7, 10, 2)),
        Some(wet_slab)
    );

    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(dim, top_lava), top_lava, 30);
    schedule.enqueue_fluid(chunk_key(dim, spread_lava), spread_lava, 30);
    fluids::update(&mut schedule, &mut ctx, 30, 5).unwrap();
    assert_eq!(
        ctx.read().block(dim, under_wet_stair),
        Some(wet_stair),
        "lava flowing downward onto a waterlogged stair must not turn it into stone"
    );
    assert_eq!(ctx.read().block(dim, top_lava), Some(LAVA_SOURCE));
    assert_eq!(
        ctx.read().block(dim, side_dry_slab),
        Some(dry_slab),
        "lava must not overwrite or waterlog an adjacent dry container"
    );
}

#[test]
fn waterlogged_flammable_blocks_do_not_ignite_near_lava() {
    let dim = Dimension::OVERWORLD;
    let lava = BlockPos::new(8, 64, 8);
    let key = chunk_key(dim, lava);
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_leaves = BlockState::leaves(1, true).unwrap().id();
    let wet_leaves = BlockState::leaves(1, true)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();

    let run_ignition = |slab: u16, leaves: u16| -> bool {
        let mut auth = authority();
        let mut ctx = TickContext::harness(&mut auth, TickBudget::full());
        let mut cells = Vec::new();
        build_floor(0, 15, 0, 15, 63, &mut cells);
        cells.push((lava, LAVA_SOURCE));
        for dz in -1_i32..=1 {
            for dx in -1_i32..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let block = if (dx + dz).rem_euclid(2) == 0 {
                    slab
                } else {
                    leaves
                };
                cells.push((BlockPos::new(lava.x() + dx, 64, lava.z() + dz), block));
            }
        }
        preload_cells(&mut ctx, dim, &cells);
        for tick in 1..=800u64 {
            ctx.stage(RuleEffect::Environment(env_with(tick, 64, 0)))
                .unwrap();
            random_blocks::advance(&mut ctx, &[key]).unwrap();
            for y in 65..=67 {
                for z in 6..=10 {
                    for x in 6..=10 {
                        if ctx.read().block(dim, BlockPos::new(x, y, z)) == Some(FIRE) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    };

    assert!(
        run_ignition(dry_slab, dry_leaves),
        "dry oak slabs and oak leaves adjacent to lava must ignite"
    );
    assert!(
        !run_ignition(wet_slab, wet_leaves),
        "waterlogged oak slabs and oak leaves adjacent to lava must not ignite"
    );
}
