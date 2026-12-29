use std::collections::BTreeSet;

use domain::blocks::{
    AIR, BlockId, BlockState, ChestType, Connect4, DIRT, FARMLAND_DRY, FARMLAND_WET, GRASS,
    HorizontalFacing, SAND, STONE, SlabType, StairShape, TORCH_STANDING, VerticalHalf,
    WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, WallSide, state_of,
};
use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_BIRCH_LEAVES, ITEM_CHEST, ITEM_COAL, ITEM_COBBLESTONE_SLAB,
    ITEM_COBBLESTONE_STAIRS, ITEM_COBBLESTONE_WALL, ITEM_EMPTY_BUCKET, ITEM_GLASS_PANE,
    ITEM_IRON_BARS, ITEM_JUNGLE_LEAVES, ITEM_LADDER, ITEM_LEAVES, ITEM_OAK_FENCE,
    ITEM_OAK_FENCE_GATE, ITEM_OAK_SLAB, ITEM_OAK_STAIRS, ITEM_OAK_TRAPDOOR, ITEM_SPRUCE_LEAVES,
    ITEM_STONE, ITEM_SUGAR_CANE, ITEM_WATER_BUCKET, ITEM_WHITE_CARPET,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandRejection, ContainerKind, Dimension, Event, FiniteVec3,
    HeldActions, HotbarSlot, LookAngles, MotionState, MotionStateParts, Movement, PlacementIntent,
    PlayerControl, PlayerControlParts, RejectReason, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, AuthorityInteraction,
    BlockWrite, ChunkKey, ContainerRecord, ContainerSlots, EnvironmentState, InteractionKind,
    InventoryRecord, RuleCall, RuleEffect, RulePhase, RuleReject, RuleTunables, ServerLimits,
    SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::actor_placement::{SpawnColumn, SpawnTier, scan_spawn_column};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::step::feed_fluid_schedule;
use server::core::world::ReadyChunk;
use server::rules::fluids::{self, FluidSchedule};
use server::rules::{
    harvest, player_motion, player_survival, random_blocks, supports, world_mutation,
};
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind};

const DIM: Dimension = Dimension::OVERWORLD;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn login(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    admit_login(inbound).unwrap()
}

fn env_with_seed_tick(seed: i64, next_tick: u64) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick,
        world_time: 6000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn chunk_key() -> ChunkKey {
    ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    }
}

fn make_chunk(cells: &[(BlockPos, u16)]) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: 0,
            palette: vec![],
            packed: vec![],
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
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let index = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
        sections[section].packed[index / 4] &= !(0x7fffu64 << ((index % 4) * 15));
        sections[section].packed[index / 4] |= u64::from(block) << ((index % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn setup_world(ctx: &mut TickContext<'_>, cells: &[(BlockPos, u16)]) {
    ctx.stage(RuleEffect::Environment(env_with_seed_tick(7, 1)))
        .unwrap();
    ctx.preload_ready_chunk(ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(cells)).unwrap());
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

fn spawn_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    pos: [f32; 3],
    look: LookAngles,
    held_item: u16,
    count: u8,
) -> ActorKey {
    let actor = ActorKey::Player(session);
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            DIM,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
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
                player_id: storage::PlayerId::from_bytes(id),
                revision: 1,
                display_name: "Aqua".into(),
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
                armor: [ItemStack::default(); 4],
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        key: actor,
        controls: None,
        locomotion: domain::LocomotionState::default(),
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
        drag: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.selected = HotbarSlot::new(0).unwrap();
    if held_item != 0 {
        inv.slots[0] = ItemStack {
            item: held_item,
            count,
            durability: domain::durability_max(held_item).unwrap_or(0),
        };
    }
    ctx.preload_inventory(actor, inv);
    actor
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = f64::from(target[0] - eye[0]);
    let dy = f64::from(target[1] - eye[1]);
    let dz = f64::from(target[2] - eye[2]);
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz) as f32, dy.atan2(horiz) as f32).unwrap()
}

fn set_block(ctx: &mut TickContext<'_>, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(DIM, pos).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(obs, block).unwrap()],
        )
        .unwrap();
}

fn run_support(ctx: &mut TickContext<'_>) {
    supports::run(
        ctx,
        RuleCall {
            phase: RulePhase::Support,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .unwrap();
}

fn place_from(ctx: &mut TickContext<'_>, actor: ActorKey, look: LookAngles) {
    let resolved = resolve_place(
        actor,
        &PlacementIntent::try_new(look, 0).unwrap(),
        &ctx.read(),
    )
    .expect("placement resolves");
    ctx.transaction().try_place(resolved).unwrap();
}

fn mine_from(ctx: &mut TickContext<'_>, actor: ActorKey, look: LookAngles) {
    let ctrl = PlayerControl::new(PlayerControlParts {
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
    });
    let resolved = resolve_mine(actor, &ctrl, &ctx.read())
        .expect("mine resolves")
        .expect("mine hit");
    ctx.transaction().try_mine(resolved).unwrap();
}

fn set_sneaking(ctx: &mut TickContext<'_>, session: SessionKey, look: LookAngles, sneaking: bool) {
    let cmd = domain::CommandEnvelope::try_new(domain::CommandEnvelopeParts {
        tick: ctx.read().tick(),
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::PlayerInput(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look,
            actions: HeldActions {
                primary: false,
                eating: false,
                sprinting: false,
                sneaking,
            },
        })),
    })
    .unwrap();
    player_motion::run(
        ctx,
        RuleCall {
            phase: RulePhase::PlayerCommand,
            actor: None,
            command: Some(&cmd),
            internal: None,
        },
    )
    .unwrap();
}

fn step_fluids(schedule: &mut FluidSchedule, ctx: &mut TickContext<'_>, start: u64, ticks: u64) {
    for tick in start..start + ticks {
        fluids::update(schedule, ctx, tick, 5).unwrap();
    }
}

