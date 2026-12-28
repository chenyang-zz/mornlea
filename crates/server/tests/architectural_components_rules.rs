use domain::blocks::{
    AIR, BlockId, BlockState, COBBLESTONE, COBBLESTONE_WALL, HorizontalFacing, OAK_FENCE, STONE,
    SlabType, StairShape, VerticalHalf, WallSide, state_of,
};
use domain::items::{
    ITEM_COBBLESTONE, ITEM_COBBLESTONE_SLAB, ITEM_COBBLESTONE_STAIRS, ITEM_COBBLESTONE_WALL,
    ITEM_GLASS, ITEM_GLASS_PANE, ITEM_IRON_BARS, ITEM_IRON_INGOT, ITEM_IRON_PICKAXE, ITEM_LADDER,
    ITEM_OAK_FENCE, ITEM_OAK_FENCE_GATE, ITEM_OAK_PLANKS, ITEM_OAK_SLAB, ITEM_OAK_STAIRS,
    ITEM_OAK_TRAPDOOR, ITEM_STICK, ITEM_WHITE_CARPET, ITEM_WHITE_WOOL,
};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CraftingSize, Dimension,
    FiniteVec3, HeldActions, HotbarSlot, LookAngles, MenuAction, MenuClick, MenuTarget,
    MotionState, MotionStateParts, Movement, PlacementIntent, PlayerControl, PlayerControlParts,
    SurvivalState, SurvivalStateParts, Weather,
};
use engine::native::contracts::collision::CellBoxes;
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, AuthorityInteraction,
    BlockWrite, ChunkKey, EnvironmentState, InteractionKind, InventoryRecord, RuleCall, RuleEffect,
    RulePhase, RuleTunables, ServerLimits, SessionKey, SystemRule, TransportKind,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::ReadyChunk;
use server::rules::{menu, player_motion, player_survival, supports, world_mutation};
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind};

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

