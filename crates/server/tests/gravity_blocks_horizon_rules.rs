use domain::blocks::{
    AIR, ANVIL, BLOCK_ID_MAX, BlockId, BlockState, CHEST, CHIPPED_ANVIL, DAMAGED_ANVIL, DANDELION,
    DRAGON_EGG, DripstoneThickness, GRASS, GRAVEL, HorizontalFacing, RED_SAND, SAND, SHORT_GRASS,
    SNOW_LAYER_1, STONE, SlabType, TORCH_STANDING, VerticalDirection, WATER_SOURCE, WHITE_CARPET,
    WHITE_CONCRETE, WHITE_CONCRETE_POWDER, state_of,
};
use domain::items::{
    ITEM_ANVIL, ITEM_CHIPPED_ANVIL, ITEM_DAMAGED_ANVIL, ITEM_DRAGON_EGG, ITEM_GRAVEL,
    ITEM_IRON_HELMET, ITEM_IRON_PICKAXE, ITEM_POINTED_DRIPSTONE, ITEM_RED_SAND, ITEM_SAND,
    ITEM_WHITE_CONCRETE_POWDER,
};
use domain::{
    BlockPos, ChunkPos, Command, Dimension, Event, FallingBlockId, FiniteVec3, HeldActions,
    HostileId, HotbarSlot, LookAngles, MAX_RESIDENT_FALLING_BLOCKS, MotionState, MotionStateParts,
    Movement, PassiveId, PlacementIntent, PlayerControl, PlayerControlParts, RejectReason,
    SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockWrite, ChunkKey,
    EnvironmentState, FallingBlockRecord, HostileAux, InventoryRecord, PassiveAux, Resource,
    RuleCall, RuleEffect, RulePhase, RuleReject, RuleTunables, ServerLimits, SessionKey,
    SleepState, SystemRule, TickBudget, TransportKind,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::ReadyChunk;
use server::rules::{falling_blocks, inventory, supports};
use server::state::{AuthorityState, TickContext};
use storage::{
    Chunk, ContainerSnapshot, HostileMob, ItemStack, PassiveMob, PlayerId as StoredPlayerId,
    PlayerLocation, PlayerSave, StorageKind,
};

const DIM: Dimension = Dimension::OVERWORLD;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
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

fn chunk_key() -> ChunkKey {
    ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    }
}

fn env(seed: i64, next_tick: u64) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick,
        world_time: 18_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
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

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = f64::from(target[0] - eye[0]);
    let dy = f64::from(target[1] - eye[1]);
    let dz = f64::from(target[2] - eye[2]);
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz) as f32, dy.atan2(horiz) as f32).unwrap()
}

fn spawn_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    pos: [f32; 3],
    look: LookAngles,
    held_item: u16,
    count: u8,
    armor: [ItemStack; 4],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    let armor_points = inventory::armor_points(&armor);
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
                armor_points,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Player(PlayerSave {
                player_id: StoredPlayerId::from_bytes(id),
                revision: 1,
                display_name: "Gravity".into(),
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
                armor,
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
    inv.armor = armor;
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

fn spawn_hostile(ctx: &mut TickContext<'_>, raw_id: u64, pos: [f32; 3]) -> ActorKey {
    let id = HostileId::try_new(raw_id).unwrap();
    let key = ActorKey::Hostile(id);
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            key,
            ActorLifecycle::Active,
            DIM,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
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
            ActorBody::Hostile(HostileMob {
                id: raw_id,
                dimension: 0,
                position: pos,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 20.0,
                attack_cooldown: 0,
                hurt_cooldown: 0,
                fire_ticks: 0,
                has_target: false,
                player_id: StoredPlayerId::from_bytes([0; 16]),
                next_repath_ticks: 0,
                no_action_ticks: 0,
                kind: 0,
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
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
        drag: None,
        aux: ActorAux::Hostile(HostileAux::fresh()),
    }))
    .unwrap();
    key
}

fn spawn_cow(ctx: &mut TickContext<'_>, raw_id: u64, pos: [f32; 3]) -> ActorKey {
    let id = PassiveId::try_new(raw_id).unwrap();
    let key = ActorKey::Passive(id);
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            key,
            ActorLifecycle::Active,
            DIM,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).unwrap(),
            SurvivalState::try_new(SurvivalStateParts {
                health: 10,
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Passive(PassiveMob {
                id: raw_id,
                dimension: 0,
                position: pos,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 10.0,
                kind: 0,
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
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
        drag: None,
        aux: ActorAux::Passive(PassiveAux::fresh()),
    }))
    .unwrap();
    key
}

fn live_scene(
    seed: i64,
    cells: &[(BlockPos, u16)],
    player_pos: [f32; 3],
    look: LookAngles,
    held_item: u16,
    count: u8,
    armor: [ItemStack; 4],
) -> (AuthorityState, SessionKey) {
    let mut state = authority(seed);
    let session = state
        .admit(login(1, "Tester"), TransportKind::Memory)
        .unwrap();
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(seed, 0))).unwrap();
        ctx.preload_ready_chunk(ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(cells)).unwrap());
        spawn_player(&mut ctx, session, player_pos, look, held_item, count, armor);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 512, 2_097_152).unwrap();
    (state, session)
}

fn step_tick(state: &mut AuthorityState, session: SessionKey) -> Vec<Event> {
    let pub_out = state.advance_tick_full().unwrap();
    let _ = state.take_outbox(session, 512, 2_097_152).unwrap();
    pub_out
        .events
        .into_iter()
        .map(|r| r.event().clone())
        .collect()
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
    step_tick(state, session)
}

fn set_block_and_schedule(state: &mut AuthorityState, pos: BlockPos, block: u16) {
    let now = state.next_tick().saturating_sub(1);
    let mut schedule = std::mem::take(state.gravity_schedule_mut());
    {
        let mut ctx = TickContext::restage(state, TickBudget::full());
        let obs = ctx.read().observation(DIM, pos).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(obs, block).unwrap()],
            )
            .unwrap();
        server::core::step::feed_gravity_schedule(&mut schedule, &ctx, now);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    *state.gravity_schedule_mut() = schedule;
}