fn build_floor(x0: i32, x1: i32, z0: i32, z1: i32, y: i32, cells: &mut Vec<(BlockPos, u16)>) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            cells.push((BlockPos::new(x, y, z), STONE));
        }
    }
}

fn commit_live_scene(
    cells: &[(BlockPos, u16)],
    pos: [f32; 3],
    look: LookAngles,
    held_item: u16,
) -> (AuthorityState, SessionKey) {
    let mut state = authority();
    let session = state
        .admit(login(9, "Bucket"), TransportKind::Memory)
        .unwrap();
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        setup_world(&mut ctx, cells);
        spawn_player(&mut ctx, session, pos, look, held_item, 1);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 64, 1_048_576).unwrap();
    (state, session)
}

fn submit_and_tick(
    state: &mut AuthorityState,
    session: SessionKey,
    sequence: u64,
    command: Command,
) -> Vec<Event> {
    state
        .submit(session, PlayIntent::Sequenced { sequence, command })
        .unwrap();
    let tick = state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 64, 1_048_576).unwrap();
    tick.events.into_iter().map(|r| r.event().clone()).collect()
}

fn sampled_pos(seed: i64, tick: u64, section: u8) -> BlockPos {
    let cell = random_blocks::sample_cells(seed, tick, chunk_key(), section, 1).unwrap()[0];
    BlockPos::new(
        i32::from(cell & 15),
        -64 + i32::from(section) * 16 + i32::from(cell >> 8),
        i32::from((cell >> 4) & 15),
    )
}

