use std::collections::BTreeSet;
use std::f32::consts::{FRAC_PI_2, PI};

use domain::blocks::{
    AIR, ANVIL, BARREL, BED_FOOT_SOUTH, BOOKSHELF, BedPart, BlockId, BlockState, CAMPFIRE,
    CHIPPED_ANVIL, COAL_BLOCK, COMPOSTER, COPPER_BLOCK, DAMAGED_ANVIL, DIAMOND_BLOCK, DyeColor,
    ENCHANTING_TABLE, Facing6, GLOWSTONE, GOLD_BLOCK, GRASS, HorizontalFacing, LANTERN,
    LAPIS_BLOCK, LEAVES, OAK_SIGN, REDSTONE_BLOCK, SAND, SANDSTONE, STONE, WATER_SOURCE, state_of,
};
use domain::items::*;
use domain::{
    BiomeId, BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, ContainerKind,
    CraftingSize, Dimension, FiniteVec3, HeldActions, HotbarSlot, LookAngles, MenuAction,
    MenuClick, MenuTarget, MotionState, MotionStateParts, Movement, PassiveId, PlacementIntent,
    PlayerControl, PlayerControlParts, RejectReason, SurvivalState, SurvivalStateParts, Weather,
    WorldPreset,
};
use engine::native::contracts::world::WorldgenOp;
use engine::native::worldgen::NativeWorldgen;
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockWrite, ChunkKey,
    ChunkRequestId, CloseReason, Deadline, EnvironmentState, InventoryRecord, PassiveAux,
    RecoveredChunk, RuleCall, RuleEffect, RulePhase, RuleReject, RuleTunables, ServerError,
    ServerLimits, SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::acquisition::AcquiredChunkEvent;
use server::core::chunk_retirement::{
    ChunkRetirementPort, RejectedRetiredChunk, RetiredChunk, RetiredChunkId,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::{PreparedChunk, ReadyChunk};
use server::rules::fluids::{self, FluidSchedule};
use server::rules::player_survival::{
    FIRE_HEAT_BONUS_C, LIGHT_BLOCK_HEAT_BONUS_C, TORCH_HEAT_BONUS_C, block_heat_bonus_c,
};
use server::rules::{menu, passives, supports};
use server::state::{AuthorityState, TickContext};
use storage::{
    Chunk, ContainerSnapshot, ItemStack, PassiveMob, PlayerId as StoredPlayerId, PlayerLocation,
    PlayerSave, StorageKind,
};

const DIM: Dimension = Dimension::OVERWORLD;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        seed,
    )
    .expect("authority")
}

fn uuid_bytes(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let id = domain::PlayerId::try_from_bytes(uuid_bytes(tag)).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    state
        .admit(
            admit_login(inbound).expect("admitted"),
            TransportKind::Memory,
        )
        .expect("session")
}

fn env_at(seed: i64, tick: u64, world_time: u64) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick: tick,
        world_time,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1_000,
        difficulty: 2,
        tunables: RuleTunables::source_defaults(),
    }
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: domain::durability_max(item).unwrap_or(0),
        components: None,
    }
}

fn flat_chunk(blocks: &[(BlockPos, u16)]) -> Chunk {
    let mut section_cells = [[0u16; 4096]; 24];
    for x in 0..16 {
        for z in 0..16 {
            section_cells[4][z * 16 + x] = STONE;
        }
    }
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) / 16) as usize;
        let ly = ((pos.y() + 64) % 16) as usize;
        let lx = pos.x().rem_euclid(16) as usize;
        let lz = pos.z().rem_euclid(16) as usize;
        section_cells[sec][ly * 256 + lz * 16 + lx] = block;
    }
    let sections = section_cells
        .iter()
        .map(|cells| {
            if cells.iter().all(|&b| b == cells[0]) {
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: cells[0],
                    palette: Vec::new(),
                    packed: Vec::new(),
                }
            } else {
                let mut packed = vec![0u64; 1024];
                for (i, &block) in cells.iter().enumerate() {
                    packed[i / 4] |= u64::from(block) << ((i % 4) * 15);
                }
                ContainerSnapshot {
                    kind: StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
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

fn player_actor(session: SessionKey, tag: u8, position: [f32; 3], look: LookAngles) -> ActorRecord {
    let save = PlayerSave {
        player_id: StoredPlayerId::from_bytes(uuid_bytes(tag)),
        revision: 1,
        display_name: format!("P{tag}"),
        current: PlayerLocation {
            dimension: 0,
            position,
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
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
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
        .expect("survival"),
        ActorBody::Player(save),
    )
    .expect("player actor")
}

fn player_runtime(session: SessionKey) -> ActorRuntime {
    ActorRuntime {
        key: ActorKey::Player(session),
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
        item_cooldowns: Default::default(),
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz), dy.atan2(horiz)).expect("look")
}

fn craft_grid(cells_3x3: [u16; 9], size: CraftingSize) -> Option<ItemStack> {
    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Crafter");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [4.5, 1.0, 4.5],
        look,
    )))
    .expect("actor");
    let mut inv = InventoryRecord::empty();
    inv.crafting_size = size;
    match size {
        CraftingSize::Workbench => {
            for (i, &item) in cells_3x3.iter().enumerate() {
                if item != ITEM_NONE {
                    inv.crafting[i] = stack(item, 1);
                }
            }
        }
        CraftingSize::Personal => {
            for (dst, src) in [(0, 0), (1, 1), (2, 3), (3, 4)] {
                if cells_3x3[src] != ITEM_NONE {
                    inv.crafting[dst] = stack(cells_3x3[src], 1);
                }
            }
        }
    }
    let actor = ActorKey::Player(session);
    ctx.preload_inventory(actor, inv);
    let target = match size {
        CraftingSize::Workbench => MenuTarget::Workbench,
        CraftingSize::Personal => MenuTarget::Inventory,
    };
    let envelope = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::MenuClick(
            MenuClick::try_new(target, MenuAction::QuickMove { slot: 0 }).expect("click"),
        ),
    })
    .expect("envelope");
    let _ = menu::admit_click(&mut ctx, &envelope);
    let out = ctx.read().inventory(actor).expect("inv").slots[8].clone();
    (out.item != ITEM_NONE && out.count > 0).then_some(out)
}

fn try_place_item(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    look: LookAngles,
    item: u16,
) -> Result<(), RuleReject> {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look)))
        .expect("actor");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(item, 4);
    ctx.preload_inventory(actor, inv);
    let intent = PlacementIntent::try_new(look, 0).expect("intent");
    let resolved = resolve_place(actor, &intent, &ctx.read())?;
    ctx.transaction().try_place(resolved)?;
    Ok(())
}

fn mine_block_drops(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    tool: u16,
) -> Vec<ItemStack> {
    let actor = ActorKey::Player(session);
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look = look_at(eye, target_point);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look)))
        .expect("actor");
    let mut inv = InventoryRecord::empty();
    if tool != ITEM_NONE {
        inv.slots[0] = stack(tool, 1);
    }
    ctx.preload_inventory(actor, inv);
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
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let before = ctx.read().drops(key).len();
    let resolved = resolve_mine(actor, &ctrl, &ctx.read())
        .expect("mine resolves")
        .expect("mine hit");
    ctx.transaction().try_mine(resolved).expect("mine commits");
    ctx.read().drops(key)[before..]
        .iter()
        .map(|d| d.stack.clone())
        .collect()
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
    .expect("support");
}