fn stage_falling_block(state: &mut AuthorityState, record: FallingBlockRecord) {
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.stage(RuleEffect::FallingBlock {
        before: None,
        after: Some(record),
    })
    .unwrap();
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn player_health(state: &AuthorityState, session: SessionKey) -> f32 {
    let read = state.settled_read().unwrap();
    let actor = read.actor(ActorKey::Player(session)).unwrap();
    match &actor.body {
        ActorBody::Player(body) => body.health,
        _ => unreachable!(),
    }
}

fn drop_items(state: &AuthorityState) -> Vec<u16> {
    let mut out = Vec::new();
    for drop in state.settled_read().unwrap().drops(chunk_key()) {
        for _ in 0..drop.stack.count {
            out.push(drop.stack.item);
        }
    }
    out
}

fn floor_cells(x0: i32, x1: i32, z0: i32, z1: i32, y: i32) -> Vec<(BlockPos, u16)> {
    let mut out = Vec::new();
    for x in x0..=x1 {
        for z in z0..=z1 {
            out.push((BlockPos::new(x, y, z), STONE));
        }
    }
    out
}

#[test]
fn sand_red_sand_gravel_delay_wire_lifecycle_and_landing_surfaces() {
    for (item, block) in [
        (ITEM_SAND, SAND),
        (ITEM_RED_SAND, RED_SAND),
        (ITEM_GRAVEL, GRAVEL),
    ] {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        // Side wall to place the gravity block at (5, 65, 5) over air.
        cells.push((BlockPos::new(5, 65, 6), STONE));
        let eye = [5.5, 66.62, 2.5];
        let look = look_at(eye, [5.5, 65.5, 6.0]);
        let (mut state, session) = live_scene(
            11,
            &cells,
            [5.5, 65.0, 2.5],
            look,
            item,
            4,
            [ItemStack::default(); 4],
        );

        // Tick T: place gravity block at (5, 65, 5).
        submit_and_tick(
            &mut state,
            session,
            1,
            Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
        );
        let origin = BlockPos::new(5, 65, 5);
        assert_eq!(
            state.settled_read().unwrap().block(DIM, origin),
            Some(block)
        );
        assert!(state.resident_falling_blocks().is_empty());

        // Tick T+1: 2-tick delay has not elapsed yet.
        let ev1 = step_tick(&mut state, session);
        assert_eq!(
            state.settled_read().unwrap().block(DIM, origin),
            Some(block)
        );
        assert!(state.resident_falling_blocks().is_empty());
        assert!(!ev1.iter().any(|e| matches!(e, Event::FallingBlockSpawn(_))));

        // Tick T+2: converts into falling entity and emits FallingBlockSpawn.
        let ev2 = step_tick(&mut state, session);
        assert_eq!(state.settled_read().unwrap().block(DIM, origin), Some(AIR));
        assert_eq!(state.resident_falling_blocks().len(), 1);
        assert!(ev2.iter().any(|e| matches!(
            e,
            Event::FallingBlockSpawn(batch)
                if batch.spawns().len() == 1 && batch.spawns()[0].block_state() == block
        )));

        // Subsequent ticks emit FallingBlockState while airborne and FallingBlockDespawn on land.
        let mut saw_state = false;
        let mut saw_despawn = false;
        for _ in 0..40 {
            let events = step_tick(&mut state, session);
            if events
                .iter()
                .any(|e| matches!(e, Event::FallingBlockState(_)))
            {
                saw_state = true;
            }
            if events
                .iter()
                .any(|e| matches!(e, Event::FallingBlockDespawn(_)))
            {
                saw_despawn = true;
                break;
            }
        }
        assert!(saw_state, "expected FallingBlockState while airborne");
        assert!(saw_despawn, "expected FallingBlockDespawn on landing");
        assert!(state.resident_falling_blocks().is_empty());
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 61, 5)),
            Some(block)
        );
        assert!(drop_items(&state).is_empty());
    }

    // Non-full landing surfaces break falling blocks into item drops while leaving surface intact.
    let bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    for (surface_block, support_block, fall_block, expected_item) in [
        (TORCH_STANDING, STONE, SAND, ITEM_SAND),
        (bottom_slab, STONE, RED_SAND, ITEM_RED_SAND),
        (WHITE_CARPET, STONE, GRAVEL, ITEM_GRAVEL),
        (CHEST, STONE, GRAVEL, ITEM_GRAVEL),
        (DANDELION, GRASS, SAND, ITEM_SAND),
    ] {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((BlockPos::new(5, 60, 5), support_block));
        cells.push((BlockPos::new(5, 61, 5), surface_block));
        let (mut state, session) = live_scene(
            13,
            &cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        stage_falling_block(
            &mut state,
            FallingBlockRecord {
                id: FallingBlockId::try_new(100).unwrap(),
                dimension: DIM,
                block_state: fall_block,
                position: FiniteVec3::try_new([5.5, 64.0, 5.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: None,
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
        for _ in 0..30 {
            step_tick(&mut state, session);
            if state.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert!(state.resident_falling_blocks().is_empty());
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 61, 5)),
            Some(surface_block),
            "surface block {surface_block} stays intact"
        );
        assert_eq!(
            drop_items(&state),
            vec![expected_item],
            "falling block {fall_block} on surface {surface_block} drops item {expected_item}"
        );
    }

    // Replaceable ground cover (short grass, 1-layer snow) is overwritten by landed sand.
    for (cover, support) in [(SHORT_GRASS, GRASS), (SNOW_LAYER_1, STONE)] {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((BlockPos::new(5, 60, 5), support));
        cells.push((BlockPos::new(5, 61, 5), cover));
        let (mut state, session) = live_scene(
            17,
            &cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        stage_falling_block(
            &mut state,
            FallingBlockRecord {
                id: FallingBlockId::try_new(200).unwrap(),
                dimension: DIM,
                block_state: SAND,
                position: FiniteVec3::try_new([5.5, 64.0, 5.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: None,
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
        for _ in 0..30 {
            step_tick(&mut state, session);
            if state.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 61, 5)),
            Some(SAND),
            "sand replaces cover {cover}"
        );
        assert!(drop_items(&state).is_empty());
    }
}

#[test]
fn stacked_three_sand_column_cascades_and_lands_without_loss() {
    let mut cells = floor_cells(0, 10, 0, 10, 60);
    cells.push((BlockPos::new(5, 64, 5), STONE));
    cells.push((BlockPos::new(5, 65, 5), SAND));
    cells.push((BlockPos::new(5, 66, 5), SAND));
    cells.push((BlockPos::new(5, 67, 5), SAND));
    let (mut state, session) = live_scene(
        19,
        &cells,
        [2.5, 61.0, 2.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );

    // Remove the stone shelf beneath the 3-block column.
    set_block_and_schedule(&mut state, BlockPos::new(5, 64, 5), AIR);

    for _ in 0..50 {
        step_tick(&mut state, session);
    }
    assert!(state.resident_falling_blocks().is_empty());
    assert!(drop_items(&state).is_empty());
    for y in [61, 62, 63] {
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, y, 5)),
            Some(SAND),
            "expected sand stacked at y={y}"
        );
    }
    for y in [64, 65, 66, 67] {
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, y, 5)),
            Some(AIR),
            "original column cell y={y} cleared"
        );
    }
}