#[test]
fn placement_waterlogs_only_on_water_source_and_refuses_overwrite() {
    let floor = BlockPos::new(5, 63, 5);
    let target = BlockPos::new(5, 64, 5);
    let back_wall = BlockPos::new(5, 64, 6);
    let player_pos = [5.5, 64.0, 2.5];
    let eye = [5.5, 65.62, 2.5];
    let look = look_at(eye, [5.5, 64.4, 6.0]);

    let waterloggable_cases = [
        (ITEM_OAK_STAIRS, BlockId::OakStairs),
        (ITEM_COBBLESTONE_STAIRS, BlockId::CobblestoneStairs),
        (ITEM_OAK_SLAB, BlockId::OakSlab),
        (ITEM_COBBLESTONE_SLAB, BlockId::CobblestoneSlab),
        (ITEM_OAK_FENCE, BlockId::OakFence),
        (ITEM_OAK_TRAPDOOR, BlockId::OakTrapdoor),
        (ITEM_LADDER, BlockId::Ladder),
        (ITEM_CHEST, BlockId::Chest),
        (ITEM_COBBLESTONE_WALL, BlockId::CobblestoneWall),
        (ITEM_GLASS_PANE, BlockId::GlassPane),
        (ITEM_IRON_BARS, BlockId::IronBars),
        (ITEM_LEAVES, BlockId::Leaves),
        (ITEM_BIRCH_LEAVES, BlockId::BirchLeaves),
        (ITEM_SPRUCE_LEAVES, BlockId::SpruceLeaves),
        (ITEM_JUNGLE_LEAVES, BlockId::JungleLeaves),
        (ITEM_ACACIA_LEAVES, BlockId::AcaciaLeaves),
    ];

    for (item, expected_block) in waterloggable_cases {
        for (existing, expect_waterlogged) in [
            (WATER_SOURCE, true),
            (WATER_FALLING, false),
            (WATER_LEVEL_7, false),
        ] {
            let mut auth = authority();
            let session = auth
                .admit(login(1, "Placer"), TransportKind::Memory)
                .unwrap();
            let mut ctx = TickContext::harness_full(&mut auth);
            setup_world(
                &mut ctx,
                &[(floor, STONE), (back_wall, STONE), (target, existing)],
            );
            let actor = spawn_player(&mut ctx, session, player_pos, look, item, 2);
            place_from(&mut ctx, actor, look);
            let placed = ctx.read().block(DIM, target).unwrap();
            let state = state_of(placed).expect("registered placed state");
            assert_eq!(
                state.block(),
                expected_block,
                "item {item} into block {existing}"
            );
            assert_eq!(
                state.is_waterlogged(),
                expect_waterlogged,
                "item {item} into block {existing} expected waterlogged={expect_waterlogged}"
            );
        }
    }

    for (item, expected_block) in [
        (ITEM_OAK_FENCE_GATE, BlockId::OakFenceGate),
        (ITEM_WHITE_CARPET, BlockId::WhiteCarpet),
    ] {
        let mut auth = authority();
        let session = auth.admit(login(2, "Dry"), TransportKind::Memory).unwrap();
        let mut ctx = TickContext::harness_full(&mut auth);
        setup_world(
            &mut ctx,
            &[(floor, STONE), (back_wall, STONE), (target, WATER_SOURCE)],
        );
        let actor = spawn_player(&mut ctx, session, player_pos, look, item, 1);
        place_from(&mut ctx, actor, look);
        let state = state_of(ctx.read().block(DIM, target).unwrap()).unwrap();
        assert_eq!(state.block(), expected_block);
        assert!(!state.is_waterlogged());
    }

    let mut auth = authority();
    let session = auth
        .admit(login(3, "NoOverwrite"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    setup_world(
        &mut ctx,
        &[(floor, STONE), (back_wall, STONE), (target, wet_slab)],
    );
    let over_slab_look = look_at(eye, [5.5, 64.8, 6.0]);
    let actor = spawn_player(&mut ctx, session, player_pos, over_slab_look, ITEM_STONE, 1);
    assert_eq!(
        resolve_place(
            actor,
            &PlacementIntent::try_new(over_slab_look, 0).unwrap(),
            &ctx.read(),
        ),
        Err(RuleReject::Wire(RejectReason::Occupied))
    );
}

#[test]
fn waterlogged_slab_merge_produces_dry_double_slab_and_drains_neighbors() {
    let mut auth = authority();
    let session = auth.admit(login(4, "Slab"), TransportKind::Memory).unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let slab_pos = BlockPos::new(5, 64, 5);
    let flow_pos = BlockPos::new(6, 64, 5);
    let target_slab = BlockPos::new(9, 65, 5);
    let target_wall = BlockPos::new(9, 65, 6);
    let wet_oak_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wet_cobble_slab = BlockState::slab(BlockId::CobblestoneSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let mut cells = Vec::new();
    build_floor(0, 15, 0, 15, 63, &mut cells);
    cells.extend([(slab_pos, wet_oak_slab), (target_wall, STONE)]);
    setup_world(&mut ctx, &cells);

    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(chunk_key(), slab_pos, 0);
    step_fluids(&mut schedule, &mut ctx, 0, 15);
    assert_eq!(ctx.read().block(DIM, flow_pos), Some(WATER_FALLING));

    let eye = [3.5, 65.62, 5.5];
    let hit_top_look = look_at(eye, [5.5, 64.5, 5.5]);
    let actor = spawn_player(
        &mut ctx,
        session,
        [3.5, 64.0, 5.5],
        hit_top_look,
        ITEM_OAK_SLAB,
        2,
    );
    place_from(&mut ctx, actor, hit_top_look);
    let merged = state_of(ctx.read().block(DIM, slab_pos).unwrap()).unwrap();
    assert_eq!(merged.slab_type(), Some(SlabType::Double));
    assert!(!merged.is_waterlogged());

    feed_fluid_schedule(&mut schedule, &ctx, 20);
    step_fluids(&mut schedule, &mut ctx, 20, 80);
    assert_eq!(ctx.read().block(DIM, flow_pos), Some(AIR));

    set_block(&mut ctx, target_slab, wet_cobble_slab);
    let side_eye = [9.5, 65.62, 3.5];
    let side_look = look_at(side_eye, [9.5, 65.8, 6.0]);
    let actor = spawn_player(
        &mut ctx,
        session,
        [9.5, 64.0, 3.5],
        side_look,
        ITEM_COBBLESTONE_SLAB,
        2,
    );
    place_from(&mut ctx, actor, side_look);
    let merged_target = state_of(ctx.read().block(DIM, target_slab).unwrap()).unwrap();
    assert_eq!(merged_target.slab_type(), Some(SlabType::Double));
    assert!(!merged_target.is_waterlogged());
}

#[test]
fn bucket_place_and_collect_waterlog_drain_fallback_and_preserve_chest() {
    let target = BlockPos::new(5, 65, 5);
    let adj = BlockPos::new(5, 65, 4);
    let pos = [5.5, 64.0, 2.5];
    let eye = [5.5, 65.62, 2.5];
    let look_center = look_at(eye, [5.5, 65.25, 5.0]);
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_fence = BlockState::fence(Connect4::NONE).id();
    let wet_fence = BlockState::fence(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let double_slab = BlockState::slab(BlockId::OakSlab, SlabType::Double)
        .unwrap()
        .id();

    // PlaceWater on dry waterloggable block waterlogs in place; CollectWater drains it back.
    let (mut state, session) = commit_live_scene(
        &[(BlockPos::new(5, 64, 5), STONE), (target, dry_slab)],
        pos,
        look_center,
        ITEM_WATER_BUCKET,
    );
    let events = submit_and_tick(&mut state, session, 1, Command::PlaceWater(look_center));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::PlaceBlockSucceeded(_)))
    );
    assert_eq!(
        state.settled_read().unwrap().block(DIM, target),
        Some(wet_slab)
    );
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .inventory(ActorKey::Player(session))
            .unwrap()
            .slots[0]
            .item,
        ITEM_EMPTY_BUCKET
    );

    let events = submit_and_tick(&mut state, session, 2, Command::CollectWater(look_center));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::PlaceBlockSucceeded(_)))
    );
    assert_eq!(
        state.settled_read().unwrap().block(DIM, target),
        Some(dry_slab)
    );
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .inventory(ActorKey::Player(session))
            .unwrap()
            .slots[0]
            .item,
        ITEM_WATER_BUCKET
    );

    // CollectWater on dry waterloggable block refuses NotFluidSource.
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_EMPTY_BUCKET, 1);
        ctx.preload_inventory(ActorKey::Player(session), inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    let events = submit_and_tick(&mut state, session, 3, Command::CollectWater(look_center));
    assert!(
        events.contains(&Event::CommandRejected(CommandRejection::new(
            3,
            RejectReason::NotFluidSource,
        )))
    );

    // PlaceWater on dry waterloggable block with empty bucket refuses BucketMismatch.
    let events = submit_and_tick(&mut state, session, 4, Command::PlaceWater(look_center));
    assert!(
        events.contains(&Event::CommandRejected(CommandRejection::new(
            4,
            RejectReason::BucketMismatch,
        )))
    );

    // PlaceWater on already-waterlogged slab falls back to adjacent cell (AIR -> WATER_SOURCE;
    // dry fence -> waterlogged fence; occupied -> Occupied). Aim at x=5.15 so the ray clears
    // center-post occupants (fence/torch at 5.375..5.625) in adj and strikes target's NegZ face.
    let fallback_pos = [5.15, 64.0, 2.5];
    let fallback_look = look_at([5.15, 65.62, 2.5], [5.15, 65.25, 5.0]);
    for (adj_before, expected_adj, expected_reject) in [
        (AIR, WATER_SOURCE, None),
        (dry_fence, wet_fence, None),
        (TORCH_STANDING, TORCH_STANDING, Some(RejectReason::Occupied)),
        (WATER_SOURCE, WATER_SOURCE, Some(RejectReason::Occupied)),
        (wet_fence, wet_fence, Some(RejectReason::Occupied)),
    ] {
        let (mut s, sess) = commit_live_scene(
            &[(target, wet_slab), (adj, adj_before)],
            fallback_pos,
            fallback_look,
            ITEM_WATER_BUCKET,
        );
        let ev = submit_and_tick(&mut s, sess, 1, Command::PlaceWater(fallback_look));
        assert_eq!(
            s.settled_read().unwrap().block(DIM, adj),
            Some(expected_adj),
            "adj_before={adj_before}"
        );
        if let Some(reason) = expected_reject {
            assert!(ev.contains(&Event::CommandRejected(CommandRejection::new(1, reason))));
        }
    }

    // PlaceWater on Double slab falls back to adjacent cell (cannot waterlog Double slab).
    // Support also connects the fence south to the Double slab while preserving waterlogged.
    let (mut s, sess) = commit_live_scene(
        &[(target, double_slab), (adj, dry_fence)],
        fallback_pos,
        fallback_look,
        ITEM_WATER_BUCKET,
    );
    submit_and_tick(&mut s, sess, 1, Command::PlaceWater(fallback_look));
    assert_eq!(
        s.settled_read().unwrap().block(DIM, target),
        Some(double_slab)
    );
    let adj_after = state_of(s.settled_read().unwrap().block(DIM, adj).unwrap()).unwrap();
    assert_eq!(adj_after.block(), BlockId::OakFence);
    assert!(adj_after.is_waterlogged());
    assert!(adj_after.connect4().unwrap().has(HorizontalFacing::South));

    // Waterlogging and draining a chest preserves its container slot and items.
    let look_chest = look_at(eye, [5.5, 65.4, 5.0625]);
    let (mut cs, csess) = commit_live_scene(
        &[(BlockPos::new(5, 64, 5), STONE)],
        pos,
        look_chest,
        ITEM_CHEST,
    );
    let mut chest_items = [ItemStack::default(); 27];
    chest_items[0] = stack(ITEM_COAL, 12);
    {
        let mut ctx = TickContext::restage(&mut cs, TickBudget::full());
        let actor = ActorKey::Player(csess);
        let floor_look = look_at(eye, [5.5, 65.0, 5.5]);
        place_from(&mut ctx, actor, floor_look);
        let rec = ctx
            .read()
            .container_at(DIM, target, ContainerKind::Chest)
            .expect("chest allocated");
        ctx.stage(RuleEffect::Container {
            before: rec.clone(),
            after: ContainerRecord {
                slots: ContainerSlots::Chest(chest_items),
                ..rec
            },
        })
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_WATER_BUCKET, 1);
        ctx.preload_inventory(actor, inv);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        cs.commit_residents(residents);
    }
    submit_and_tick(&mut cs, csess, 1, Command::PlaceWater(look_chest));
    let wet_chest = cs.settled_read().unwrap().block(DIM, target).unwrap();
    assert!(state_of(wet_chest).unwrap().is_waterlogged());
    assert_eq!(
        cs.settled_read()
            .unwrap()
            .container_at(DIM, target, ContainerKind::Chest)
            .unwrap()
            .slots,
        ContainerSlots::Chest(chest_items)
    );
    submit_and_tick(&mut cs, csess, 2, Command::CollectWater(look_chest));
    let dry_chest = cs.settled_read().unwrap().block(DIM, target).unwrap();
    assert!(!state_of(dry_chest).unwrap().is_waterlogged());
    assert_eq!(
        cs.settled_read()
            .unwrap()
            .container_at(DIM, target, ContainerKind::Chest)
            .unwrap()
            .slots,
        ContainerSlots::Chest(chest_items)
    );
}