fn commit_scene(
    state: &mut AuthorityState,
    blocks: &[(BlockPos, u16)],
    env: EnvironmentState,
    players: &[(SessionKey, u8, [f32; 3], LookAngles, InventoryRecord)],
) {
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(blocks)).expect("chunk"));
    ctx.stage(RuleEffect::Environment(env)).expect("env");
    for (session, tag, pos, look, inv) in players {
        ctx.stage(RuleEffect::Actor(player_actor(*session, *tag, *pos, *look)))
            .expect("actor");
        ctx.stage(RuleEffect::Runtime(player_runtime(*session)))
            .expect("runtime");
        ctx.preload_inventory(ActorKey::Player(*session), inv.clone());
    }
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn submit_seq(state: &mut AuthorityState, session: SessionKey, sequence: u64, command: Command) {
    state
        .submit(session, PlayIntent::Sequenced { sequence, command })
        .expect("submit");
}

fn control_with_sneak(look: LookAngles, sneaking: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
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
    })
}

#[test]
fn sandstone_worldgen_crafting_and_pickaxe_gating() {
    let params = world::worldgen_params(42, WorldPreset::Default, DIM, true).expect("params");
    let mut blocks = vec![0u16; domain::BLOCKS_PER_SECTION * domain::SECTIONS_PER_CHUNK];
    let mut biomes = vec![0u8; engine::native::contracts::world::CHUNK_BIOME_VOLUME];
    let mut found_desert_sandstone = false;
    'search: for gx in -32..=32 {
        for gz in -32..=32 {
            let cx = gx * 4;
            let cz = gz * 4;
            NativeWorldgen
                .generate_chunk_with_biomes(&params, [cx, cz], &mut blocks, &mut biomes)
                .expect("generate chunk");
            if !biomes.contains(&BiomeId::DESERT.get()) {
                continue;
            }
            let chunk_x = cx * 16;
            let chunk_z = cz * 16;
            for lx in 0..16 {
                for lz in 0..16 {
                    for y in 40..120 {
                        let cur = blocks[domain::chunk_block_index(BlockPos::new(
                            chunk_x + lx,
                            y,
                            chunk_z + lz,
                        )) as usize];
                        let above = blocks[domain::chunk_block_index(BlockPos::new(
                            chunk_x + lx,
                            y + 1,
                            chunk_z + lz,
                        )) as usize];
                        if cur == SANDSTONE && above == SAND {
                            found_desert_sandstone = true;
                            break 'search;
                        }
                    }
                }
            }
        }
    }
    assert!(
        found_desert_sandstone,
        "desert worldgen must generate sandstone beneath sand"
    );

    assert_eq!(
        craft_grid(
            [ITEM_SAND, ITEM_SAND, 0, ITEM_SAND, ITEM_SAND, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_SANDSTONE, 1))
    );

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Miner");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).expect("chunk"));
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");

    let target_cell = BlockPos::new(5, 1, 5);
    let player_pos = [3.5, 1.0, 5.5];
    let eye = [player_pos[0], player_pos[1] + 1.62, player_pos[2]];
    let look_floor = look_at(eye, [5.5, 1.0, 5.5]);
    try_place_item(&mut ctx, session, 1, player_pos, look_floor, ITEM_SANDSTONE)
        .expect("place sandstone");
    assert_eq!(ctx.read().block(DIM, target_cell), Some(SANDSTONE));
    assert!(
        mine_block_drops(&mut ctx, session, 1, player_pos, [5.5, 1.5, 5.5], ITEM_NONE).is_empty(),
        "sandstone requires a pickaxe for drops"
    );

    try_place_item(&mut ctx, session, 1, player_pos, look_floor, ITEM_SANDSTONE)
        .expect("replace sandstone");
    let drops = mine_block_drops(
        &mut ctx,
        session,
        1,
        player_pos,
        [5.5, 1.5, 5.5],
        ITEM_STONE_PICKAXE,
    );
    assert_eq!(drops, vec![stack(ITEM_SANDSTONE, 1)]);
}

#[test]
fn mineral_blocks_bidirectional_crafting_and_pickaxe_tier_gating() {
    let cases = [
        (ITEM_COAL, ITEM_COAL_BLOCK, COAL_BLOCK, false),
        (ITEM_COPPER_INGOT, ITEM_COPPER_BLOCK, COPPER_BLOCK, false),
        (ITEM_GOLD_INGOT, ITEM_GOLD_BLOCK, GOLD_BLOCK, true),
        (ITEM_REDSTONE, ITEM_REDSTONE_BLOCK, REDSTONE_BLOCK, false),
        (ITEM_LAPIS_LAZULI, ITEM_LAPIS_BLOCK, LAPIS_BLOCK, false),
        (ITEM_DIAMOND, ITEM_DIAMOND_BLOCK, DIAMOND_BLOCK, true),
    ];

    for (material, block_item, block_id, needs_iron) in cases {
        assert_eq!(
            craft_grid([material; 9], CraftingSize::Workbench),
            Some(stack(block_item, 1)),
            "3x3 pack for item {block_item}"
        );
        assert_eq!(
            craft_grid([block_item, 0, 0, 0, 0, 0, 0, 0, 0], CraftingSize::Personal,),
            Some(stack(material, 9)),
            "1x1 unpack for item {block_item}"
        );

        let mut state = authority(7);
        let session = admit_player(&mut state, 1, "Mineral");
        let mut ctx = TickContext::harness_full(&mut state);
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).expect("chunk"));
        ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
            .expect("env");

        let pos = [3.5, 1.0, 5.5];
        let eye = [pos[0], pos[1] + 1.62, pos[2]];
        let look_floor = look_at(eye, [5.5, 1.0, 5.5]);

        try_place_item(&mut ctx, session, 1, pos, look_floor, block_item).expect("place");
        assert_eq!(
            ctx.read().block(DIM, BlockPos::new(5, 1, 5)),
            Some(block_id)
        );
        assert!(
            mine_block_drops(&mut ctx, session, 1, pos, [5.5, 1.5, 5.5], ITEM_NONE).is_empty(),
            "hand must not drop block {block_id}"
        );

        try_place_item(&mut ctx, session, 1, pos, look_floor, block_item).expect("place");
        let stone_drops = mine_block_drops(
            &mut ctx,
            session,
            1,
            pos,
            [5.5, 1.5, 5.5],
            ITEM_STONE_PICKAXE,
        );
        if needs_iron {
            assert!(
                stone_drops.is_empty(),
                "stone pickaxe must not drop iron-tier block {block_id}"
            );
            try_place_item(&mut ctx, session, 1, pos, look_floor, block_item).expect("place");
            let iron_drops = mine_block_drops(
                &mut ctx,
                session,
                1,
                pos,
                [5.5, 1.5, 5.5],
                ITEM_IRON_PICKAXE,
            );
            assert_eq!(iron_drops, vec![stack(block_item, 1)]);
        } else {
            assert_eq!(stone_drops, vec![stack(block_item, 1)]);
        }
    }
}