#[test]
fn concrete_powder_solidifies_on_placement_neighbor_water_and_floating_water_falls() {
    // 1. Placement next to water solidifies immediately into WHITE_CONCRETE.
    let mut cells = floor_cells(0, 10, 0, 10, 60);
    cells.push((BlockPos::new(6, 61, 5), WATER_SOURCE));
    let eye = [3.5, 62.62, 5.5];
    let look = look_at(eye, [5.5, 61.0, 5.5]);
    let (mut state, session) = live_scene(
        23,
        &cells,
        [3.5, 61.0, 5.5],
        look,
        ITEM_WHITE_CONCRETE_POWDER,
        4,
        [ItemStack::default(); 4],
    );
    submit_and_tick(
        &mut state,
        session,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
    );
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 61, 5)),
        Some(WHITE_CONCRETE)
    );

    // 2. Neighbor water update solidifies an already-placed dry concrete powder block.
    let mut cells2 = floor_cells(0, 10, 0, 10, 60);
    cells2.push((BlockPos::new(5, 61, 5), WHITE_CONCRETE_POWDER));
    let (mut state2, session2) = live_scene(
        24,
        &cells2,
        [3.5, 61.0, 5.5],
        look,
        0,
        0,
        [ItemStack::default(); 4],
    );
    {
        let mut ctx = TickContext::restage(&mut state2, TickBudget::full());
        let obs = ctx
            .read()
            .observation(DIM, BlockPos::new(6, 61, 5))
            .unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Fluid,
                vec![BlockWrite::try_new(obs, WATER_SOURCE).unwrap()],
            )
            .unwrap();
        let applied = falling_blocks::settle_changed_concrete_reactions(&mut ctx, None).unwrap();
        assert_eq!(applied, 1);
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(5, 61, 5)),
            Some(WHITE_CONCRETE)
        );
    }
    let _ = session2;

    // 3. Normal fall into floating water (air below water) sets in top water cell.
    let mut cells3 = floor_cells(0, 10, 0, 10, 50);
    cells3.push((BlockPos::new(5, 61, 5), WATER_SOURCE));
    cells3.push((BlockPos::new(5, 62, 5), WATER_SOURCE));
    let (mut state3, session3) = live_scene(
        25,
        &cells3,
        [2.5, 51.0, 2.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );
    stage_falling_block(
        &mut state3,
        FallingBlockRecord {
            id: FallingBlockId::try_new(301).unwrap(),
            dimension: DIM,
            block_state: WHITE_CONCRETE_POWDER,
            position: FiniteVec3::try_new([5.5, 70.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            age: 0,
            fall_distance: 0.0,
            hurt_per_distance: None,
            hurt_max: 40.0,
            drop_item: true,
            cancel_drop: false,
        },
    );
    for _ in 0..80 {
        step_tick(&mut state3, session3);
        if state3.resident_falling_blocks().is_empty() {
            break;
        }
    }
    assert!(state3.resident_falling_blocks().is_empty());
    assert_eq!(
        state3
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 62, 5)),
        Some(WHITE_CONCRETE)
    );
    assert_eq!(
        state3
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 61, 5)),
        Some(WATER_SOURCE)
    );
    assert_eq!(
        state3
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 51, 5)),
        Some(AIR)
    );
    assert!(drop_items(&state3).is_empty());

    // 4. Fast fall (vy = -3.0) crossing a single 1-block floating water layer sets in it on tick 1.
    let mut cells4 = floor_cells(0, 10, 0, 10, 50);
    cells4.push((BlockPos::new(5, 62, 5), WATER_SOURCE));
    let (mut state4, session4) = live_scene(
        26,
        &cells4,
        [2.5, 51.0, 2.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );
    stage_falling_block(
        &mut state4,
        FallingBlockRecord {
            id: FallingBlockId::try_new(302).unwrap(),
            dimension: DIM,
            block_state: WHITE_CONCRETE_POWDER,
            position: FiniteVec3::try_new([5.5, 64.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, -3.0, 0.0]).unwrap(),
            age: 0,
            fall_distance: 0.0,
            hurt_per_distance: None,
            hurt_max: 40.0,
            drop_item: true,
            cancel_drop: false,
        },
    );
    step_tick(&mut state4, session4);
    assert!(state4.resident_falling_blocks().is_empty());
    assert_eq!(
        state4
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 62, 5)),
        Some(WHITE_CONCRETE)
    );
    assert_eq!(
        state4
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 61, 5)),
        Some(AIR)
    );
    assert_eq!(
        state4
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 51, 5)),
        Some(AIR)
    );
}