fn env() -> EnvironmentState {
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

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

fn chunk_key() -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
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
    for (pos, block) in cells {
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
        sections[section].packed[index / 4] |= u64::from(*block) << ((index % 4) * 15);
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
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.preload_ready_chunk(ReadyChunk::try_new(chunk_key(), 1, 1, make_chunk(cells)).unwrap());
}

fn spawn_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    pos: [f32; 3],
    yaw: f32,
    pitch: f32,
    held_item: u16,
    count: u8,
) -> ActorKey {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(pos).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            LookAngles::try_new(yaw, pitch).unwrap(),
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
                player_id: storage::PlayerId::from_bytes([1; 16]),
                revision: 1,
                display_name: "Builder".into(),
                current: PlayerLocation {
                    dimension: 0,
                    position: pos,
                },
                yaw,
                pitch,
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
        let durability = domain::durability_max(held_item).unwrap_or(0);
        inv.slots[0] = ItemStack {
            item: held_item,
            count,
            durability,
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
    let yaw = (-dx).atan2(-dz) as f32;
    let pitch = dy.atan2(horiz) as f32;
    LookAngles::try_new(yaw, pitch).unwrap()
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

fn set_block(ctx: &mut TickContext<'_>, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(obs, block).unwrap()],
        )
        .unwrap();
}

fn place_from_hand(ctx: &mut TickContext<'_>, actor: ActorKey, look: LookAngles) {
    let intent = PlacementIntent::try_new(look, 0).unwrap();
    let resolved = resolve_place(actor, &intent, &ctx.read()).unwrap();
    ctx.transaction().try_place(resolved).unwrap();
}

#[test]
fn all_twelve_architectural_recipes_craft_expected_outputs() {
    let mut auth = authority();
    let session = auth
        .admit(login(1, "Crafter"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    setup_world(&mut ctx, &[]);
    let actor = spawn_player(&mut ctx, session, [0.5, 64.0, 0.5], 0.0, 0.0, 0, 0);
    let empty = ItemStack::default();

    let cases: &[([ItemStack; 9], ItemStack, CraftingSize)] = &[
        (
            [
                stack(ITEM_OAK_PLANKS, 1),
                empty,
                empty,
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                empty,
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
            ],
            stack(ITEM_OAK_STAIRS, 4),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_COBBLESTONE, 1),
                empty,
                empty,
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                empty,
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
            ],
            stack(ITEM_COBBLESTONE_STAIRS, 4),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_OAK_SLAB, 6),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_COBBLESTONE_SLAB, 6),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_OAK_PLANKS, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_OAK_FENCE, 3),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_STICK, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_STICK, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_OAK_FENCE_GATE, 1),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_OAK_PLANKS, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_OAK_TRAPDOOR, 2),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_STICK, 1),
                empty,
                stack(ITEM_STICK, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_STICK, 1),
                stack(ITEM_STICK, 1),
                empty,
                stack(ITEM_STICK, 1),
            ],
            stack(ITEM_LADDER, 3),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                stack(ITEM_COBBLESTONE, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_COBBLESTONE_WALL, 6),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_GLASS, 1),
                stack(ITEM_GLASS, 1),
                stack(ITEM_GLASS, 1),
                stack(ITEM_GLASS, 1),
                stack(ITEM_GLASS, 1),
                stack(ITEM_GLASS, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_GLASS_PANE, 16),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_IRON_INGOT, 1),
                stack(ITEM_IRON_INGOT, 1),
                stack(ITEM_IRON_INGOT, 1),
                stack(ITEM_IRON_INGOT, 1),
                stack(ITEM_IRON_INGOT, 1),
                stack(ITEM_IRON_INGOT, 1),
                empty,
                empty,
                empty,
            ],
            stack(ITEM_IRON_BARS, 16),
            CraftingSize::Workbench,
        ),
        (
            [
                stack(ITEM_WHITE_WOOL, 1),
                stack(ITEM_WHITE_WOOL, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_WHITE_CARPET, 3),
            CraftingSize::Personal,
        ),
    ];

    for (seq, (grid, expected, size)) in cases.iter().enumerate() {
        let mut inv = InventoryRecord::empty();
        inv.crafting_size = *size;
        inv.crafting = *grid;
        ctx.preload_inventory(actor, inv);
        let target = match size {
            CraftingSize::Workbench => MenuTarget::Workbench,
            CraftingSize::Personal => MenuTarget::Inventory,
        };
        let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 1,
            session: session.get(),
            sequence: seq as u64 + 1,
            arrival_index: 0,
            command: Command::MenuClick(
                MenuClick::try_new(target, MenuAction::QuickMove { slot: 0 }).unwrap(),
            ),
        })
        .unwrap();
        menu::admit_click(&mut ctx, &cmd).unwrap();
        assert_eq!(
            ctx.read().inventory(actor).unwrap().slots[8],
            *expected,
            "recipe {seq} mismatch"
        );
    }
}