#[test]
fn lantern_crafting_standing_hanging_waterlogging_support_light_and_heat() {
    assert_eq!(
        craft_grid(
            [ITEM_IRON_INGOT, 0, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal
        ),
        Some(stack(ITEM_IRON_NUGGET, 9))
    );
    assert_eq!(
        craft_grid([ITEM_IRON_NUGGET; 9], CraftingSize::Workbench),
        Some(stack(ITEM_IRON_INGOT, 1))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_TORCH,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_LANTERN, 1))
    );

    assert_eq!(world::block_emission(LANTERN), 15);
    assert_eq!(block_heat_bonus_c(LANTERN), TORCH_HEAT_BONUS_C);

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Lantern");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let ceiling = BlockPos::new(6, 4, 5);
    let mid_air = BlockPos::new(6, 3, 5);
    let bad_wall = BlockPos::new(8, 3, 5);
    let water_cell = BlockPos::new(5, 1, 7);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (ceiling, STONE),
                (bad_wall, LEAVES),
                (water_cell, WATER_SOURCE),
            ]),
        )
        .expect("chunk"),
    );
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");

    let pos = [4.0, 1.0, 5.5];
    let eye = [pos[0], pos[1] + 1.62, pos[2]];

    let look_floor = look_at(eye, [5.5, 1.0, 5.5]);
    try_place_item(&mut ctx, session, 1, pos, look_floor, ITEM_LANTERN).expect("standing lantern");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(5, 1, 5)),
        Some(BlockState::lantern(false, false).id())
    );

    let look_ceiling = look_at(eye, [6.5, 4.0, 5.5]);
    try_place_item(&mut ctx, session, 1, pos, look_ceiling, ITEM_LANTERN).expect("hanging lantern");
    assert_eq!(
        ctx.read().block(DIM, mid_air),
        Some(BlockState::lantern(true, false).id())
    );

    let leaf_viewer = [6.5, 1.5, 6.5];
    let leaf_eye = [leaf_viewer[0], leaf_viewer[1] + 1.62, leaf_viewer[2]];
    let look_side_leaves = look_at(leaf_eye, [8.0, 3.5, 5.5]);
    assert_eq!(
        try_place_item(
            &mut ctx,
            session,
            1,
            leaf_viewer,
            look_side_leaves,
            ITEM_LANTERN,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );

    let look_water_floor = look_at([3.5, 2.62, 7.5], [5.5, 1.0, 7.5]);
    try_place_item(
        &mut ctx,
        session,
        1,
        [3.5, 1.0, 7.5],
        look_water_floor,
        ITEM_LANTERN,
    )
    .expect("waterlogged lantern");
    assert_eq!(
        ctx.read().block(DIM, water_cell),
        Some(BlockState::lantern(false, true).id())
    );

    let drops_before = ctx.read().drops(key).len();
    let ceiling_obs = ctx.read().observation(DIM, ceiling).expect("ceiling obs");
    let under_water_obs = ctx
        .read()
        .observation(DIM, BlockPos::new(5, 0, 7))
        .expect("floor obs");
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![
                BlockWrite::try_new(ceiling_obs, AIR).expect("clear ceiling"),
                BlockWrite::try_new(under_water_obs, AIR).expect("clear floor"),
            ],
        )
        .expect("break supports");
    run_support(&mut ctx);

    assert_eq!(ctx.read().block(DIM, mid_air), Some(AIR));
    assert_eq!(ctx.read().block(DIM, water_cell), Some(WATER_SOURCE));
    let new_drops: Vec<ItemStack> = ctx.read().drops(key)[drops_before..]
        .iter()
        .map(|d| d.stack.clone())
        .collect();
    assert_eq!(new_drops.len(), 2);
    assert!(new_drops.iter().all(|s| *s == stack(ITEM_LANTERN, 1)));
}