#[test]
fn anvil_placement_facing_damage_helmet_reduction_sleep_wake_and_wear_progression() {
    // 1. Clockwise placement facing for all 4 horizontal directions.
    let floor = floor_cells(0, 10, 0, 10, 60);
    for (yaw, expected_facing) in [
        (0.0_f32, HorizontalFacing::West),
        (std::f32::consts::FRAC_PI_2, HorizontalFacing::North),
        (std::f32::consts::PI, HorizontalFacing::East),
        (-std::f32::consts::FRAC_PI_2, HorizontalFacing::South),
    ] {
        let mut auth = authority(31);
        let session = auth
            .admit(login(2, "Smith"), TransportKind::Memory)
            .unwrap();
        let mut ctx = TickContext::harness_full(&mut auth);
        ctx.stage(RuleEffect::Environment(env(31, 1))).unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(&floor)).unwrap(),
        );
        let look = LookAngles::try_new(yaw, -1.0).unwrap();
        let actor = spawn_player(
            &mut ctx,
            session,
            [5.5, 61.0, 5.5],
            look,
            ITEM_ANVIL,
            1,
            [ItemStack::default(); 4],
        );
        let resolved = resolve_place(
            actor,
            &PlacementIntent::try_new(look, 0).unwrap(),
            &ctx.read(),
        )
        .unwrap();
        let outcome = ctx.transaction().try_place(resolved).unwrap();
        assert_eq!(outcome.changed.len(), 1);
        let placed = state_of(outcome.changed[0].block).unwrap();
        assert_eq!(placed.block(), BlockId::Anvil);
        assert_eq!(placed.facing(), Some(expected_facing));
    }

    // 2. Unarmored player + penned hostile + penned cow under 5-block anvil drops take 8.0 damage,
    //    and a sleeping player (with a second awake player so night does not skip) wakes up on the
    //    exact impact tick.
    let mut cells = floor_cells(0, 10, 0, 10, 60);
    // Pen the hostile at (8, 61, 5) and cow at (5, 61, 8) so they cannot wander before impact.
    for (cx, cz) in [(8, 5), (5, 8)] {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for y in [61, 62] {
                cells.push((BlockPos::new(cx + dx, y, cz + dz), STONE));
            }
        }
    }
    let (mut state, session) = live_scene(
        32,
        &cells,
        [5.5, 61.0, 5.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );
    let awake_session = state
        .admit(login(9, "Watcher"), TransportKind::Memory)
        .unwrap();
    let hostile_key;
    let cow_key;
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        spawn_player(
            &mut ctx,
            awake_session,
            [1.5, 61.0, 1.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        hostile_key = spawn_hostile(&mut ctx, 11, [8.5, 61.0, 5.5]);
        cow_key = spawn_cow(&mut ctx, 22, [5.5, 61.0, 8.5]);
        ctx.stage(RuleEffect::Sleep(
            SleepState::try_new(vec![(session, DIM, BlockPos::new(5, 61, 5))], 0, None).unwrap(),
        ))
        .unwrap();
        ctx.set_sleeping(vec![session]);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    for (id, pos) in [
        (401, [5.5, 66.0, 5.5]),
        (402, [8.5, 66.0, 5.5]),
        (403, [5.5, 66.0, 8.5]),
    ] {
        stage_falling_block(
            &mut state,
            FallingBlockRecord {
                id: FallingBlockId::try_new(id).unwrap(),
                dimension: DIM,
                block_state: ANVIL,
                position: FiniteVec3::try_new(pos).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: Some(2.0),
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
    }
    // Still sleeping while anvils are airborne.
    step_tick(&mut state, session);
    assert!(
        state.residents().sleeping.contains(&session),
        "player must remain asleep before anvil impact"
    );
    for _ in 0..30 {
        step_tick(&mut state, session);
        if state.resident_falling_blocks().is_empty() {
            break;
        }
    }
    assert!((player_health(&state, session) - 12.0).abs() < 1e-4);
    assert!(
        !state.residents().sleeping.contains(&session),
        "sleeping player wakes up when hit by falling anvil"
    );
    {
        let read = state.settled_read().unwrap();
        let hostile = read.actor(hostile_key).unwrap();
        let ActorBody::Hostile(hb) = &hostile.body else {
            unreachable!()
        };
        assert!(
            (hb.health - 12.0).abs() < 1e-4,
            "expected hostile health 12.0, got {} at pos {:?}, block(8,61,5)={:?}",
            hb.health,
            hostile.motion.position().get(),
            read.block(DIM, BlockPos::new(8, 61, 5))
        );
        let cow = read.actor(cow_key).unwrap();
        let ActorBody::Passive(pb) = &cow.body else {
            unreachable!()
        };
        assert!(
            (pb.health - 2.0).abs() < 1e-4,
            "expected cow health 2.0, got {}",
            pb.health
        );
    }

    // 3. Iron helmet reduces anvil damage by 25% plus armor points and wears helmet durability.
    let helmet_armor = [
        ItemStack {
            item: ITEM_IRON_HELMET,
            count: 1,
            durability: 165,
        },
        ItemStack::default(),
        ItemStack::default(),
        ItemStack::default(),
    ];
    let (mut state_h, session_h) = live_scene(
        33,
        &cells,
        [5.5, 61.0, 5.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        helmet_armor,
    );
    stage_falling_block(
        &mut state_h,
        FallingBlockRecord {
            id: FallingBlockId::try_new(402).unwrap(),
            dimension: DIM,
            block_state: ANVIL,
            position: FiniteVec3::try_new([5.5, 66.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            age: 0,
            fall_distance: 0.0,
            hurt_per_distance: Some(2.0),
            hurt_max: 40.0,
            drop_item: true,
            cancel_drop: false,
        },
    );
    for _ in 0..30 {
        step_tick(&mut state_h, session_h);
        if state_h.resident_falling_blocks().is_empty() {
            break;
        }
    }
    let expected_dealt = inventory::reduced_damage(8.0 * 0.75, 2);
    assert!(
        (player_health(&state_h, session_h) - (20.0 - expected_dealt)).abs() < 1e-4,
        "helmet reduces 8.0 damage by 25% then 2 armor points"
    );
    let worn_helmet = state_h
        .settled_read()
        .unwrap()
        .inventory(ActorKey::Player(session_h))
        .unwrap()
        .armor[0];
    assert_eq!(worn_helmet.item, ITEM_IRON_HELMET);
    assert!(worn_helmet.durability < 165);

    // 4. Anvil wear progression (Anvil -> Chipped -> Damaged -> shattered with no block/drop),
    //    preserving HorizontalFacing across every wear step.
    let facing = HorizontalFacing::East;
    let stages = [
        (
            BlockState::anvil(BlockId::Anvil, facing).unwrap().id(),
            Some(
                BlockState::anvil(BlockId::ChippedAnvil, facing)
                    .unwrap()
                    .id(),
            ),
        ),
        (
            BlockState::anvil(BlockId::ChippedAnvil, facing)
                .unwrap()
                .id(),
            Some(
                BlockState::anvil(BlockId::DamagedAnvil, facing)
                    .unwrap()
                    .id(),
            ),
        ),
        (
            BlockState::anvil(BlockId::DamagedAnvil, facing)
                .unwrap()
                .id(),
            None,
        ),
    ];
    for (idx, (start_block, expected_landed)) in stages.into_iter().enumerate() {
        let (mut s, sess) = live_scene(
            34 + idx as i64,
            &cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        // 25-block fall gives wear_chance = 0.05 + 24 * 0.05 = 1.25 (> 1.0, guaranteed wear).
        stage_falling_block(
            &mut s,
            FallingBlockRecord {
                id: FallingBlockId::try_new(500 + idx as u64).unwrap(),
                dimension: DIM,
                block_state: start_block,
                position: FiniteVec3::try_new([5.5, 86.0, 5.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: Some(2.0),
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
        for _ in 0..80 {
            step_tick(&mut s, sess);
            if s.resident_falling_blocks().is_empty() {
                break;
            }
        }
        let landed = s
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 61, 5));
        match expected_landed {
            Some(expected) => assert_eq!(landed, Some(expected), "stage {idx}"),
            None => {
                assert_eq!(landed, Some(AIR), "shattered damaged anvil leaves air");
                assert!(
                    drop_items(&s).is_empty(),
                    "shattered damaged anvil drops nothing"
                );
            }
        }
    }

    // 5. Each anvil variant drops its matching item when broken on a torch after a 1-block fall.
    for (anvil_block, expected_item) in [
        (ANVIL, ITEM_ANVIL),
        (CHIPPED_ANVIL, ITEM_CHIPPED_ANVIL),
        (DAMAGED_ANVIL, ITEM_DAMAGED_ANVIL),
    ] {
        let mut torch_cells = floor_cells(0, 10, 0, 10, 60);
        torch_cells.push((BlockPos::new(5, 61, 5), TORCH_STANDING));
        let (mut s, sess) = live_scene(
            40,
            &torch_cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        stage_falling_block(
            &mut s,
            FallingBlockRecord {
                id: FallingBlockId::try_new(600).unwrap(),
                dimension: DIM,
                block_state: anvil_block,
                position: FiniteVec3::try_new([5.5, 62.0, 5.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: Some(2.0),
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
        for _ in 0..20 {
            step_tick(&mut s, sess);
            if s.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert_eq!(drop_items(&s), vec![expected_item]);
    }
}

#[test]
fn dragon_egg_uses_five_tick_delay_lands_on_stone_and_breaks_on_torch_or_slab() {
    let mut cells = floor_cells(0, 10, 0, 10, 60);
    cells.push((BlockPos::new(5, 65, 6), STONE));
    let eye = [5.5, 66.62, 2.5];
    let look = look_at(eye, [5.5, 65.5, 6.0]);
    let (mut state, session) = live_scene(
        51,
        &cells,
        [5.5, 65.0, 2.5],
        look,
        ITEM_DRAGON_EGG,
        2,
        [ItemStack::default(); 4],
    );

    submit_and_tick(
        &mut state,
        session,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
    );
    let origin = BlockPos::new(5, 65, 5);
    assert_eq!(
        state.settled_read().unwrap().block(DIM, origin),
        Some(DRAGON_EGG)
    );

    // Ticks +1..=+4: still a solid block.
    for step in 1..=4 {
        let events = step_tick(&mut state, session);
        assert_eq!(
            state.settled_read().unwrap().block(DIM, origin),
            Some(DRAGON_EGG),
            "dragon egg must not fall at tick +{step}"
        );
        assert!(state.resident_falling_blocks().is_empty());
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::FallingBlockSpawn(_)))
        );
    }

    // Tick +5: converts to falling entity and emits FallingBlockSpawn.
    let ev5 = step_tick(&mut state, session);
    assert_eq!(state.settled_read().unwrap().block(DIM, origin), Some(AIR));
    assert_eq!(state.resident_falling_blocks().len(), 1);
    assert!(ev5.iter().any(|e| matches!(
        e,
        Event::FallingBlockSpawn(batch)
            if batch.spawns().len() == 1 && batch.spawns()[0].block_state() == DRAGON_EGG
    )));

    for _ in 0..40 {
        step_tick(&mut state, session);
        if state.resident_falling_blocks().is_empty() {
            break;
        }
    }
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(5, 61, 5)),
        Some(DRAGON_EGG)
    );

    // Dragon egg breaks into ITEM_DRAGON_EGG on torch and bottom slab.
    let bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    for surface in [TORCH_STANDING, bottom_slab] {
        let mut s_cells = floor_cells(0, 10, 0, 10, 60);
        s_cells.push((BlockPos::new(5, 61, 5), surface));
        let (mut s, sess) = live_scene(
            52,
            &s_cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        stage_falling_block(
            &mut s,
            FallingBlockRecord {
                id: FallingBlockId::try_new(700).unwrap(),
                dimension: DIM,
                block_state: DRAGON_EGG,
                position: FiniteVec3::try_new([5.5, 64.0, 5.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                age: 0,
                fall_distance: 0.0,
                hurt_per_distance: None,
                hurt_max: 40.0,
                drop_item: true,
                cancel_drop: false,
            },
        );
        for _ in 0..30 {
            step_tick(&mut s, sess);
            if s.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert_eq!(drop_items(&s), vec![ITEM_DRAGON_EGG]);
    }
}

#[test]
fn pointed_dripstone_placement_thickness_stalagmite_break_and_stalactite_fall_damage() {
    // 1. Placement thickness progression (Tip -> Frustum -> Base -> Middle) and TipMerge.
    {
        let mut auth = authority(61);
        let session = auth.admit(login(3, "Cave"), TransportKind::Memory).unwrap();
        let mut ctx = TickContext::harness_full(&mut auth);
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((BlockPos::new(5, 67, 5), STONE)); // ceiling
        ctx.stage(RuleEffect::Environment(env(61, 1))).unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(&cells)).unwrap(),
        );
        let run_support = |ctx: &mut TickContext<'_>| {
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
        };

        // Place 4 stalactite segments downward from ceiling y=67 -> y=66, 65, 64, 63.
        // Stand slightly below and look up at the bottom face of ceiling (y=67.0) and each hanging tip (y + 5/16).
        let player_pos = [3.5, 61.0, 5.5];
        let eye = [3.5, 62.62, 5.5];
        let actor = spawn_player(
            &mut ctx,
            session,
            player_pos,
            LookAngles::try_new(0.0, 0.0).unwrap(),
            ITEM_POINTED_DRIPSTONE,
            8,
            [ItemStack::default(); 4],
        );
        // Move closer horizontally so ceiling y=67 is well within 4.5-block reach.
        let near_pos = [4.5, 62.0, 5.5];
        let near_eye = [4.5, 63.62, 5.5];
        let _ = (player_pos, eye);
        let mut rec = ctx.read().actor(actor).unwrap().clone();
        rec.motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(near_pos).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        });
        ctx.stage(RuleEffect::Actor(rec)).unwrap();
        for target_y in [67.0_f32, 66.3125, 65.3125, 64.3125] {
            let look = look_at(near_eye, [5.5, target_y, 5.5]);
            let resolved = resolve_place(
                actor,
                &PlacementIntent::try_new(look, 0).unwrap(),
                &ctx.read(),
            )
            .unwrap();
            ctx.transaction().try_place(resolved).unwrap();
            run_support(&mut ctx);
        }
        let thickness_at = |ctx: &TickContext<'_>, y: i32| {
            let st = state_of(ctx.read().block(DIM, BlockPos::new(5, y, 5)).unwrap()).unwrap();
            (
                st.vertical_direction().unwrap(),
                st.dripstone_thickness().unwrap(),
            )
        };
        assert_eq!(
            thickness_at(&ctx, 66),
            (VerticalDirection::Down, DripstoneThickness::Base)
        );
        assert_eq!(
            thickness_at(&ctx, 65),
            (VerticalDirection::Down, DripstoneThickness::Middle)
        );
        assert_eq!(
            thickness_at(&ctx, 64),
            (VerticalDirection::Down, DripstoneThickness::Frustum)
        );
        assert_eq!(
            thickness_at(&ctx, 63),
            (VerticalDirection::Down, DripstoneThickness::Tip)
        );

        // Place stalagmite on floor y=60 -> y=61, then extend to y=62 (aiming at top of Up Tip at y=61.6875) to merge with y=63 tip.
        let floor_look = look_at(near_eye, [5.5, 61.0, 5.5]);
        let r1 = resolve_place(
            actor,
            &PlacementIntent::try_new(floor_look, 0).unwrap(),
            &ctx.read(),
        )
        .unwrap();
        ctx.transaction().try_place(r1).unwrap();
        run_support(&mut ctx);
        assert_eq!(
            thickness_at(&ctx, 61),
            (VerticalDirection::Up, DripstoneThickness::Tip)
        );

        let tip_look = look_at(near_eye, [5.5, 61.6875, 5.5]);
        let r2 = resolve_place(
            actor,
            &PlacementIntent::try_new(tip_look, 0).unwrap(),
            &ctx.read(),
        )
        .unwrap();
        ctx.transaction().try_place(r2).unwrap();
        run_support(&mut ctx);
        assert_eq!(
            thickness_at(&ctx, 61),
            (VerticalDirection::Up, DripstoneThickness::Frustum)
        );
        assert_eq!(
            thickness_at(&ctx, 62),
            (VerticalDirection::Up, DripstoneThickness::TipMerge)
        );
        assert_eq!(
            thickness_at(&ctx, 63),
            (VerticalDirection::Down, DripstoneThickness::TipMerge)
        );

        // Mining waterlogged dripstone leaves WATER_SOURCE behind.
        let wet_tip =
            BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, true)
                .id();
        let wet_pos = BlockPos::new(5, 61, 3);
        let obs = ctx.read().observation(DIM, wet_pos).unwrap();
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(obs, wet_tip).unwrap()],
            )
            .unwrap();
        let mut inv = *ctx.read().inventory(actor).unwrap();
        inv.slots[0] = ItemStack {
            item: ITEM_IRON_PICKAXE,
            count: 1,
            durability: 250,
        };
        ctx.preload_inventory(actor, inv);
        let mine_look = look_at(near_eye, [5.5, 61.3, 3.5]);
        let ctrl = PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: mine_look,
            actions: HeldActions {
                primary: true,
                eating: false,
                sprinting: false,
                sneaking: false,
            },
        });
        let mined = resolve_mine(actor, &ctrl, &ctx.read()).unwrap().unwrap();
        ctx.transaction().try_mine(mined).unwrap();
        assert_eq!(ctx.read().block(DIM, wet_pos), Some(WATER_SOURCE));
    }

    // 2. Stalagmite breaks after 1 tick when floor is removed, dropping item with no falling entity.
    {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((
            BlockPos::new(5, 61, 5),
            BlockState::pointed_dripstone(VerticalDirection::Up, DripstoneThickness::Tip, true)
                .id(),
        ));
        let (mut state, session) = live_scene(
            62,
            &cells,
            [2.5, 61.0, 2.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        set_block_and_schedule(&mut state, BlockPos::new(5, 60, 5), AIR);
        step_tick(&mut state, session);
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 61, 5)),
            Some(WATER_SOURCE),
            "waterlogged stalagmite breaks after 1 tick and leaves water source"
        );
        assert!(state.resident_falling_blocks().is_empty());
        assert_eq!(drop_items(&state), vec![ITEM_POINTED_DRIPSTONE]);
    }

    // 3. Multi-block waterlogged stalactite falls after 2 ticks when ceiling is removed,
    //    leaves WATER_SOURCE, hurts actor underneath with (1 + top_y - fall_y).max(6) per block,
    //    and breaks into ITEM_POINTED_DRIPSTONE drops on landing.
    {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((BlockPos::new(5, 67, 5), STONE)); // ceiling
        cells.push((
            BlockPos::new(5, 66, 5),
            BlockState::pointed_dripstone(
                VerticalDirection::Down,
                DripstoneThickness::Frustum,
                true,
            )
            .id(),
        ));
        cells.push((
            BlockPos::new(5, 65, 5),
            BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, false)
                .id(),
        ));
        let (mut state, session) = live_scene(
            63,
            &cells,
            [5.5, 61.0, 5.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        set_block_and_schedule(&mut state, BlockPos::new(5, 67, 5), AIR);

        // Tick +1: stalactite still hanging.
        step_tick(&mut state, session);
        assert!(state.resident_falling_blocks().is_empty());
        assert_eq!(
            state_of(
                state
                    .settled_read()
                    .unwrap()
                    .block(DIM, BlockPos::new(5, 66, 5))
                    .unwrap()
            )
            .unwrap()
            .block(),
            BlockId::PointedDripstone
        );

        // Tick +2: both segments detach; waterlogged upper segment leaves WATER_SOURCE.
        step_tick(&mut state, session);
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 66, 5)),
            Some(WATER_SOURCE)
        );
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 65, 5)),
            Some(AIR)
        );
        assert_eq!(state.resident_falling_blocks().len(), 2);
        assert!(
            state
                .resident_falling_blocks()
                .iter()
                .all(|fb| !state_of(fb.block_state).unwrap().is_waterlogged()),
            "falling stalactite entities always carry dry states"
        );

        // Let stalactite fall 4 blocks (y=65 -> y=61): steps = ceil(4 - 1) = 3, per_dist = max(2, 6) = 6 -> 18.0 damage!
        for _ in 0..40 {
            step_tick(&mut state, session);
            if state.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert!((player_health(&state, session) - 2.0).abs() < 1e-4);
        assert_eq!(
            state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 61, 5)),
            Some(AIR)
        );
        assert_eq!(
            drop_items(&state),
            vec![ITEM_POINTED_DRIPSTONE, ITEM_POINTED_DRIPSTONE]
        );
    }

    // 4. Tall 8-block stalactite tip scales hurt_per_distance above 6: (1 + 7) = 8.0 per block.
    {
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        cells.push((BlockPos::new(5, 72, 5), STONE)); // ceiling
        cells.push((
            BlockPos::new(5, 71, 5),
            BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Base, false)
                .id(),
        ));
        for y in 66..=70 {
            cells.push((
                BlockPos::new(5, y, 5),
                BlockState::pointed_dripstone(
                    VerticalDirection::Down,
                    DripstoneThickness::Middle,
                    false,
                )
                .id(),
            ));
        }
        cells.push((
            BlockPos::new(5, 65, 5),
            BlockState::pointed_dripstone(
                VerticalDirection::Down,
                DripstoneThickness::Frustum,
                false,
            )
            .id(),
        ));
        cells.push((
            BlockPos::new(5, 64, 5),
            BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, false)
                .id(),
        ));
        let (mut state, session) = live_scene(
            64,
            &cells,
            [5.5, 61.0, 5.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            0,
            0,
            [ItemStack::default(); 4],
        );
        set_block_and_schedule(&mut state, BlockPos::new(5, 72, 5), AIR);
        step_tick(&mut state, session);
        step_tick(&mut state, session);
        // Tip was at y=64 under top_y=71: per_dist = (1 + 71 - 64) = 8.0.
        let tip = state
            .resident_falling_blocks()
            .iter()
            .find(|fb| fb.hurt_per_distance.is_some())
            .expect("tip carries hurt_per_distance");
        assert_eq!(tip.hurt_per_distance, Some(8.0));
        // Tip falls 3 blocks (64 -> 61): steps = 2, damage = 2 * 8.0 = 16.0 -> health = 4.0.
        let mut health_at_tip_impact = None;
        for _ in 0..50 {
            step_tick(&mut state, session);
            if health_at_tip_impact.is_none()
                && state
                    .resident_falling_blocks()
                    .iter()
                    .all(|fb| fb.hurt_per_distance.is_none())
            {
                health_at_tip_impact = Some(player_health(&state, session));
            }
            if state.resident_falling_blocks().is_empty() {
                break;
            }
        }
        assert!(
            (health_at_tip_impact.expect("tip landed") - 4.0).abs() < 1e-4,
            "expected health 4.0 on tip impact, got {health_at_tip_impact:?}"
        );
        assert_eq!(drop_items(&state).len(), 8);
    }

    // 5. Floating pointed dripstone placement is refused; side-face placement falls back to valid support.
    {
        let mut auth = authority(65);
        let session = auth.admit(login(4, "Side"), TransportKind::Memory).unwrap();
        let mut ctx = TickContext::harness_full(&mut auth);
        let mut cells = floor_cells(0, 10, 0, 10, 60);
        // Pillar wall at (5, 64, 6) with air above and below (5, 64, 5) -> floating must be refused.
        cells.push((BlockPos::new(5, 64, 6), STONE));
        // Side wall at (5, 61, 6) with floor at (5, 60, 5) and air at (5, 62, 5) -> pitch < 0 falls back to Up.
        cells.push((BlockPos::new(5, 61, 6), STONE));
        ctx.stage(RuleEffect::Environment(env(65, 1))).unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(&cells)).unwrap(),
        );
        let actor = spawn_player(
            &mut ctx,
            session,
            [5.5, 61.0, 3.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            ITEM_POINTED_DRIPSTONE,
            4,
            [ItemStack::default(); 4],
        );
        let eye = [5.5, 62.62, 3.5];
        let float_look = look_at(eye, [5.5, 64.5, 6.0]);
        assert_eq!(
            resolve_place(
                actor,
                &PlacementIntent::try_new(float_look, 0).unwrap(),
                &ctx.read(),
            ),
            Err(RuleReject::Wire(RejectReason::InvalidBlock))
        );
        let side_look = look_at(eye, [5.5, 61.5, 6.0]);
        assert!(side_look.pitch() < 0.0);
        let resolved = resolve_place(
            actor,
            &PlacementIntent::try_new(side_look, 0).unwrap(),
            &ctx.read(),
        )
        .unwrap();
        ctx.transaction().try_place(resolved).unwrap();
        let placed = state_of(ctx.read().block(DIM, BlockPos::new(5, 61, 5)).unwrap()).unwrap();
        assert_eq!(placed.block(), BlockId::PointedDripstone);
        assert_eq!(placed.vertical_direction(), Some(VerticalDirection::Up));
    }
}