#[test]
fn slab_merges_to_double_and_mines_for_two_drops() {
    let mut auth = authority();
    let session = auth
        .admit(login(2, "Slabber"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let floor = BlockPos::new(5, 63, 5);
    let target = BlockPos::new(5, 64, 5);
    setup_world(&mut ctx, &[(floor, STONE)]);
    let eye = [2.5, 65.62, 5.5];
    let actor = spawn_player(
        &mut ctx,
        session,
        [2.5, 64.0, 5.5],
        -std::f32::consts::FRAC_PI_2,
        0.2,
        ITEM_OAK_SLAB,
        4,
    );

    // Place bottom slab onto top of floor.
    place_from_hand(&mut ctx, actor, look_at(eye, [5.5, 63.95, 5.5]));
    let first = ctx.read().block(Dimension::OVERWORLD, target).unwrap();
    assert_eq!(
        state_of(first).and_then(BlockState::slab_type),
        Some(SlabType::Bottom)
    );

    // Click top face of bottom slab to merge into double slab.
    place_from_hand(&mut ctx, actor, look_at(eye, [5.5, 64.45, 5.5]));
    let merged = ctx.read().block(Dimension::OVERWORLD, target).unwrap();
    assert_eq!(
        state_of(merged).and_then(BlockState::slab_type),
        Some(SlabType::Double)
    );

    // Mining double slab yields 2 slabs.
    let mine_ctrl = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: look_at(eye, [5.5, 64.5, 5.5]),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let resolved = resolve_mine(actor, &mine_ctrl, &ctx.read())
        .unwrap()
        .expect("double slab mine");
    ctx.transaction().try_mine(resolved).unwrap();
    let read = ctx.read();
    let drops = read.drops(chunk_key());
    assert!(
        drops
            .iter()
            .any(|d| d.stack.item == ITEM_OAK_SLAB && d.stack.count == 2),
        "expected double slab drop of 2 oak slabs, got {drops:?}"
    );
}

#[test]
fn stairs_auto_shape_and_walls_raise_on_support_updates() {
    let mut auth = authority();
    let session = auth
        .admit(login(3, "Mason"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let stair_pos = BlockPos::new(5, 64, 5);
    let side_stair_pos = BlockPos::new(5, 64, 6);
    let wall_a = BlockPos::new(8, 64, 5);
    let wall_b = BlockPos::new(9, 64, 5);
    let wall_c = BlockPos::new(10, 64, 5);
    let wall_above = BlockPos::new(9, 65, 5);
    let base_wall = BlockState::wall(
        true,
        WallSide::None,
        WallSide::None,
        WallSide::None,
        WallSide::None,
    )
    .id();
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(5, 63, 5), STONE),
            (BlockPos::new(5, 63, 6), STONE),
            (
                stair_pos,
                BlockState::stairs(
                    BlockId::OakStairs,
                    HorizontalFacing::South,
                    VerticalHalf::Bottom,
                    StairShape::Straight,
                )
                .unwrap()
                .id(),
            ),
            (wall_b, base_wall),
            (wall_above, STONE),
        ],
    );
    let _ = session;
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
    set_block(&mut ctx, wall_a, base_wall);
    set_block(&mut ctx, wall_c, base_wall);
    run_support(&mut ctx);

    let shaped = state_of(ctx.read().block(Dimension::OVERWORLD, stair_pos).unwrap()).unwrap();
    assert_eq!(shaped.stair_shape(), Some(StairShape::OuterLeft));

    let middle_wall = state_of(ctx.read().block(Dimension::OVERWORLD, wall_b).unwrap()).unwrap();
    assert_eq!(middle_wall.wall_up(), Some(false));
    assert_eq!(
        middle_wall.wall_side(HorizontalFacing::East),
        Some(WallSide::Tall)
    );
    assert_eq!(
        middle_wall.wall_side(HorizontalFacing::West),
        Some(WallSide::Tall)
    );

    set_block(&mut ctx, wall_above, AIR);
    run_support(&mut ctx);
    let middle_after = state_of(ctx.read().block(Dimension::OVERWORLD, wall_b).unwrap()).unwrap();
    assert_eq!(
        middle_after.wall_side(HorizontalFacing::East),
        Some(WallSide::Low)
    );
    assert_eq!(
        middle_after.wall_side(HorizontalFacing::West),
        Some(WallSide::Low)
    );
}

#[test]
fn fence_blocks_jump_and_gate_toggles_open_away_from_player() {
    let mut auth = authority();
    let session = auth
        .admit(login(4, "Fencer"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let fence_pos = BlockPos::new(5, 64, 5);
    let gate_pos = BlockPos::new(5, 64, 7);
    let wall_pos = BlockPos::new(5, 64, 8);
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(5, 63, 5), STONE),
            (BlockPos::new(4, 63, 5), STONE),
            (BlockPos::new(5, 63, 7), STONE),
            (BlockPos::new(5, 63, 8), STONE),
            (fence_pos, OAK_FENCE),
            (
                gate_pos,
                BlockState::fence_gate(HorizontalFacing::West, false, false).id(),
            ),
        ],
    );
    set_block(&mut ctx, wall_pos, COBBLESTONE_WALL);
    run_support(&mut ctx);

    let closed_gate = ctx.read().block(Dimension::OVERWORLD, gate_pos).unwrap();
    assert_eq!(
        state_of(closed_gate).and_then(BlockState::in_wall),
        Some(true)
    );

    let fence_boxes = world::block_collision_boxes(OAK_FENCE);
    assert!(matches!(fence_boxes, CellBoxes::One(b) if (b.maximum[1] - 1.5).abs() < 1e-6));

    spawn_player(
        &mut ctx,
        session,
        [3.5, 64.0, 7.5],
        -std::f32::consts::FRAC_PI_2,
        0.0,
        0,
        0,
    );
    let look = look_at([3.5, 65.62, 7.5], [5.5, 64.5, 7.5]);
    world_mutation::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: Some(&AuthorityInteraction {
                session,
                kind: InteractionKind::Door,
                look,
                sequence: 1,
            }),
        },
    )
    .unwrap();
    let open_gate = ctx.read().block(Dimension::OVERWORLD, gate_pos).unwrap();
    let open_state = state_of(open_gate).unwrap();
    assert_eq!(open_state.open(), Some(true));
    assert_eq!(open_state.facing(), Some(HorizontalFacing::East));
}