#[test]
fn campfire_crafting_water_and_shovel_douse_hazard_heat_and_drops() {
    assert_eq!(
        craft_grid(
            [
                0,
                ITEM_STICK,
                0,
                ITEM_STICK,
                ITEM_COAL,
                ITEM_STICK,
                ITEM_BIRCH_LOG,
                ITEM_SPRUCE_LOG,
                ITEM_ACACIA_LOG,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_CAMPFIRE, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_BIRCH_LOG, 0, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_BIRCH_PLANKS, 4))
    );

    let lit_campfire = BlockState::campfire(HorizontalFacing::North, true, false, false).id();
    let unlit_campfire = BlockState::campfire(HorizontalFacing::North, false, false, false).id();
    assert_eq!(world::block_emission(lit_campfire), 15);
    assert_eq!(world::block_emission(unlit_campfire), 0);
    assert_eq!(block_heat_bonus_c(lit_campfire), FIRE_HEAT_BONUS_C);
    assert_eq!(block_heat_bonus_c(unlit_campfire), 0);

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Camper");
    let dry_pos = BlockPos::new(5, 1, 5);
    let wet_pos = BlockPos::new(5, 1, 7);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_CAMPFIRE, 2);
    inv.slots[1] = stack(ITEM_WATER_BUCKET, 1);
    inv.slots[2] = ItemStack {
        item: ITEM_STONE_SHOVEL,
        count: 1,
        durability: 1,
        components: None,
    };
    let stand = [3.5, 1.0, 5.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];
    let look_dry_floor = look_at(eye, [5.5, 1.0, 5.5]);
    commit_scene(
        &mut state,
        &[(wet_pos, WATER_SOURCE)],
        env_at(7, 0, 6_000),
        &[(session, 1, stand, look_dry_floor, inv)],
    );

    submit_seq(
        &mut state,
        session,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look_dry_floor, 0).expect("place")),
    );
    state.advance_tick_full().expect("tick 1");
    let placed_dry = state
        .settled_read()
        .expect("read")
        .block(DIM, dry_pos)
        .expect("dry campfire");
    let dry_state = state_of(placed_dry).expect("state");
    assert_eq!(dry_state.block(), BlockId::Campfire);
    assert_eq!(dry_state.lit(), Some(true));
    assert!(!dry_state.is_waterlogged());

    let look_wet_floor = look_at(eye, [5.5, 1.0, 7.5]);
    submit_seq(
        &mut state,
        session,
        2,
        Command::PlaceBlock(PlacementIntent::try_new(look_wet_floor, 0).expect("place wet")),
    );
    state.advance_tick_full().expect("tick 2");
    let placed_wet = state
        .settled_read()
        .expect("read")
        .block(DIM, wet_pos)
        .expect("wet campfire");
    let wet_state = state_of(placed_wet).expect("state");
    assert_eq!(wet_state.block(), BlockId::Campfire);
    assert_eq!(wet_state.lit(), Some(false));
    assert!(wet_state.is_waterlogged());

    let look_dry_fire = look_at(eye, [5.5, 1.2, 5.5]);
    submit_seq(
        &mut state,
        session,
        3,
        Command::SelectHotbar(HotbarSlot::new(2).expect("slot 2")),
    );
    submit_seq(
        &mut state,
        session,
        4,
        Command::PlayerInput(control_with_sneak(look_dry_fire, true)),
    );
    submit_seq(&mut state, session, 5, Command::ToggleDoor(look_dry_fire));
    state.advance_tick_full().expect("tick 3");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, dry_pos)
                .unwrap()
        )
        .unwrap()
        .lit(),
        Some(true),
        "sneaking must not douse campfire"
    );

    submit_seq(
        &mut state,
        session,
        6,
        Command::PlayerInput(control_with_sneak(look_dry_fire, false)),
    );
    submit_seq(&mut state, session, 7, Command::ToggleDoor(look_dry_fire));
    state.advance_tick_full().expect("tick 4");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, dry_pos)
                .unwrap()
        )
        .unwrap()
        .lit(),
        Some(false),
        "shovel must douse lit campfire"
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[2],
        ItemStack {
            item: ITEM_BROKEN_STONE_SHOVEL,
            count: 1,
            durability: 0,
            components: None,
        },
        "durability-1 shovel breaks on campfire douse"
    );

    let bucket_fire = BlockPos::new(5, 1, 4);
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        let obs = ctx.read().observation(DIM, bucket_fire).expect("obs");
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(obs, CAMPFIRE).expect("write")],
            )
            .expect("place lit campfire");
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }
    let look_bucket_fire = look_at(eye, [5.5, 1.2, 4.5]);
    submit_seq(
        &mut state,
        session,
        8,
        Command::SelectHotbar(HotbarSlot::new(1).expect("slot 1")),
    );
    submit_seq(
        &mut state,
        session,
        9,
        Command::PlaceWater(look_bucket_fire),
    );
    state.advance_tick_full().expect("tick 5");
    let bucket_state = state_of(
        state
            .settled_read()
            .expect("read")
            .block(DIM, bucket_fire)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bucket_state.block(), BlockId::Campfire);
    assert_eq!(bucket_state.lit(), Some(false));
    assert!(bucket_state.is_waterlogged());

    let mut mine_ctx = TickContext::restage_full(&mut state);
    let drops = mine_block_drops(&mut mine_ctx, session, 1, stand, [5.5, 1.2, 5.5], ITEM_NONE);
    assert_eq!(drops, vec![stack(ITEM_COAL, 2)]);
    drop(mine_ctx);

    let mut hz_state = authority(7);
    let hz_session = admit_player(&mut hz_state, 2, "Walker");
    let fire_cell = BlockPos::new(6, 1, 6);
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    commit_scene(
        &mut hz_state,
        &[(fire_cell, lit_campfire)],
        env_at(7, 0, 6_000),
        &[(
            hz_session,
            2,
            [6.5, 1.4375, 6.5],
            look,
            InventoryRecord::empty(),
        )],
    );
    submit_seq(
        &mut hz_state,
        hz_session,
        1,
        Command::PlayerInput(control_with_sneak(look, true)),
    );
    hz_state.advance_tick_full().expect("sneak tick");
    let sneak_health = hz_state
        .settled_read()
        .expect("read")
        .actor(ActorKey::Player(hz_session))
        .expect("actor")
        .survival
        .health();
    assert_eq!(sneak_health, 20, "sneaking on lit campfire takes no damage");

    submit_seq(
        &mut hz_state,
        hz_session,
        2,
        Command::PlayerInput(control_with_sneak(look, false)),
    );
    hz_state.advance_tick_full().expect("burn tick");
    let burned_health = hz_state
        .settled_read()
        .expect("read")
        .actor(ActorKey::Player(hz_session))
        .expect("actor")
        .survival
        .health();
    assert_eq!(
        burned_health, 19,
        "standing on lit campfire without sneaking deals 1 fire damage"
    );
}

#[test]
fn glowstone_light_heat_dust_drops_and_crafting() {
    assert_eq!(world::block_emission(GLOWSTONE), 15);
    assert_eq!(block_heat_bonus_c(GLOWSTONE), LIGHT_BLOCK_HEAT_BONUS_C);
    assert_eq!(
        craft_grid(
            [
                ITEM_GLOWSTONE_DUST,
                ITEM_GLOWSTONE_DUST,
                0,
                ITEM_GLOWSTONE_DUST,
                ITEM_GLOWSTONE_DUST,
                0,
                0,
                0,
                0,
            ],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_GLOWSTONE, 1))
    );

    let mut seen = [false; 5];
    for x in 2..=13 {
        let mut state = authority(7);
        let session = admit_player(&mut state, 1, "Dust");
        let mut ctx = TickContext::harness_full(&mut state);
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        let cell = BlockPos::new(x, 1, 5);
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, flat_chunk(&[(cell, GLOWSTONE)])).expect("chunk"),
        );
        ctx.stage(RuleEffect::Environment(env_at(7, x as u64, 6_000)))
            .expect("env");
        let drops = mine_block_drops(
            &mut ctx,
            session,
            1,
            [x as f32 + 0.5, 1.0, 3.5],
            [x as f32 + 0.5, 1.5, 5.5],
            ITEM_NONE,
        );
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].item, ITEM_GLOWSTONE_DUST);
        assert!((2..=4).contains(&drops[0].count));
        seen[usize::from(drops[0].count)] = true;
    }
    assert_eq!(seen, [false, false, true, true, true]);
}