#[test]
fn falling_anvil_through_water_deals_zero_damage_and_void_drop_despawns() {
    // Anvil falling 6 blocks through water at y=62 resets fall_distance and deals 0 damage.
    let mut cells = floor_cells(0, 10, 0, 10, 60);
    cells.push((BlockPos::new(5, 62, 5), WATER_SOURCE));
    let (mut state, session) = live_scene(
        75,
        &cells,
        [5.5, 61.0, 5.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );
    stage_falling_block(
        &mut state,
        FallingBlockRecord {
            id: FallingBlockId::try_new(801).unwrap(),
            dimension: DIM,
            block_state: ANVIL,
            position: FiniteVec3::try_new([5.5, 67.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            age: 0,
            fall_distance: 0.0,
            hurt_per_distance: Some(2.0),
            hurt_max: 40.0,
            drop_item: true,
            cancel_drop: false,
        },
    );
    for _ in 0..40 {
        step_tick(&mut state, session);
        if state.resident_falling_blocks().is_empty() {
            break;
        }
    }
    assert!((player_health(&state, session) - 20.0).abs() < 1e-4);

    // Sand falling past y=-64 into the void despawns once age > 100 without dropping an item.
    let void_cells = vec![(BlockPos::new(2, 60, 2), STONE)];
    let (mut vstate, vsess) = live_scene(
        76,
        &void_cells,
        [2.5, 61.0, 2.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        0,
        0,
        [ItemStack::default(); 4],
    );
    stage_falling_block(
        &mut vstate,
        FallingBlockRecord {
            id: FallingBlockId::try_new(802).unwrap(),
            dimension: DIM,
            block_state: SAND,
            position: FiniteVec3::try_new([5.5, -64.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            age: 99,
            fall_distance: 0.0,
            hurt_per_distance: None,
            hurt_max: 40.0,
            drop_item: true,
            cancel_drop: false,
        },
    );
    // Tick 1: age becomes 100 (not > 100 yet), moves below -64.
    step_tick(&mut vstate, vsess);
    assert_eq!(vstate.resident_falling_blocks().len(), 1);
    assert!(vstate.resident_falling_blocks()[0].position.get()[1] < -64.0);
    // Tick 2: age becomes 101 > 100 and outside -> despawns cleanly with no drop.
    step_tick(&mut vstate, vsess);
    assert!(vstate.resident_falling_blocks().is_empty());
    assert!(drop_items(&vstate).is_empty());
}

#[test]
fn falling_block_effect_validation_rejects_invalid_records_and_enforces_cap() {
    let mut auth = authority(71);
    let mut ctx = TickContext::harness_full(&mut auth);
    let valid_record = |id: u64| FallingBlockRecord {
        id: FallingBlockId::try_new(id).unwrap(),
        dimension: DIM,
        block_state: SAND,
        position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        age: 0,
        fall_distance: 0.0,
        hurt_per_distance: None,
        hurt_max: 40.0,
        drop_item: true,
        cancel_drop: false,
    };

    let mut bad_block = valid_record(1);
    bad_block.block_state = BLOCK_ID_MAX;
    assert_eq!(
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(bad_block),
        }),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );

    let mut bad_fall = valid_record(2);
    bad_fall.fall_distance = -1.0;
    assert_eq!(
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(bad_fall),
        }),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );

    let mut bad_hurt = valid_record(3);
    bad_hurt.hurt_per_distance = Some(f32::NAN);
    assert_eq!(
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(bad_hurt),
        }),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );

    let mut bad_max = valid_record(4);
    bad_max.hurt_max = f32::INFINITY;
    assert_eq!(
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(bad_max),
        }),
        Err(RuleReject::Wire(RejectReason::InvalidInput))
    );

    for id in 1..=(MAX_RESIDENT_FALLING_BLOCKS as u64) {
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(valid_record(id)),
        })
        .unwrap();
    }
    assert_eq!(
        ctx.stage(RuleEffect::FallingBlock {
            before: None,
            after: Some(valid_record(MAX_RESIDENT_FALLING_BLOCKS as u64 + 1)),
        }),
        Err(RuleReject::ResourceFull(Resource::RuleEffects))
    );
    assert_eq!(
        ctx.read().falling_blocks().len(),
        MAX_RESIDENT_FALLING_BLOCKS
    );
}