#[test]
fn trapdoor_toggles_ladder_climbs_resets_fall_and_support_pops_ladder_and_carpet() {
    let mut auth = authority();
    let session = auth
        .admit(login(5, "Climber"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let wall_pos = BlockPos::new(5, 64, 5);
    let wall_upper = BlockPos::new(5, 65, 5);
    let ladder_pos = BlockPos::new(4, 64, 5);
    let ladder_upper = BlockPos::new(4, 65, 5);
    let trapdoor_pos = BlockPos::new(4, 66, 5);
    let carpet_support = BlockPos::new(8, 63, 5);
    let carpet_pos = BlockPos::new(8, 64, 5);
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(4, 63, 5), STONE),
            (wall_pos, COBBLESTONE),
            (wall_upper, COBBLESTONE),
            (ladder_pos, BlockState::ladder(HorizontalFacing::West).id()),
            (
                ladder_upper,
                BlockState::ladder(HorizontalFacing::West).id(),
            ),
            (
                trapdoor_pos,
                BlockState::trapdoor(HorizontalFacing::West, VerticalHalf::Bottom, false).id(),
            ),
            (carpet_support, STONE),
            (carpet_pos, domain::blocks::WHITE_CARPET),
        ],
    );
    let actor = spawn_player(&mut ctx, session, [4.5, 64.0, 5.5], 0.0, 0.0, 0, 0);
    // Give player accumulated fall distance and hold jump on the ladder.
    let mut rt = ctx.read().runtime(actor).unwrap().clone();
    rt.fall_distance = 6.0;
    rt.controls = Some(PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: true,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    }));
    ctx.stage(RuleEffect::Runtime(rt)).unwrap();
    player_motion::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PlayerMotion,
            actor: Some(actor),
            command: None,
            internal: None,
        },
    )
    .unwrap();
    let moved = ctx.read().actor(actor).unwrap().motion.velocity().get();
    assert!(
        moved[1] > 0.15,
        "expected climb upward velocity, got {moved:?}"
    );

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
    assert_eq!(
        ctx.read().runtime(actor).unwrap().fall_distance,
        0.0,
        "fall distance must reset on ladder"
    );

    // Toggle trapdoor open above upper ladder and confirm it becomes climbable.
    let pos = ctx.read().actor(actor).unwrap().motion.position().get();
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look = look_at(eye, [4.5, 66.0, 5.5]);
    world_mutation::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: Some(&AuthorityInteraction {
                session,
                kind: InteractionKind::Door,
                look,
                sequence: 1,
            }),
        },
    )
    .unwrap();
    let trap = ctx
        .read()
        .block(Dimension::OVERWORLD, trapdoor_pos)
        .unwrap();
    assert_eq!(
        state_of(trap).and_then(BlockState::open),
        Some(true),
        "eye={eye:?} look={look:?} trap={trap} state={:?}",
        state_of(trap)
    );
    assert!(world::is_climbable_at(
        trap,
        ctx.read()
            .block(Dimension::OVERWORLD, ladder_upper)
            .unwrap()
    ));

    // Break wall behind ladder and floor under carpet -> both pop to air with drops.
    set_block(&mut ctx, wall_pos, AIR);
    set_block(&mut ctx, carpet_support, AIR);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, ladder_pos),
        Some(AIR)
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, carpet_pos),
        Some(AIR)
    );

    let read = ctx.read();
    let drop_items: Vec<u16> = read
        .drops(chunk_key())
        .iter()
        .map(|d| d.stack.item)
        .collect();
    assert!(drop_items.contains(&ITEM_LADDER), "drops={drop_items:?}");
    assert!(
        drop_items.contains(&ITEM_WHITE_CARPET),
        "drops={drop_items:?}"
    );
}