#[test]
fn colored_wool_and_beds_craft_place_sleep_mine_and_support_cascade() {
    assert_eq!(
        craft_grid(
            [ITEM_WHITE_WOOL, ITEM_POPPY, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_RED_WOOL, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_WHITE_WOOL, ITEM_DANDELION, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_YELLOW_WOOL, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_RED_WOOL, ITEM_YELLOW_WOOL, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_ORANGE_WOOL, 2))
    );
    assert_eq!(
        craft_grid(
            [ITEM_WHITE_WOOL, ITEM_LAPIS_LAZULI, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_BLUE_WOOL, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_WHITE_WOOL, ITEM_CACTUS, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_GREEN_WOOL, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_BLUE_WOOL, ITEM_GREEN_WOOL, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_CYAN_WOOL, 2))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_RED_WOOL,
                ITEM_RED_WOOL,
                ITEM_RED_WOOL,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                0,
                0,
                0,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_RED_BED, 1))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_CYAN_WOOL,
                ITEM_CYAN_WOOL,
                ITEM_CYAN_WOOL,
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
                0,
                0,
                0,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_CYAN_BED, 1))
    );

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Sleeper");
    let stand = [3.5, 1.0, 5.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];
    let look_floor = look_at(eye, [5.5, 1.0, 5.5]);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_RED_BED, 2);
    inv.slots[1] = stack(ITEM_CYAN_BED, 1);
    commit_scene(
        &mut state,
        &[],
        env_at(7, 0, 14_000),
        &[(session, 1, stand, look_floor, inv)],
    );

    submit_seq(
        &mut state,
        session,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look_floor, 0).expect("place red bed")),
    );
    state.advance_tick_full().expect("place tick");
    let foot_pos = BlockPos::new(5, 1, 5);
    let head_pos = BlockPos::new(6, 1, 5);
    assert_eq!(
        state.settled_read().expect("read").block(DIM, foot_pos),
        Some(BlockState::bed_of(DyeColor::Red, BedPart::Foot, HorizontalFacing::East).id())
    );
    assert_eq!(
        state.settled_read().expect("read").block(DIM, head_pos),
        Some(BlockState::bed_of(DyeColor::Red, BedPart::Head, HorizontalFacing::East).id())
    );

    let look_bed = look_at(eye, [5.5, 1.25, 5.5]);
    submit_seq(&mut state, session, 2, Command::SleepBed(look_bed));
    state.advance_tick_full().expect("sleep tick");
    let rt = &state.residents().runtimes[&ActorKey::Player(session)];
    assert_eq!(
        rt.aux,
        ActorAux::Player {
            respawn: Some((DIM, foot_pos)),
            workbench: None,
        },
        "sleeping in red bed sets respawn anchor to foot cell"
    );
    assert_ne!(
        state
            .residents()
            .sleep_record
            .as_ref()
            .expect("sleep record")
            .day_phase_offset,
        0,
        "single sleeper in red bed skips night to morning"
    );

    let mut ctx = TickContext::restage_full(&mut state);
    let drops = mine_block_drops(
        &mut ctx,
        session,
        1,
        [7.5, 1.0, 5.5],
        [6.5, 1.25, 5.5],
        ITEM_NONE,
    );
    assert_eq!(drops, vec![stack(ITEM_RED_BED, 1)]);
    assert_eq!(ctx.read().block(DIM, foot_pos), Some(AIR));
    assert_eq!(ctx.read().block(DIM, head_pos), Some(AIR));

    let cyan_foot = BlockPos::new(5, 1, 8);
    let cyan_head = BlockPos::new(6, 1, 8);
    let f_obs = ctx.read().observation(DIM, cyan_foot).expect("f obs");
    let h_obs = ctx.read().observation(DIM, cyan_head).expect("h obs");
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![
                BlockWrite::try_new(
                    f_obs,
                    BlockState::bed_of(DyeColor::Cyan, BedPart::Foot, HorizontalFacing::East).id(),
                )
                .unwrap(),
                BlockWrite::try_new(
                    h_obs,
                    BlockState::bed_of(DyeColor::Cyan, BedPart::Head, HorizontalFacing::East).id(),
                )
                .unwrap(),
            ],
        )
        .expect("set cyan bed");
    let f_obs2 = ctx.read().observation(DIM, cyan_foot).expect("f obs 2");
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(f_obs2, AIR).unwrap()],
        )
        .expect("break foot");
    run_support(&mut ctx);
    assert_eq!(ctx.read().block(DIM, cyan_head), Some(AIR));
    assert_eq!(
        BED_FOOT_SOUTH,
        DyeColor::White.bed_block().default_state_id()
    );

    for color in DyeColor::ALL {
        let cell = BlockPos::new(5, 1, 5);
        try_place_item(&mut ctx, session, 1, stand, look_floor, color.wool_item())
            .expect("place wool");
        assert_eq!(
            ctx.read().block(DIM, cell),
            Some(color.wool_block().default_state_id())
        );
        let wool_drops = mine_block_drops(&mut ctx, session, 1, stand, [5.5, 1.5, 5.5], ITEM_NONE);
        assert_eq!(wool_drops, vec![stack(color.wool_item(), 1)]);
    }
}

#[test]
fn anvil_crafting_clockwise_facing_and_pickaxe_drop() {
    assert_eq!(
        craft_grid(
            [
                ITEM_IRON_BLOCK,
                ITEM_IRON_BLOCK,
                ITEM_IRON_BLOCK,
                0,
                ITEM_IRON_INGOT,
                0,
                ITEM_IRON_INGOT,
                ITEM_IRON_INGOT,
                ITEM_IRON_INGOT,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_ANVIL, 1))
    );

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Smith");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).expect("chunk"));
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");

    let pos = [3.5, 1.0, 5.5];
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look_east_floor = look_at(eye, [5.5, 1.0, 5.5]);
    for (item, expected_id) in [
        (ITEM_ANVIL, BlockId::Anvil),
        (ITEM_CHIPPED_ANVIL, BlockId::ChippedAnvil),
        (ITEM_DAMAGED_ANVIL, BlockId::DamagedAnvil),
    ] {
        try_place_item(&mut ctx, session, 1, pos, look_east_floor, item).expect("place anvil");
        let placed = ctx
            .read()
            .block(DIM, BlockPos::new(5, 1, 5))
            .expect("anvil");
        assert_eq!(
            placed,
            BlockState::anvil(expected_id, HorizontalFacing::South)
                .expect("anvil state")
                .id()
        );
        assert!(
            mine_block_drops(&mut ctx, session, 1, pos, [5.5, 1.5, 5.5], ITEM_NONE).is_empty(),
            "anvil requires pickaxe"
        );
        try_place_item(&mut ctx, session, 1, pos, look_east_floor, item).expect("replace anvil");
        let drops = mine_block_drops(
            &mut ctx,
            session,
            1,
            pos,
            [5.5, 1.5, 5.5],
            ITEM_STONE_PICKAXE,
        );
        assert_eq!(drops, vec![stack(item, 1)]);
    }
    assert_eq!(ANVIL, BlockId::Anvil.default_state_id());
    assert_eq!(CHIPPED_ANVIL, BlockId::ChippedAnvil.default_state_id());
    assert_eq!(DAMAGED_ANVIL, BlockId::DamagedAnvil.default_state_id());
}