#[test]
fn breaking_and_decay_waterlogged_blocks_restore_water_source() {
    let stair_pos = BlockPos::new(5, 64, 5);
    let chest_pos = BlockPos::new(7, 64, 5);
    let ladder_wall = BlockPos::new(9, 64, 6);
    let ladder_pos = BlockPos::new(9, 64, 5);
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
    let wet_ladder = BlockState::ladder(HorizontalFacing::North)
        .with_waterlogged(true)
        .unwrap()
        .id();

    let mut auth = authority();
    let session = auth
        .admit(login(5, "Breaker"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(5, 63, 5), STONE),
            (BlockPos::new(7, 63, 5), STONE),
            (stair_pos, wet_stair),
            (chest_pos, WATER_SOURCE),
            (ladder_wall, STONE),
            (ladder_pos, wet_ladder),
        ],
    );

    // Mine waterlogged stair -> leaves WATER_SOURCE and drops stair.
    let stair_eye = [5.5, 65.62, 3.5];
    let stair_look = look_at(stair_eye, [5.5, 64.25, 5.0]);
    let actor = spawn_player(&mut ctx, session, [5.5, 64.0, 3.5], stair_look, 0, 0);
    mine_from(&mut ctx, actor, stair_look);
    assert_eq!(ctx.read().block(DIM, stair_pos), Some(WATER_SOURCE));
    assert!(
        ctx.read()
            .drops(chunk_key())
            .iter()
            .any(|d| d.stack.item == ITEM_OAK_STAIRS)
    );

    // Place waterlogged chest, fill with coal, mine it -> leaves WATER_SOURCE + drops chest & coal.
    let chest_eye = [7.5, 65.62, 3.5];
    let chest_place_look = look_at(chest_eye, [7.5, 64.0, 5.5]);
    let actor = spawn_player(
        &mut ctx,
        session,
        [7.5, 64.0, 3.5],
        chest_place_look,
        ITEM_CHEST,
        1,
    );
    place_from(&mut ctx, actor, chest_place_look);
    assert!(
        state_of(ctx.read().block(DIM, chest_pos).unwrap())
            .unwrap()
            .is_waterlogged()
    );
    let rec = ctx
        .read()
        .container_at(DIM, chest_pos, ContainerKind::Chest)
        .unwrap();
    let mut items = [ItemStack::default(); 27];
    items[0] = stack(ITEM_COAL, 4);
    ctx.stage(RuleEffect::Container {
        before: rec.clone(),
        after: ContainerRecord {
            slots: ContainerSlots::Chest(items),
            ..rec
        },
    })
    .unwrap();
    let chest_mine_look = look_at(chest_eye, [7.5, 64.4, 5.0625]);
    let actor = spawn_player(&mut ctx, session, [7.5, 64.0, 3.5], chest_mine_look, 0, 0);
    mine_from(&mut ctx, actor, chest_mine_look);
    assert_eq!(ctx.read().block(DIM, chest_pos), Some(WATER_SOURCE));
    let drop_items: Vec<u16> = ctx
        .read()
        .drops(chunk_key())
        .iter()
        .map(|d| d.stack.item)
        .collect();
    assert!(drop_items.contains(&ITEM_CHEST));
    assert!(drop_items.contains(&ITEM_COAL));

    // Break backing wall behind waterlogged ladder -> leaves WATER_SOURCE + drops ITEM_LADDER.
    set_block(&mut ctx, ladder_wall, AIR);
    run_support(&mut ctx);
    assert_eq!(ctx.read().block(DIM, ladder_pos), Some(WATER_SOURCE));
    assert!(
        ctx.read()
            .drops(chunk_key())
            .iter()
            .any(|d| d.stack.item == ITEM_LADDER)
    );

    // Random-tick decay of waterlogged non-persistent distance-7 leaf leaves WATER_SOURCE
    // both with and without sapling drop.
    let wet_decay_leaf = BlockState::leaves(7, false)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    for want_sapling in [false, true] {
        let (seed, tick, leaf_pos) = (1i64..200)
            .find_map(|s| {
                let p = sampled_pos(s, 1, 8);
                (harvest::leaf_sapling(s, 0, p) == want_sapling).then_some((s, 1u64, p))
            })
            .expect("seed matching sapling roll");
        let mut leaf_auth = authority();
        let mut leaf_ctx = TickContext::harness_full(&mut leaf_auth);
        leaf_ctx
            .stage(RuleEffect::Environment(env_with_seed_tick(seed, tick)))
            .unwrap();
        leaf_ctx.preload_ready_chunk(
            ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(&[(leaf_pos, wet_decay_leaf)]))
                .unwrap(),
        );
        let report = random_blocks::advance(&mut leaf_ctx, &[chunk_key()]).unwrap();
        assert_eq!(report.applied, 1);
        assert_eq!(leaf_ctx.read().block(DIM, leaf_pos), Some(WATER_SOURCE));
        assert_eq!(!leaf_ctx.read().drops(chunk_key()).is_empty(), want_sapling);
    }
}