#[test]
fn glass_pane_drops_nothing_and_iron_bars_require_pickaxe() {
    let mut auth = authority();
    let session = auth
        .admit(login(6, "Glazier"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let pane_pos = BlockPos::new(5, 64, 5);
    let bars_pos = BlockPos::new(5, 64, 7);
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(5, 63, 5), STONE),
            (BlockPos::new(5, 63, 7), STONE),
            (pane_pos, domain::blocks::GLASS_PANE),
            (bars_pos, domain::blocks::IRON_BARS),
        ],
    );
    let eye = [2.5, 65.62, 5.5];
    let actor = spawn_player(&mut ctx, session, [2.5, 64.0, 5.5], 0.0, 0.0, 0, 0);

    let pane_ctrl = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: look_at(eye, [5.5, 64.5, 5.5]),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let pane_mine = resolve_mine(actor, &pane_ctrl, &ctx.read())
        .unwrap()
        .expect("glass pane mine");
    ctx.transaction().try_mine(pane_mine).unwrap();
    assert!(
        ctx.read().drops(chunk_key()).is_empty(),
        "glass pane should drop nothing"
    );

    let bars_ctrl = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: look_at(eye, [5.5, 64.5, 7.5]),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let bars_bare = resolve_mine(actor, &bars_ctrl, &ctx.read())
        .unwrap()
        .expect("iron bars bare-hand mine");
    ctx.transaction().try_mine(bars_bare).unwrap();
    assert!(
        ctx.read().drops(chunk_key()).is_empty(),
        "iron bars bare-hand mine should drop nothing"
    );

    set_block(&mut ctx, bars_pos, domain::blocks::IRON_BARS);
    let mut inv = *ctx.read().inventory(actor).unwrap();
    inv.slots[0] = ItemStack {
        item: ITEM_IRON_PICKAXE,
        count: 1,
        durability: domain::durability_max(ITEM_IRON_PICKAXE).unwrap(),
    };
    ctx.preload_inventory(actor, inv);
    let bars_pick = resolve_mine(actor, &bars_ctrl, &ctx.read())
        .unwrap()
        .expect("iron bars pickaxe mine");
    ctx.transaction().try_mine(bars_pick).unwrap();
    let read = ctx.read();
    assert!(
        read.drops(chunk_key())
            .iter()
            .any(|d| d.stack.item == ITEM_IRON_BARS && d.stack.count == 1),
        "iron bars pickaxe mine should drop 1 iron bars"
    );
}