#[test]
fn enchanting_table_and_bookshelf_chain_cow_leather_light_and_drops() {
    assert_eq!(
        craft_grid(
            [
                ITEM_SUGAR_CANE,
                ITEM_SUGAR_CANE,
                ITEM_SUGAR_CANE,
                0,
                0,
                0,
                0,
                0,
                0
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_PAPER, 3))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_PAPER,
                ITEM_PAPER,
                0,
                ITEM_PAPER,
                ITEM_LEATHER,
                0,
                0,
                0,
                0
            ],
            CraftingSize::Personal,
        ),
        Some(stack(ITEM_BOOK, 1))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
                ITEM_BOOK,
                ITEM_BOOK,
                ITEM_BOOK,
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
                ITEM_BIRCH_PLANKS,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_BOOKSHELF, 1))
    );
    assert_eq!(
        craft_grid(
            [
                0,
                ITEM_BOOK,
                0,
                ITEM_DIAMOND,
                ITEM_OBSIDIAN,
                ITEM_DIAMOND,
                ITEM_OBSIDIAN,
                ITEM_OBSIDIAN,
                ITEM_OBSIDIAN,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_ENCHANTING_TABLE, 1))
    );

    assert_eq!(world::block_emission(ENCHANTING_TABLE), 7);

    let mut saw_leather = false;
    for id in 1..=16u64 {
        let mut state = authority(17);
        let mut ctx = TickContext::harness_full(&mut state);
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).expect("chunk"));
        ctx.stage(RuleEffect::Environment(env_at(17, id, 1_000 + id)))
            .expect("env");
        let cow = ActorRecord::try_new(
            ActorKey::Passive(PassiveId::try_new(id).expect("id")),
            ActorLifecycle::Active,
            DIM,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([4.5, 1.0, 4.5]).expect("pos"),
                velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).expect("look"),
            SurvivalState::try_new(SurvivalStateParts {
                health: 0,
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .expect("survival"),
            ActorBody::Passive(PassiveMob {
                id,
                dimension: 0,
                position: [4.5, 1.0, 4.5],
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 0.0,
                kind: 0,
            }),
        )
        .expect("cow");
        ctx.stage(RuleEffect::Actor(cow)).expect("stage cow");
        ctx.stage(RuleEffect::Runtime(ActorRuntime {
            key: ActorKey::Passive(PassiveId::try_new(id).expect("id")),
            controls: None,
            locomotion: domain::LocomotionState::default(),
            has_view: false,
            reset: false,
            combat: Default::default(),
            hurt_cooldown: 0,
            burn_cooldown: 0,
            air_supply: 0,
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
            item_cooldowns: Default::default(),
        }))
        .expect("rt");
        passives::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PassiveStepDeaths,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .expect("cow death");
        if ctx
            .read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_LEATHER && (1..=2).contains(&d.stack.count))
        {
            saw_leather = true;
            break;
        }
    }
    assert!(saw_leather, "cows must drop leather");

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Enchanter");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).expect("chunk"));
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");
    let pos = [3.5, 1.0, 5.5];
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look_floor = look_at(eye, [5.5, 1.0, 5.5]);

    try_place_item(&mut ctx, session, 1, pos, look_floor, ITEM_BOOKSHELF).expect("place bookshelf");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(5, 1, 5)),
        Some(BOOKSHELF)
    );
    assert_eq!(
        mine_block_drops(&mut ctx, session, 1, pos, [5.5, 1.5, 5.5], ITEM_NONE),
        vec![stack(ITEM_BOOK, 3)]
    );

    try_place_item(&mut ctx, session, 1, pos, look_floor, ITEM_ENCHANTING_TABLE)
        .expect("place enchanting table");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(5, 1, 5)),
        Some(ENCHANTING_TABLE)
    );
    assert!(mine_block_drops(&mut ctx, session, 1, pos, [5.5, 1.4, 5.5], ITEM_NONE).is_empty());
    try_place_item(&mut ctx, session, 1, pos, look_floor, ITEM_ENCHANTING_TABLE)
        .expect("replace enchanting table");
    assert_eq!(
        mine_block_drops(
            &mut ctx,
            session,
            1,
            pos,
            [5.5, 1.4, 5.5],
            ITEM_STONE_PICKAXE
        ),
        vec![stack(ITEM_ENCHANTING_TABLE, 1)]
    );
}

#[test]
fn barrel_6way_facing_storage_multi_viewer_open_sync_and_mining_drops() {
    assert_eq!(
        craft_grid(
            [
                ITEM_OAK_PLANKS,
                ITEM_OAK_SLAB,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                0,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_SLAB,
                ITEM_OAK_PLANKS,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_BARREL, 1))
    );

    let mut state = authority(7);
    let p1 = admit_player(&mut state, 1, "Alice");
    let p2 = admit_player(&mut state, 2, "Bob");
    let wall = BlockPos::new(7, 1, 5);
    let ceiling = BlockPos::new(5, 4, 8);
    let p1_pos = [4.5, 1.0, 5.5];
    let p2_pos = [4.5, 1.0, 6.5];
    let look_east_wall = look_at([4.5, 2.62, 5.5], [7.0, 1.5, 5.5]);
    let mut inv1 = InventoryRecord::empty();
    inv1.slots[0] = stack(ITEM_BARREL, 4);
    inv1.slots[1] = stack(ITEM_DIAMOND, 5);
    commit_scene(
        &mut state,
        &[(wall, STONE), (ceiling, STONE)],
        env_at(7, 0, 6_000),
        &[
            (p1, 1, p1_pos, look_east_wall, inv1),
            (p2, 2, p2_pos, look_east_wall, InventoryRecord::empty()),
        ],
    );

    let barrel_pos = BlockPos::new(6, 1, 5);
    submit_seq(
        &mut state,
        p1,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look_east_wall, 0).expect("place")),
    );
    state.advance_tick_full().expect("place horizontal");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, barrel_pos),
        Some(BlockState::barrel(Facing6::West, false).id())
    );

    {
        let mut pitch_state = authority(7);
        let pitch_p = admit_player(&mut pitch_state, 3, "Pitch");
        let mut ctx = TickContext::harness_full(&mut pitch_state);
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, flat_chunk(&[(ceiling, STONE)])).expect("chunk"),
        );
        ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
            .expect("env");
        let down_look = LookAngles::try_new(0.0, -1.2).expect("look down");
        try_place_item(
            &mut ctx,
            pitch_p,
            3,
            [5.5, 1.0, 9.5],
            down_look,
            ITEM_BARREL,
        )
        .expect("place looking down");
        let down_cell = BlockPos::new(5, 1, 8);
        assert_eq!(
            ctx.read().block(DIM, down_cell),
            Some(BlockState::barrel(Facing6::Up, false).id())
        );

        let up_look = LookAngles::try_new(0.0, 1.2).expect("look up");
        try_place_item(&mut ctx, pitch_p, 3, [5.5, 1.0, 8.9], up_look, ITEM_BARREL)
            .expect("place looking up");
        let up_cell = BlockPos::new(5, 3, 8);
        assert_eq!(
            ctx.read().block(DIM, up_cell),
            Some(BlockState::barrel(Facing6::Down, false).id())
        );
    }

    let barrel_ref = state
        .settled_read()
        .expect("read")
        .container_at(DIM, barrel_pos, ContainerKind::Chest)
        .expect("barrel container slot")
        .reference;
    let look_p1 = look_at([4.5, 2.62, 5.5], [6.5, 1.5, 5.5]);
    let look_p2 = look_at([4.5, 2.62, 6.5], [6.5, 1.5, 5.5]);
    submit_seq(&mut state, p1, 2, Command::OpenContainer(look_p1));
    submit_seq(
        &mut state,
        p1,
        3,
        Command::MenuClick(
            MenuClick::try_new(
                MenuTarget::Container(barrel_ref),
                MenuAction::Swap {
                    slot: 0,
                    hotbar: HotbarSlot::new(1).expect("slot 1"),
                },
            )
            .expect("swap"),
        ),
    );
    state.advance_tick_full().expect("p1 open + store");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, barrel_pos),
        Some(BlockState::barrel(Facing6::West, true).id()),
        "barrel flips open=true when p1 opens"
    );
    submit_seq(&mut state, p2, 1, Command::OpenContainer(look_p2));
    state.advance_tick_full().expect("p2 open");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, barrel_pos),
        Some(BlockState::barrel(Facing6::West, true).id()),
        "barrel remains open=true with two viewers"
    );

    submit_seq(&mut state, p1, 4, Command::CloseContainer);
    state.advance_tick_full().expect("p1 close");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, barrel_pos),
        Some(BlockState::barrel(Facing6::West, true).id()),
        "barrel stays open while another viewer remains"
    );

    state
        .close_session(p2, CloseReason::PeerGone)
        .expect("disconnect p2");
    state.advance_tick_full().expect("after disconnect");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, barrel_pos),
        Some(BlockState::barrel(Facing6::West, false).id()),
        "barrel closes when last viewer disconnects"
    );

    let mut ctx = TickContext::restage_full(&mut state);
    let drops = mine_block_drops(&mut ctx, p1, 1, p1_pos, [6.5, 1.5, 5.5], ITEM_NONE);
    assert!(drops.contains(&stack(ITEM_BARREL, 1)));
    assert!(drops.contains(&stack(ITEM_DIAMOND, 5)));
    assert_eq!(BARREL, BlockId::Barrel.default_state_id());
}