#[test]
fn state_preservation_across_recomputes_chest_pairing_and_trapdoor_toggle() {
    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);

    let stair_pos = BlockPos::new(2, 64, 5);
    let side_stair_pos = BlockPos::new(2, 64, 6);
    let fence_pos = BlockPos::new(5, 64, 5);
    let wall_pos = BlockPos::new(8, 64, 5);
    let pane_pos = BlockPos::new(11, 64, 5);
    let bars_pos = BlockPos::new(14, 64, 5);

    let wet_stair = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::South,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .with_waterlogged(true)
    .unwrap()
    .id();
    let wet_fence = BlockState::fence(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wet_wall = BlockState::wall(
        true,
        WallSide::None,
        WallSide::None,
        WallSide::None,
        WallSide::None,
    )
    .with_waterlogged(true)
    .unwrap()
    .id();
    let wet_pane = BlockState::glass_pane(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wet_bars = BlockState::iron_bars(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();

    setup_world(
        &mut ctx,
        &[
            (stair_pos, wet_stair),
            (fence_pos, wet_fence),
            (wall_pos, wet_wall),
            (pane_pos, wet_pane),
            (bars_pos, wet_bars),
        ],
    );
    set_block(
        &mut ctx,
        side_stair_pos,
        BlockState::stairs(
            BlockId::OakStairs,
            HorizontalFacing::East,
            VerticalHalf::Bottom,
            StairShape::Straight,
        )
        .unwrap()
        .id(),
    );
    set_block(&mut ctx, BlockPos::new(5, 64, 6), STONE);
    set_block(&mut ctx, BlockPos::new(8, 64, 6), STONE);
    set_block(&mut ctx, BlockPos::new(11, 64, 6), STONE);
    set_block(&mut ctx, BlockPos::new(14, 64, 6), STONE);
    run_support(&mut ctx);

    let stair_after = state_of(ctx.read().block(DIM, stair_pos).unwrap()).unwrap();
    assert_eq!(stair_after.stair_shape(), Some(StairShape::OuterLeft));
    assert!(stair_after.is_waterlogged());

    for (pos, name) in [(fence_pos, "fence"), (pane_pos, "pane"), (bars_pos, "bars")] {
        let st = state_of(ctx.read().block(DIM, pos).unwrap()).unwrap();
        assert!(st.is_waterlogged(), "{name} lost waterlogged");
        assert!(
            st.connect4().unwrap().has(HorizontalFacing::South),
            "{name} failed to connect"
        );
    }
    let wall_after = state_of(ctx.read().block(DIM, wall_pos).unwrap()).unwrap();
    assert!(wall_after.is_waterlogged());
    assert_eq!(
        wall_after.wall_side(HorizontalFacing::South),
        Some(WallSide::Low)
    );

    // Chest pairing (regular & sneak) and unpairing preserve waterlogged flags and items.
    let mut chest_auth = authority();
    let csess = chest_auth
        .admit(login(7, "Chest"), TransportKind::Memory)
        .unwrap();
    let mut cctx = TickContext::harness_full(&mut chest_auth);
    let chest_a = BlockPos::new(8, 64, 8);
    let chest_b = BlockPos::new(7, 64, 8);
    let chest_c = BlockPos::new(9, 64, 8);
    let mut cells = Vec::new();
    build_floor(5, 12, 5, 12, 63, &mut cells);
    cells.extend([(chest_a, WATER_SOURCE), (chest_c, WATER_SOURCE)]);
    setup_world(&mut cctx, &cells);

    let look_north = LookAngles::try_new(std::f32::consts::PI, -0.7).unwrap();
    let actor = spawn_player(
        &mut cctx,
        csess,
        [8.5, 64.0, 6.5],
        look_north,
        ITEM_CHEST,
        4,
    );
    place_from(&mut cctx, actor, look_north);
    let a_state = state_of(cctx.read().block(DIM, chest_a).unwrap()).unwrap();
    assert_eq!(a_state.chest_type(), Some(ChestType::Single));
    assert!(a_state.is_waterlogged());

    let mut a_items = [ItemStack::default(); 27];
    a_items[0] = stack(ITEM_COAL, 7);
    let a_rec = cctx
        .read()
        .container_at(DIM, chest_a, ContainerKind::Chest)
        .unwrap();
    cctx.stage(RuleEffect::Container {
        before: a_rec.clone(),
        after: ContainerRecord {
            slots: ContainerSlots::Chest(a_items),
            ..a_rec
        },
    })
    .unwrap();

    // Pair dry chest B with waterlogged chest A.
    let actor = spawn_player(
        &mut cctx,
        csess,
        [7.5, 64.0, 6.5],
        look_north,
        ITEM_CHEST,
        4,
    );
    place_from(&mut cctx, actor, look_north);
    let a_paired = state_of(cctx.read().block(DIM, chest_a).unwrap()).unwrap();
    let b_paired = state_of(cctx.read().block(DIM, chest_b).unwrap()).unwrap();
    assert_eq!(a_paired.chest_type(), Some(ChestType::Left));
    assert!(a_paired.is_waterlogged());
    assert_eq!(b_paired.chest_type(), Some(ChestType::Right));
    assert!(!b_paired.is_waterlogged());

    // Mine dry chest B -> chest A unpairs to Single and stays waterlogged with items intact.
    let b_mine_look = look_at([7.5, 65.62, 6.5], [7.5, 64.4, 8.0625]);
    let actor = spawn_player(&mut cctx, csess, [7.5, 64.0, 6.5], b_mine_look, 0, 0);
    mine_from(&mut cctx, actor, b_mine_look);
    run_support(&mut cctx);
    let a_unpaired = state_of(cctx.read().block(DIM, chest_a).unwrap()).unwrap();
    assert_eq!(a_unpaired.chest_type(), Some(ChestType::Single));
    assert!(a_unpaired.is_waterlogged());
    assert_eq!(
        cctx.read()
            .container_at(DIM, chest_a, ContainerKind::Chest)
            .unwrap()
            .slots,
        ContainerSlots::Chest(a_items)
    );

    // Sneak-place chest C in WATER_SOURCE against waterlogged chest A -> both waterlogged.
    let sneak_look = look_at([11.5, 65.62, 8.5], [8.9375, 64.4, 8.5]);
    let actor = spawn_player(
        &mut cctx,
        csess,
        [11.5, 64.0, 8.5],
        sneak_look,
        ITEM_CHEST,
        2,
    );
    set_sneaking(&mut cctx, csess, sneak_look, true);
    place_from(&mut cctx, actor, sneak_look);
    assert!(
        state_of(cctx.read().block(DIM, chest_a).unwrap())
            .unwrap()
            .is_waterlogged()
    );
    assert!(
        state_of(cctx.read().block(DIM, chest_c).unwrap())
            .unwrap()
            .is_waterlogged()
    );

    // Trapdoor toggle preserves waterlogged and lets water flow out through opened bottom face.
    let mut trap_auth = authority();
    let tsess = trap_auth
        .admit(login(8, "Trap"), TransportKind::Memory)
        .unwrap();
    let mut tctx = TickContext::harness_full(&mut trap_auth);
    let trap_pos = BlockPos::new(5, 65, 5);
    let below_trap = BlockPos::new(5, 64, 5);
    let wet_closed_trap =
        BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false)
            .with_waterlogged(true)
            .unwrap()
            .id();
    setup_world(
        &mut tctx,
        &[
            (trap_pos, wet_closed_trap),
            (BlockPos::new(4, 65, 5), STONE),
            (BlockPos::new(6, 65, 5), STONE),
            (BlockPos::new(5, 65, 4), STONE),
            (BlockPos::new(5, 65, 6), STONE),
            (BlockPos::new(5, 63, 5), STONE),
        ],
    );
    let mut sched = FluidSchedule::new();
    sched.enqueue_fluid(chunk_key(), trap_pos, 0);
    step_fluids(&mut sched, &mut tctx, 0, 15);
    assert_eq!(tctx.read().block(DIM, below_trap), Some(AIR));

    let toggle_look = look_at([5.5, 67.62, 5.5], [5.5, 65.1, 5.5]);
    spawn_player(&mut tctx, tsess, [5.5, 66.0, 5.5], toggle_look, 0, 0);
    world_mutation::run(
        &mut tctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: Some(&AuthorityInteraction {
                session: tsess,
                kind: InteractionKind::Door,
                look: toggle_look,
                sequence: 1,
            }),
        },
    )
    .unwrap();
    let toggled = state_of(tctx.read().block(DIM, trap_pos).unwrap()).unwrap();
    assert_eq!(toggled.open(), Some(true));
    assert!(toggled.is_waterlogged());

    feed_fluid_schedule(&mut sched, &tctx, 20);
    assert_eq!(sched.fluid_due(DIM, trap_pos), Some(20));
    step_fluids(&mut sched, &mut tctx, 20, 15);
    assert_eq!(tctx.read().block(DIM, below_trap), Some(WATER_FALLING));
}