#[test]
fn slab_merges_at_y_319_and_wall_torch_raises_straight_post() {
    let mut auth = authority();
    let session = auth
        .admit(login(7, "SkySlab"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let slab_pos = BlockPos::new(5, 319, 5);
    let bottom_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    let base_wall = BlockState::wall(
        false,
        WallSide::Low,
        WallSide::None,
        WallSide::Low,
        WallSide::None,
    )
    .id();
    let wall_a = BlockPos::new(8, 64, 5);
    let wall_b = BlockPos::new(9, 64, 5);
    let wall_c = BlockPos::new(10, 64, 5);
    setup_world(
        &mut ctx,
        &[
            (slab_pos, bottom_slab),
            (BlockPos::new(5, 318, 5), STONE),
            (wall_a, base_wall),
            (wall_b, base_wall),
            (wall_c, base_wall),
        ],
    );
    let eye = [2.5, 319.82, 5.5];
    let actor = spawn_player(
        &mut ctx,
        session,
        [2.5, 318.2, 5.5],
        0.0,
        0.0,
        ITEM_OAK_SLAB,
        1,
    );
    place_from_hand(&mut ctx, actor, look_at(eye, [5.5, 319.5, 5.5]));
    let merged = ctx.read().block(Dimension::OVERWORLD, slab_pos).unwrap();
    assert_eq!(
        state_of(merged).and_then(BlockState::slab_type),
        Some(SlabType::Double)
    );

    // Place a standing torch above the middle straight wall -> raises post (up=true).
    set_block(
        &mut ctx,
        BlockPos::new(9, 65, 5),
        domain::blocks::TORCH_STANDING,
    );
    run_support(&mut ctx);
    let raised = state_of(ctx.read().block(Dimension::OVERWORLD, wall_b).unwrap()).unwrap();
    assert_eq!(raised.wall_up(), Some(true));
}

#[test]
fn stepping_off_ladder_in_one_tick_resets_fall_distance_without_damage() {
    let mut auth = authority();
    let session = auth
        .admit(login(8, "Dropper"), TransportKind::Memory)
        .unwrap();
    let mut ctx = TickContext::harness_full(&mut auth);
    let ladder_pos = BlockPos::new(4, 65, 5);
    setup_world(
        &mut ctx,
        &[
            (BlockPos::new(4, 63, 5), STONE),
            (BlockPos::new(5, 65, 5), COBBLESTONE),
            (ladder_pos, BlockState::ladder(HorizontalFacing::West).id()),
        ],
    );
    let actor_record = ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([4.005, 65.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: false,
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
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes([8; 16]),
            revision: 1,
            display_name: "Dropper".into(),
            current: PlayerLocation {
                dimension: 0,
                position: [4.005, 65.0, 5.5],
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
            armor: [ItemStack::default(); 4],
        }),
    )
    .unwrap();
    let actor = actor_record.key;
    ctx.stage_login(server::core::login_seed::SeededPlayer {
        actor: actor_record,
        inventory: InventoryRecord::empty(),
    });
    // Start inside the ladder cell at x=4 with high fall_distance and step off horizontally.
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        key: actor,
        controls: Some(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: -1,
                move_z: 0,
                jump: false,
            },
            look: LookAngles::try_new(0.0, 0.0).unwrap(),
            actions: HeldActions {
                primary: false,
                eating: false,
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
        air_supply: 300,
        fall_distance: 6.0,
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
    player_motion::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PlayerMotion,
            actor: Some(actor),
            command: None,
            internal: None,
        },
    )
    .unwrap();
    let moved_pos = ctx.read().actor(actor).unwrap().motion.position().get();
    assert!(
        moved_pos[0] < 4.0,
        "expected player to step off ladder cell x=4, got {moved_pos:?}"
    );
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
    assert_eq!(ctx.read().actor(actor).unwrap().survival.health(), 20);
}