#[test]
fn composter_crafting_feeding_20_tick_ready_timer_and_bone_meal_harvest() {
    assert_eq!(
        craft_grid(
            [
                ITEM_OAK_SLAB,
                0,
                ITEM_OAK_SLAB,
                ITEM_OAK_SLAB,
                0,
                ITEM_OAK_SLAB,
                ITEM_OAK_SLAB,
                ITEM_OAK_SLAB,
                ITEM_OAK_SLAB,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_COMPOSTER, 1))
    );

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Farmer");
    let stand = [3.5, 1.0, 5.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];
    let comp_pos = BlockPos::new(5, 1, 5);
    let look_floor = look_at(eye, [5.5, 1.0, 5.5]);
    let look_comp = look_at(eye, [5.5, 1.5, 5.5]);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_COMPOSTER, 1);
    inv.slots[1] = stack(ITEM_BREAD, 64);
    inv.slots[2] = stack(ITEM_STONE, 8);
    commit_scene(
        &mut state,
        &[],
        env_at(7, 0, 6_000),
        &[(session, 1, stand, look_floor, inv)],
    );

    let mut seq = 1u64;
    submit_seq(
        &mut state,
        session,
        seq,
        Command::PlaceBlock(PlacementIntent::try_new(look_floor, 0).expect("place")),
    );
    seq += 1;
    state.advance_tick_full().expect("place composter");
    assert_eq!(
        state.settled_read().expect("read").block(DIM, comp_pos),
        Some(COMPOSTER)
    );

    submit_seq(
        &mut state,
        session,
        seq,
        Command::SelectHotbar(HotbarSlot::new(2).expect("slot 2")),
    );
    seq += 1;
    submit_seq(&mut state, session, seq, Command::ToggleDoor(look_comp));
    seq += 1;
    state.advance_tick_full().expect("non-compostable");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, comp_pos)
                .unwrap()
        )
        .unwrap()
        .composter_level(),
        Some(0)
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[2].count,
        8
    );

    submit_seq(
        &mut state,
        session,
        seq,
        Command::SelectHotbar(HotbarSlot::new(1).expect("slot 1")),
    );
    seq += 1;
    submit_seq(&mut state, session, seq, Command::ToggleDoor(look_comp));
    seq += 1;
    state.advance_tick_full().expect("feed level 0");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, comp_pos)
                .unwrap()
        )
        .unwrap()
        .composter_level(),
        Some(1)
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[1].count,
        63
    );

    let mut reached_level_7 = false;
    for _ in 0..40 {
        submit_seq(&mut state, session, seq, Command::ToggleDoor(look_comp));
        seq += 1;
        state.advance_tick_full().expect("feed tick");
        let level = state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, comp_pos)
                .unwrap(),
        )
        .unwrap()
        .composter_level();
        if level == Some(7) {
            reached_level_7 = true;
            break;
        }
    }
    assert!(
        reached_level_7,
        "feeding bread must reach composter level 7"
    );

    for step in 1..20 {
        state.advance_tick_full().expect("wait tick");
        assert_eq!(
            state_of(
                state
                    .settled_read()
                    .expect("read")
                    .block(DIM, comp_pos)
                    .unwrap()
            )
            .unwrap()
            .composter_level(),
            Some(7),
            "composter must remain level 7 at wait tick {step}"
        );
    }
    state.advance_tick_full().expect("20th tick");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, comp_pos)
                .unwrap()
        )
        .unwrap()
        .composter_level(),
        Some(8),
        "composter must promote to level 8 after 20 ticks"
    );

    submit_seq(&mut state, session, seq, Command::ToggleDoor(look_comp));
    state.advance_tick_full().expect("harvest bone meal");
    assert_eq!(
        state_of(
            state
                .settled_read()
                .expect("read")
                .block(DIM, comp_pos)
                .unwrap()
        )
        .unwrap()
        .composter_level(),
        Some(0)
    );
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let drops: Vec<ItemStack> = state
        .settled_read()
        .expect("read")
        .drops(key)
        .iter()
        .map(|d| d.stack.clone())
        .collect();
    assert!(
        drops.contains(&stack(ITEM_BONE_MEAL, 1)),
        "harvesting full composter must drop 1 bone meal, got {drops:?}"
    );
}

#[test]
fn oak_sign_crafting_stack_limit_standing_wall_waterlogging_and_support_break() {
    assert_eq!(domain::item_stack_limit(ITEM_OAK_SIGN), Some(16));
    assert_eq!(
        craft_grid(
            [
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                0,
                ITEM_STICK,
                0,
            ],
            CraftingSize::Workbench,
        ),
        Some(stack(ITEM_OAK_SIGN, 3))
    );

    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Writer");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let wall = BlockPos::new(7, 1, 5);
    let ceiling = BlockPos::new(5, 4, 5);
    let water_stand_cell = BlockPos::new(5, 1, 8);
    let water_wall_cell = BlockPos::new(6, 1, 5);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (wall, STONE),
                (ceiling, STONE),
                (water_stand_cell, WATER_SOURCE),
                (water_wall_cell, WATER_SOURCE),
            ]),
        )
        .expect("chunk"),
    );
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");

    let look_north = LookAngles::try_new(0.0, -0.8).expect("yaw 0");
    try_place_item(
        &mut ctx,
        session,
        1,
        [5.5, 1.0, 6.9],
        look_north,
        ITEM_OAK_SIGN,
    )
    .expect("standing sign yaw 0");
    let stand_cell = BlockPos::new(5, 1, 5);
    assert_eq!(
        ctx.read().block(DIM, stand_cell),
        Some(BlockState::oak_sign(8, false).unwrap().id())
    );
    assert!(world::block_collision_box(OAK_SIGN).is_none());

    let look_east = LookAngles::try_new(-FRAC_PI_2, -0.8).expect("yaw -pi/2");
    try_place_item(
        &mut ctx,
        session,
        1,
        [2.1, 1.0, 5.5],
        look_east,
        ITEM_OAK_SIGN,
    )
    .expect("standing sign yaw -pi/2");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(3, 1, 5)),
        Some(BlockState::oak_sign(4, false).unwrap().id())
    );

    let look_south = LookAngles::try_new(PI, -0.8).expect("yaw pi");
    try_place_item(
        &mut ctx,
        session,
        1,
        [9.5, 1.0, 3.9],
        look_south,
        ITEM_OAK_SIGN,
    )
    .expect("standing sign yaw pi");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(9, 1, 5)),
        Some(BlockState::oak_sign(0, false).unwrap().id())
    );

    let look_west = LookAngles::try_new(FRAC_PI_2, -0.8).expect("yaw pi/2");
    try_place_item(
        &mut ctx,
        session,
        1,
        [12.9, 1.0, 5.5],
        look_west,
        ITEM_OAK_SIGN,
    )
    .expect("standing sign yaw pi/2");
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(11, 1, 5)),
        Some(BlockState::oak_sign(12, false).unwrap().id())
    );

    let look_ceiling = look_at([5.5, 2.62, 5.5], [5.5, 4.0, 5.5]);
    assert_eq!(
        try_place_item(
            &mut ctx,
            session,
            1,
            [5.5, 1.0, 5.5],
            look_ceiling,
            ITEM_OAK_SIGN
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );

    let look_water_floor = look_at([3.5, 2.62, 8.5], [5.5, 1.0, 8.5]);
    try_place_item(
        &mut ctx,
        session,
        1,
        [3.5, 1.0, 8.5],
        look_water_floor,
        ITEM_OAK_SIGN,
    )
    .expect("waterlogged standing sign");
    let ws = state_of(ctx.read().block(DIM, water_stand_cell).unwrap()).unwrap();
    assert_eq!(ws.block(), BlockId::OakSign);
    assert!(ws.is_waterlogged());

    let look_wall = look_at([4.5, 2.62, 5.5], [7.0, 1.5, 5.5]);
    try_place_item(
        &mut ctx,
        session,
        1,
        [4.5, 1.0, 5.5],
        look_wall,
        ITEM_OAK_SIGN,
    )
    .expect("waterlogged wall sign");
    assert_eq!(
        ctx.read().block(DIM, water_wall_cell),
        Some(BlockState::oak_wall_sign(HorizontalFacing::West, true).id())
    );

    let drops_before = ctx.read().drops(key).len();
    let floor_obs = ctx.read().observation(DIM, BlockPos::new(5, 0, 8)).unwrap();
    let wall_obs = ctx.read().observation(DIM, wall).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![
                BlockWrite::try_new(floor_obs, AIR).unwrap(),
                BlockWrite::try_new(wall_obs, AIR).unwrap(),
            ],
        )
        .expect("break sign supports");
    run_support(&mut ctx);

    assert_eq!(ctx.read().block(DIM, water_stand_cell), Some(WATER_SOURCE));
    assert_eq!(ctx.read().block(DIM, water_wall_cell), Some(WATER_SOURCE));
    let new_drops: Vec<ItemStack> = ctx.read().drops(key)[drops_before..]
        .iter()
        .map(|d| d.stack.clone())
        .collect();
    assert_eq!(new_drops.len(), 2);
    assert!(new_drops.iter().all(|s| *s == stack(ITEM_OAK_SIGN, 1)));
    assert_eq!(GRASS, BlockId::Grass.default_state_id());
}