#[test]
fn directional_fluid_flow_no_flowing_waterlog_and_infinite_source_conversion() {
    // 1. Waterlogged bottom slab blocks Down and flows out all 4 horizontal sides.
    let mut slab_cells = Vec::new();
    build_floor(2, 8, 2, 8, 65, &mut slab_cells);
    slab_cells.retain(|(p, _)| *p != BlockPos::new(5, 65, 5));
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let center = BlockPos::new(5, 66, 5);
    slab_cells.push((center, wet_slab));
    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(&mut ctx, &slab_cells);
    let mut sched = FluidSchedule::new();
    sched.enqueue_fluid(chunk_key(), center, 0);
    step_fluids(&mut sched, &mut ctx, 0, 15);
    assert_eq!(ctx.read().block(DIM, BlockPos::new(5, 65, 5)), Some(AIR));
    for side in [(6, 66, 5), (4, 66, 5), (5, 66, 6), (5, 66, 4)] {
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(side.0, side.1, side.2)),
            Some(WATER_FALLING),
            "slab side {side:?}"
        );
    }

    // 2. Waterlogged straight stairs (North, Bottom) blocks Down & North, flows South/East/West.
    let mut stair_cells = Vec::new();
    build_floor(2, 8, 2, 8, 65, &mut stair_cells);
    stair_cells.retain(|(p, _)| *p != BlockPos::new(5, 65, 5));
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
    stair_cells.push((center, wet_stair));
    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(&mut ctx, &stair_cells);
    let mut sched = FluidSchedule::new();
    sched.enqueue_fluid(chunk_key(), center, 0);
    step_fluids(&mut sched, &mut ctx, 0, 15);
    assert_eq!(ctx.read().block(DIM, BlockPos::new(5, 65, 5)), Some(AIR));
    assert_eq!(ctx.read().block(DIM, BlockPos::new(5, 66, 4)), Some(AIR));
    for open_side in [(5, 66, 6), (6, 66, 5), (4, 66, 5)] {
        assert_eq!(
            ctx.read()
                .block(DIM, BlockPos::new(open_side.0, open_side.1, open_side.2)),
            Some(WATER_FALLING),
            "stair open side {open_side:?}"
        );
    }

    // 3. Flowing water does NOT waterlog dry stairs, slabs, or fences.
    let dry_stair = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::South,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .id();
    let dry_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let dry_fence = BlockState::fence(Connect4::NONE).id();
    let mut flow_cells = Vec::new();
    build_floor(2, 8, 2, 8, 63, &mut flow_cells);
    let src = BlockPos::new(5, 64, 5);
    flow_cells.extend([
        (src, WATER_SOURCE),
        (BlockPos::new(6, 64, 5), dry_stair),
        (BlockPos::new(4, 64, 5), dry_slab),
        (BlockPos::new(5, 64, 6), dry_fence),
    ]);
    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(&mut ctx, &flow_cells);
    let mut sched = FluidSchedule::new();
    sched.enqueue_fluid(chunk_key(), src, 0);
    step_fluids(&mut sched, &mut ctx, 0, 20);
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(6, 64, 5)),
        Some(dry_stair)
    );
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(4, 64, 5)),
        Some(dry_slab)
    );
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(5, 64, 6)),
        Some(dry_fence)
    );

    // 4. Two adjacent sources + solid below waterlog dry waterloggable block (zero drops);
    //    without solid below it stays dry; waterlogged blocks count as sources too.
    let wet_fence = BlockState::fence(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let mid = BlockPos::new(5, 64, 5);
    let left = BlockPos::new(4, 64, 5);
    let right = BlockPos::new(6, 64, 5);
    for (src_block, mid_before, floor_below, expected_mid) in [
        (WATER_SOURCE, dry_fence, STONE, wet_fence),
        (WATER_SOURCE, dry_fence, AIR, dry_fence),
        (wet_fence, AIR, STONE, WATER_SOURCE),
        (wet_fence, dry_slab, STONE, wet_slab),
    ] {
        let mut cells = Vec::new();
        build_floor(3, 7, 4, 6, 63, &mut cells);
        if floor_below == AIR {
            cells.retain(|(p, _)| *p != BlockPos::new(5, 63, 5));
        }
        cells.extend([
            (left, src_block),
            (right, src_block),
            (mid, mid_before),
            (BlockPos::new(5, 64, 4), STONE),
            (BlockPos::new(5, 64, 6), STONE),
            (BlockPos::new(3, 64, 5), STONE),
            (BlockPos::new(7, 64, 5), STONE),
            (BlockPos::new(4, 64, 4), STONE),
            (BlockPos::new(4, 64, 6), STONE),
            (BlockPos::new(6, 64, 4), STONE),
            (BlockPos::new(6, 64, 6), STONE),
        ]);
        let mut auth = authority();
        let mut ctx = TickContext::harness_full(&mut auth);
        setup_world(&mut ctx, &cells);
        let mut sched = FluidSchedule::new();
        sched.enqueue_fluid(chunk_key(), left, 0);
        sched.enqueue_fluid(chunk_key(), right, 0);
        step_fluids(&mut sched, &mut ctx, 0, 20);
        assert_eq!(
            ctx.read().block(DIM, mid),
            Some(expected_mid),
            "src={src_block} mid_before={mid_before} floor={floor_below}"
        );
        assert!(ctx.read().drops(chunk_key()).is_empty());
    }
}