#[test]
fn fluid_infinite_source_waterlogging_extinguishes_lit_campfire() {
    let mid = BlockPos::new(5, 2, 5);
    let left = BlockPos::new(4, 2, 5);
    let right = BlockPos::new(6, 2, 5);
    let lit_campfire = BlockState::campfire(HorizontalFacing::North, true, false, false).id();
    let expected = BlockState::campfire(HorizontalFacing::North, false, false, true).id();
    let mut cells = Vec::new();
    for x in 3..=7 {
        for z in 4..=6 {
            cells.push((BlockPos::new(x, 1, z), STONE));
        }
    }
    cells.extend([
        (left, WATER_SOURCE),
        (right, WATER_SOURCE),
        (mid, lit_campfire),
        (BlockPos::new(5, 2, 4), STONE),
        (BlockPos::new(5, 2, 6), STONE),
        (BlockPos::new(3, 2, 5), STONE),
        (BlockPos::new(7, 2, 5), STONE),
        (BlockPos::new(4, 2, 4), STONE),
        (BlockPos::new(4, 2, 6), STONE),
        (BlockPos::new(6, 2, 4), STONE),
        (BlockPos::new(6, 2, 6), STONE),
    ]);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let mut state = authority(77);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&cells)).expect("chunk"));
    ctx.stage(RuleEffect::Environment(env_at(77, 0, 6000)))
        .expect("env");
    let mut schedule = FluidSchedule::new();
    schedule.enqueue_fluid(key, left, 0);
    schedule.enqueue_fluid(key, right, 0);
    for tick in 0..20 {
        fluids::update(&mut schedule, &mut ctx, tick, 5).expect("fluid update");
    }
    assert_eq!(ctx.read().block(DIM, mid), Some(expected));
    assert_eq!(world::block_emission(expected), 0);
}

struct AcceptingRetirement {
    held: Vec<RetiredChunk>,
}

impl ChunkRetirementPort for AcceptingRetirement {
    fn submit(&mut self, owner: RetiredChunk) -> Result<(), RejectedRetiredChunk> {
        self.held.push(owner);
        Ok(())
    }

    fn collect(&mut self, _: usize) -> Result<Vec<RetiredChunkId>, ServerError> {
        Ok(Vec::new())
    }

    fn occupied(&self) -> usize {
        self.held.len()
    }

    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}

fn load_saved_chunk(state: &mut AuthorityState, key: ChunkKey, request_id: u64, chunk: Chunk) {
    state
        .replace_chunk_wants(BTreeSet::from([key]))
        .expect("want");
    let reservation = state.reserve_chunk_load(key).expect("reserve");
    let request = ChunkRequestId::try_new(request_id).expect("req");
    state.bind_chunk_load(reservation, request).expect("bind");
    let prepared = PreparedChunk::try_new(
        key,
        reservation.generation(),
        RecoveredChunk {
            chunk,
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .expect("prepared");
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .expect("offer");
}

#[test]
fn composter_level_7_restores_timer_across_chunk_load_and_retirement() {
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let pos = BlockPos::new(5, 1, 5);
    let level7 = BlockState::composter(7).expect("level 7").id();
    let level8 = BlockState::composter(8).expect("level 8").id();
    let saved = flat_chunk(&[(pos, level7)]);

    let mut restarted = authority(88);
    restarted.enable_live_chunks().expect("live chunks");
    load_saved_chunk(&mut restarted, key, 1, saved.clone());
    for _ in 0..20 {
        restarted.advance_tick_full().expect("tick");
    }
    assert_eq!(
        restarted.settled_read().unwrap().block(DIM, pos),
        Some(level7)
    );
    restarted.advance_tick_full().expect("ready tick");
    assert_eq!(
        restarted.settled_read().unwrap().block(DIM, pos),
        Some(level8)
    );

    let mut reloaded = authority(89);
    reloaded.enable_live_chunks().expect("live chunks");
    load_saved_chunk(&mut reloaded, key, 1, saved.clone());
    for _ in 0..5 {
        reloaded.advance_tick_full().expect("pre-retire tick");
    }
    assert_eq!(
        reloaded.settled_read().unwrap().block(DIM, pos),
        Some(level7)
    );

    reloaded
        .replace_chunk_wants(BTreeSet::new())
        .expect("drop want");
    let mut retirement = AcceptingRetirement { held: Vec::new() };
    let retired = reloaded
        .retire_unwanted_chunks(&mut retirement, 1)
        .expect("retire");
    assert_eq!(retired.retired, 1);

    load_saved_chunk(&mut reloaded, key, 2, saved);
    for _ in 0..20 {
        reloaded.advance_tick_full().expect("post-reload tick");
    }
    assert_eq!(
        reloaded.settled_read().unwrap().block(DIM, pos),
        Some(level7)
    );
    reloaded
        .advance_tick_full()
        .expect("post-reload ready tick");
    assert_eq!(
        reloaded.settled_read().unwrap().block(DIM, pos),
        Some(level8)
    );
}