#[test]
fn world_ecology_spawn_tier_and_section_has_fluid_with_waterlogged_only_section() {
    let wet_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_fence = BlockState::fence(Connect4::NONE).id();
    let wet_fence = BlockState::fence(Connect4::NONE)
        .with_waterlogged(true)
        .unwrap()
        .id();

    // 1. Farmland hydrates near ONLY a waterlogged slab, and grass decays directly under one.
    let (tick, farm_pos) = (1u64..512)
        .find_map(|t| {
            let p = sampled_pos(7, t, 8);
            ((2..=11).contains(&p.x()) && (2..=11).contains(&p.z()) && p.y() == 64)
                .then_some((t, p))
        })
        .expect("sample y=64");
    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);
    ctx.stage(RuleEffect::Environment(env_with_seed_tick(7, tick)))
        .unwrap();
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            chunk_key(),
            1,
            1,
            make_chunk(&[
                (farm_pos, FARMLAND_DRY),
                (BlockPos::new(farm_pos.x() + 3, 64, farm_pos.z()), wet_slab),
            ]),
        )
        .unwrap(),
    );
    random_blocks::advance(&mut ctx, &[chunk_key()]).unwrap();
    assert_eq!(ctx.read().block(DIM, farm_pos), Some(FARMLAND_WET));

    let mut auth = authority();
    let mut ctx = TickContext::harness_full(&mut auth);
    ctx.stage(RuleEffect::Environment(env_with_seed_tick(7, tick)))
        .unwrap();
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            chunk_key(),
            1,
            1,
            make_chunk(&[
                (farm_pos, GRASS),
                (BlockPos::new(farm_pos.x(), 65, farm_pos.z()), wet_slab),
            ]),
        )
        .unwrap(),
    );
    random_blocks::advance(&mut ctx, &[chunk_key()]).unwrap();
    assert_eq!(ctx.read().block(DIM, farm_pos), Some(DIRT));

    // 2. Sugar cane accepts waterlogged fence as hydration and pops when drained.
    let mut auth = authority();
    let session = auth
        .admit(login(10, "Farmer"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let sand = BlockPos::new(5, 64, 5);
    let cane = BlockPos::new(5, 65, 5);
    let fence = BlockPos::new(6, 64, 5);
    setup_world(&mut ctx, &[(sand, SAND), (fence, wet_fence)]);
    let look = look_at([5.5, 66.62, 3.5], [5.5, 65.0, 5.5]);
    let actor = spawn_player(
        &mut ctx,
        session,
        [5.5, 65.0, 3.5],
        look,
        ITEM_SUGAR_CANE,
        1,
    );
    place_from(&mut ctx, actor, look);
    assert_eq!(
        state_of(ctx.read().block(DIM, cane).unwrap()).map(BlockState::block),
        Some(BlockId::SugarCane)
    );
    set_block(&mut ctx, fence, dry_fence);
    run_support(&mut ctx);
    assert_eq!(ctx.read().block(DIM, cane), Some(AIR));
    assert!(
        ctx.read()
            .drops(chunk_key())
            .iter()
            .any(|d| d.stack.item == ITEM_SUGAR_CANE)
    );

    // 3. Committed waterlogged-only section (NO pure water, NO staged block overlays):
    //    verifies ReadyChunk::section_has_fluid for player oxygen, fall reset, fluid rescan,
    //    and spawn tier classification.
    let wet_open_trap = BlockState::trapdoor(HorizontalFacing::South, VerticalHalf::Bottom, true)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let dry_open_trap =
        BlockState::trapdoor(HorizontalFacing::South, VerticalHalf::Bottom, true).id();
    let floor = BlockPos::new(5, 63, 5);
    let foot = BlockPos::new(5, 64, 5);
    let head = BlockPos::new(5, 65, 5);

    let mut auth = authority();
    let session = auth
        .admit(login(11, "Diver"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(
        &mut ctx,
        &[(floor, STONE), (foot, wet_open_trap), (head, wet_open_trap)],
    );
    assert!(!world::is_climbable_at(wet_open_trap, STONE));

    // Spawn scan treats standing in waterlogged open trapdoor as Submerged, never Dry.
    let spawn = scan_spawn_column(&ctx.read(), DIM, SpawnColumn { x: 5, z: 5 }, 1.62).unwrap();
    assert_eq!(spawn.site.map(|s| s.tier), Some(SpawnTier::Submerged));

    // Active fluid rescan discovers waterlogged blocks in a waterlogged-only section.
    let mut rescan_sched = FluidSchedule::new();
    let scope = BTreeSet::from([chunk_key()]);
    let rescan_report =
        fluids::rescan_active_chunks(&mut rescan_sched, &mut ctx, &scope, 0, 5).unwrap();
    assert!(
        rescan_report.applied >= 2,
        "rescan must enqueue waterlogged cells in waterlogged-only section"
    );

    // Player oxygen drains and fall_distance resets to 0.0 inside waterlogged-only section.
    let look = LookAngles::try_new(0.0, 0.0).unwrap();
    let actor = spawn_player(&mut ctx, session, [5.5, 64.0, 5.5], look, 0, 0);
    let mut rt = ctx.read().runtime(actor).unwrap().clone();
    rt.fall_distance = 8.0;
    ctx.stage(RuleEffect::Runtime(rt)).unwrap();

    player_survival::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PlayerPrePhysicsOxygen,
            actor: Some(actor),
            command: None,
            internal: None,
        },
    )
    .unwrap();
    assert_eq!(ctx.read().runtime(actor).unwrap().air_supply, 299);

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
    assert_eq!(ctx.read().runtime(actor).unwrap().fall_distance, 0.0);

    // After draining both waterlogged trapdoors and committing ReadyChunk (no staged overlays),
    // section_has_fluid drops back to false and oxygen refills.
    let mut dry_auth = authority();
    let dsess = dry_auth
        .admit(login(12, "DryDiver"), TransportKind::Memory)
        .unwrap();
    {
        let mut dctx = TickContext::restage(&mut dry_auth, TickBudget::full());
        setup_world(
            &mut dctx,
            &[(floor, STONE), (foot, wet_open_trap), (head, wet_open_trap)],
        );
        set_block(&mut dctx, foot, dry_open_trap);
        set_block(&mut dctx, head, dry_open_trap);
        let residents = dctx.resident_snapshot();
        drop(dctx);
        dry_auth.commit_residents(residents);
    }
    let mut dctx = TickContext::restage(&mut dry_auth, TickBudget::full());
    let dactor = spawn_player(&mut dctx, dsess, [5.5, 64.0, 5.5], look, 0, 0);
    let mut drt = dctx.read().runtime(dactor).unwrap().clone();
    drt.air_supply = 200;
    dctx.stage(RuleEffect::Runtime(drt)).unwrap();
    player_survival::run(
        &mut dctx,
        RuleCall {
            phase: RulePhase::PlayerPrePhysicsOxygen,
            actor: Some(dactor),
            command: None,
            internal: None,
        },
    )
    .unwrap();
    assert!(dctx.read().runtime(dactor).unwrap().air_supply > 200);
}
