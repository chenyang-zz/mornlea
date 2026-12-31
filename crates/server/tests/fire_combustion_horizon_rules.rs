use std::collections::BTreeMap;

use domain::blocks::{
    AIR, BEDROCK, BlockId, BlockState, COAL_BLOCK, DANDELION, FIRE, GLASS, HorizontalFacing,
    LAVA_SOURCE, LEAVES, NETHERRACK, OAK_FENCE, OAK_LOG, OAK_PLANKS, SOUL_FIRE, SOUL_SOIL, STONE,
    SlabType, StairShape, VerticalHalf, WATER_SOURCE, WHITE_CARPET, WHITE_WOOL, block_id, state_of,
};
use domain::items::{
    ITEM_EMPTY_BUCKET, ITEM_FLINT, ITEM_FLINT_AND_STEEL, ITEM_IRON_INGOT, ITEM_IRON_PICKAXE,
    ITEM_NETHERRACK, ITEM_NONE, ITEM_STONE_PICKAXE, ITEM_WATER_BUCKET,
};
use domain::{
    BiomeId, BlockPos, ChatIntent, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts,
    CommandText, CraftingSize, Dimension, FiniteVec3, HeldActions, LookAngles, MenuAction,
    MenuClick, MenuTarget, MotionState, MotionStateParts, Movement, PlacementIntent, PlayerControl,
    PlayerControlParts, PlayerId, RejectReason, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockWrite, ChunkKey,
    EnvironmentState, InventoryRecord, RuleCall, RuleEffect, RulePhase, RuleReject, RuleTunables,
    RuleTunablesParts, ServerLimits, SessionKey, SystemRule, TransportKind,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::step::feed_fire_schedule;
use server::core::world::ReadyChunk;
use server::rules::fire::{self, FireSchedule};
use server::rules::fluids::{self, FluidSchedule};
use server::rules::player_survival::{FIRE_HEAT_BONUS_C, block_heat_bonus_c, nearby_heat_bonus_c};
use server::rules::{menu, player_survival, random_blocks, supports, tools};
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind};

const OVERWORLD: Dimension = Dimension::OVERWORLD;
const DEPTHS: Dimension = Dimension::DEPTHS;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        seed,
    )
    .expect("authority")
}

fn env_with(seed: i64, tick: u64, weather: Weather, random_attempts: u8) -> EnvironmentState {
    let defaults = RuleTunables::source_defaults();
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: defaults.physics(),
        eating_ticks: defaults.eating_ticks(),
        furnace_burn_ticks: defaults.furnace_burn_ticks(),
        furnace_smelt_ticks: defaults.furnace_smelt_ticks(),
        fluid_delay: 5,
        random_attempts,
        interaction_reach: 6.0,
        eye_height: defaults.eye_height(),
        drop_pickup_delay_ticks: defaults.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: defaults.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: defaults.drop_lifetime_ticks(),
    })
    .expect("tunables");
    EnvironmentState {
        seed,
        next_tick: tick,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather,
        weather_remaining: 10_000,
        difficulty: 2,
        tunables,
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

fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn make_chunk_with_biome(cells: &[(BlockPos, u16)], biome: BiomeId) -> Chunk {
    let mut sections = vec![
        ContainerSnapshot {
            kind: StorageKind::Single,
            bits: 0,
            single: AIR,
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
    }
}

fn preload_cells_biome(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    cells: &[(BlockPos, u16)],
    biome: BiomeId,
) {
    let mut by_chunk: BTreeMap<ChunkPos, Vec<(BlockPos, u16)>> = BTreeMap::new();
    for &(pos, block) in cells {
        by_chunk
            .entry(ChunkPos::new(pos.x() >> 4, pos.z() >> 4))
            .or_default()
            .push((pos, block));
    }
    for (pos, chunk_cells) in by_chunk {
        let key = ChunkKey { dimension, pos };
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk_with_biome(&chunk_cells, biome))
                .expect("ready chunk"),
        );
    }
}

fn commit_chunk(
    state: &mut AuthorityState,
    dimension: Dimension,
    pos: ChunkPos,
    cells: &[(BlockPos, u16)],
    biome: BiomeId,
) {
    let mut ctx = TickContext::restage_full(state);
    let key = ChunkKey { dimension, pos };
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key, 1, 1, make_chunk_with_biome(cells, biome)).expect("ready chunk"),
    );
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn build_floor(x0: i32, x1: i32, z0: i32, z1: i32, y: i32, block: u16) -> Vec<(BlockPos, u16)> {
    let mut cells = Vec::new();
    for x in x0..=x1 {
        for z in z0..=z1 {
            cells.push((BlockPos::new(x, y, z), block));
        }
    }
    cells
}

fn uuid_bytes(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn admit_session(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let id = PlayerId::try_from_bytes(uuid_bytes(tag)).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encode")).expect("inbound");
    state
        .admit(
            admit_login(inbound).expect("admitted"),
            TransportKind::Memory,
        )
        .expect("session")
}

fn player_actor(
    session: SessionKey,
    dimension: Dimension,
    position: [f32; 3],
    look: LookAngles,
    health: f32,
) -> ActorRecord {
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid_bytes(session.get() as u8)),
        revision: 1,
        display_name: "FireTester".to_owned(),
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
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        dimension,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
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
        .expect("survival"),
        ActorBody::Player(save),
    )
    .expect("actor")
}

fn player_runtime(session: SessionKey, controls: Option<PlayerControl>) -> ActorRuntime {
    ActorRuntime {
        key: ActorKey::Player(session),
        controls,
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
        item_cooldowns: Default::default(),
    }
}

fn control_with(look: LookAngles, primary: bool, sneaking: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary,
            eating: false,
            sprinting: false,
            sneaking,
        },
    })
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
    let session = admit_session(&mut state, 1, "Crafter");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(7, 0, Weather::Clear, 0)))
        .expect("env");
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        OVERWORLD,
        [4.5, 65.0, 4.5],
        look,
        20.0,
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

fn set_block(ctx: &mut TickContext<'_>, dimension: Dimension, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(dimension, pos).expect("obs");
    let write = BlockWrite::try_new(obs, block).expect("write");
    ctx.transaction()
        .try_system(SystemRule::Support, vec![write])
        .expect("set block");
}

fn support_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Support,
        actor: None,
        command: None,
        internal: None,
    }
}

fn live_block(state: &mut AuthorityState, dimension: Dimension, pos: BlockPos) -> Option<u16> {
    let ctx = TickContext::restage_full(state);
    ctx.read().block(dimension, pos)
}

fn live_drops_empty(state: &mut AuthorityState, dimension: Dimension, pos: BlockPos) -> bool {
    let ctx = TickContext::restage_full(state);
    ctx.read().drops(chunk_key(dimension, pos)).is_empty()
}

fn install_active_player(
    state: &mut AuthorityState,
    tag: u8,
    dimension: Dimension,
    position: [f32; 3],
    look: LookAngles,
    inventory: InventoryRecord,
    weather: Weather,
) -> SessionKey {
    let session = admit_session(state, tag, "Player");
    let mut ctx = TickContext::restage_full(state);
    ctx.stage(RuleEffect::Environment(env_with(42, 0, weather, 0)))
        .expect("env");
    ctx.stage(RuleEffect::Actor(player_actor(
        session, dimension, position, look, 20.0,
    )))
    .expect("actor");
    ctx.stage(RuleEffect::Runtime(player_runtime(session, None)))
        .expect("runtime");
    ctx.preload_inventory(ActorKey::Player(session), inventory);
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
    session
}

#[test]
fn flint_and_steel_crafting_and_slash_commands() {
    let expected = ItemStack {
        item: ITEM_FLINT_AND_STEEL,
        count: 1,
        durability: 64,
        components: None,
    };
    assert_eq!(
        craft_grid(
            [ITEM_IRON_INGOT, ITEM_FLINT, 0, 0, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(expected.clone()),
        "2x2 personal grid must craft flint and steel"
    );
    assert_eq!(
        craft_grid(
            [0, ITEM_FLINT, 0, ITEM_IRON_INGOT, 0, 0, 0, 0, 0],
            CraftingSize::Personal,
        ),
        Some(expected.clone()),
        "2x2 personal grid must accept shapeless diagonal placement"
    );
    assert_eq!(
        craft_grid(
            [ITEM_FLINT, 0, 0, 0, 0, 0, 0, 0, ITEM_IRON_INGOT],
            CraftingSize::Workbench,
        ),
        Some(expected.clone()),
        "3x3 workbench grid must accept any shapeless pair"
    );

    let mut state = authority(42);
    let floor = build_floor(0, 15, 0, 15, 63, STONE);
    commit_chunk(
        &mut state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &floor,
        BiomeId::PLAINS,
    );
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    let session = install_active_player(
        &mut state,
        1,
        OVERWORLD,
        [4.5, 64.0, 4.5],
        look,
        InventoryRecord::empty(),
        Weather::Clear,
    );

    for cmd in ["/give flint_and_steel", "/give netherrack 8"] {
        state
            .submit(
                session,
                PlayIntent::Chat(
                    ChatIntent::try_new(CommandText::try_from_canonical(cmd.to_owned()).unwrap())
                        .unwrap(),
                ),
            )
            .expect("submit give");
    }
    state.advance_tick_full().expect("tick");
    let inv = &state.residents().inventories[&ActorKey::Player(session)];
    assert_eq!(inv.slots[0], expected);
    assert_eq!(inv.slots[1], stack(ITEM_NETHERRACK, 8));

    let mut ctx = TickContext::restage_full(&mut state);
    let actor = ActorKey::Player(session);
    let eye = [4.5, 64.0 + domain::mining::DEFAULT_EYE_HEIGHT, 4.5];
    let target_floor = BlockPos::new(6, 63, 4);
    let placed_pos = BlockPos::new(6, 64, 4);
    let place_look = look_at(eye, [6.5, 64.0, 4.5]);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        OVERWORLD,
        [4.5, 64.0, 4.5],
        place_look,
        20.0,
    )))
    .expect("actor");
    let intent = PlacementIntent::try_new(place_look, 1).expect("intent");
    let resolved = resolve_place(actor, &intent, &ctx.read()).expect("place netherrack");
    ctx.transaction().try_place(resolved).expect("commit place");
    assert_eq!(ctx.read().block(OVERWORLD, placed_pos), Some(NETHERRACK));

    let mine_look = look_at(eye, [6.5, 64.5, 4.5]);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        OVERWORLD,
        [4.5, 64.0, 4.5],
        mine_look,
        20.0,
    )))
    .expect("actor");
    let mut bare_inv = InventoryRecord::empty();
    ctx.preload_inventory(actor, bare_inv.clone());
    let bare_mine = resolve_mine(actor, &control_with(mine_look, true, false), &ctx.read())
        .expect("mine")
        .expect("resolved");
    ctx.transaction().try_mine(bare_mine).expect("commit bare");
    assert_eq!(ctx.read().block(OVERWORLD, placed_pos), Some(AIR));
    assert!(
        ctx.read()
            .drops(chunk_key(OVERWORLD, target_floor))
            .is_empty()
    );

    set_block(&mut ctx, OVERWORLD, placed_pos, NETHERRACK);
    bare_inv.slots[0] = stack(ITEM_STONE_PICKAXE, 1);
    ctx.preload_inventory(actor, bare_inv.clone());
    let pick_mine = resolve_mine(actor, &control_with(mine_look, true, false), &ctx.read())
        .expect("mine")
        .expect("resolved");
    ctx.transaction().try_mine(pick_mine).expect("commit pick");
    assert_eq!(ctx.read().block(OVERWORLD, placed_pos), Some(AIR));
    let view = ctx.read();
    let drops = view.drops(chunk_key(OVERWORLD, placed_pos));
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].stack.item, ITEM_NETHERRACK);
    assert_eq!(drops[0].stack.count, 1);
}

#[test]
fn flint_and_steel_lights_fire_soul_fire_and_campfires_with_durability_wear() {
    let mut state = authority(11);
    let session = admit_session(&mut state, 1, "Igniter");
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(11, 1, Weather::Clear, 0)))
        .expect("env");

    let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
    let soul_base = BlockPos::new(6, 63, 6);
    let flooded_cell = BlockPos::new(4, 64, 6);
    let floating_plank = BlockPos::new(8, 66, 4);
    let floating_stone = BlockPos::new(8, 66, 6);
    let unlit_dry_camp = BlockPos::new(6, 64, 8);
    let unlit_wet_camp = BlockPos::new(4, 64, 8);
    let sneak_camp = BlockPos::new(2, 64, 8);
    let unlit_dry_id = BlockState::campfire(HorizontalFacing::North, false, false, false).id();
    let unlit_wet_id = BlockState::campfire(HorizontalFacing::North, false, false, true).id();
    cells.retain(|(pos, _)| *pos != soul_base);
    cells.extend([
        (soul_base, SOUL_SOIL),
        (flooded_cell, WATER_SOURCE),
        (floating_plank, OAK_PLANKS),
        (floating_stone, STONE),
        (unlit_dry_camp, unlit_dry_id),
        (unlit_wet_camp, unlit_wet_id),
        (sneak_camp, unlit_dry_id),
    ]);
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);

    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_FLINT_AND_STEEL, 1);
    ctx.preload_inventory(actor, inv);

    let place_at = |ctx: &mut TickContext<'_>,
                    stand: [f32; 3],
                    aim: [f32; 3],
                    sneaking: bool|
     -> Result<(), RuleReject> {
        let eye = [
            stand[0],
            stand[1] + domain::mining::DEFAULT_EYE_HEIGHT,
            stand[2],
        ];
        let look = look_at(eye, aim);
        ctx.stage(RuleEffect::Actor(player_actor(
            session, OVERWORLD, stand, look, 20.0,
        )))
        .expect("actor");
        ctx.stage(RuleEffect::Runtime(player_runtime(
            session,
            Some(control_with(look, false, sneaking)),
        )))
        .expect("runtime");
        let intent = PlacementIntent::try_new(look, 0).expect("intent");
        let resolved = resolve_place(actor, &intent, &ctx.read())?;
        ctx.transaction().try_place(resolved)?;
        Ok(())
    };

    place_at(&mut ctx, [4.5, 64.0, 4.5], [6.5, 64.0, 4.5], false).expect("light on stone");
    assert_eq!(
        ctx.read().block(OVERWORLD, BlockPos::new(6, 64, 4)),
        Some(FIRE)
    );
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        63
    );

    let occ_err = place_at(&mut ctx, [2.5, 64.0, 6.5], [4.5, 64.0, 6.5], false);
    assert_eq!(occ_err, Err(RuleReject::Wire(RejectReason::Occupied)));
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        63
    );

    place_at(&mut ctx, [6.5, 64.0, 4.5], [8.0, 66.5, 4.5], false)
        .expect("light floating plank side");
    assert_eq!(
        ctx.read().block(OVERWORLD, BlockPos::new(7, 66, 4)),
        Some(FIRE)
    );
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        62
    );

    let invalid_err = place_at(&mut ctx, [6.5, 64.0, 6.5], [8.0, 66.5, 6.5], false);
    assert_eq!(
        invalid_err,
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        62
    );

    place_at(&mut ctx, [4.5, 64.0, 6.5], [6.5, 64.0, 6.5], false).expect("light soul fire");
    assert_eq!(
        ctx.read().block(OVERWORLD, BlockPos::new(6, 64, 6)),
        Some(SOUL_FIRE)
    );
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        61
    );

    place_at(&mut ctx, [6.5, 64.0, 6.5], [6.5, 64.3, 8.5], false).expect("relight campfire");
    let relit =
        state_of(ctx.read().block(OVERWORLD, unlit_dry_camp).expect("camp")).expect("state");
    assert_eq!(relit.block(), BlockId::Campfire);
    assert_eq!(relit.lit(), Some(true));
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        60
    );

    let wet_err = place_at(&mut ctx, [4.5, 64.0, 6.5], [4.5, 64.4375, 8.5], false);
    assert_eq!(wet_err, Err(RuleReject::Wire(RejectReason::InvalidBlock)));
    let still_wet =
        state_of(ctx.read().block(OVERWORLD, unlit_wet_camp).expect("camp")).expect("state");
    assert_eq!(still_wet.lit(), Some(false));
    assert_eq!(still_wet.waterlogged(), Some(true));
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        60
    );

    place_at(&mut ctx, [2.5, 64.0, 6.5], [2.5, 64.2, 8.0], true).expect("sneak past campfire");
    assert_eq!(
        ctx.read().block(OVERWORLD, BlockPos::new(2, 64, 7)),
        Some(FIRE)
    );
    let still_unlit =
        state_of(ctx.read().block(OVERWORLD, sneak_camp).expect("camp")).expect("state");
    assert_eq!(still_unlit.lit(), Some(false));
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0].durability,
        59
    );

    let mut last_use_inv = ctx.read().inventory(actor).expect("inv").clone();
    last_use_inv.slots[0] = ItemStack {
        item: ITEM_FLINT_AND_STEEL,
        count: 1,
        durability: 1,
        components: None,
    };
    ctx.preload_inventory(actor, last_use_inv);
    place_at(&mut ctx, [4.5, 64.0, 4.5], [4.5, 64.0, 2.5], false).expect("final flint use");
    assert_eq!(
        ctx.read().block(OVERWORLD, BlockPos::new(4, 64, 2)),
        Some(FIRE)
    );
    assert_eq!(
        ctx.read().inventory(actor).expect("inv").slots[0],
        ItemStack::default()
    );
}

#[test]
fn fire_ages_spreads_burns_flammables_zero_drops_and_spares_waterlogged_and_stone() {
    let mut iso_state = authority(42);
    let mut iso_cells = build_floor(0, 15, 0, 15, 63, STONE);
    let iso_fire = BlockPos::new(8, 64, 8);
    iso_cells.push((iso_fire, FIRE));
    commit_chunk(
        &mut iso_state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &iso_cells,
        BiomeId::PLAINS,
    );
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    install_active_player(
        &mut iso_state,
        1,
        OVERWORLD,
        [2.5, 64.0, 2.5],
        look,
        InventoryRecord::empty(),
        Weather::Clear,
    );

    let mut max_seen_age = 0u8;
    let mut extinguished_tick = None;
    for tick in 1..=600u64 {
        iso_state.advance_tick_full().expect("tick");
        let block = live_block(&mut iso_state, OVERWORLD, iso_fire).expect("block");
        if block == AIR {
            extinguished_tick = Some(tick);
            break;
        }
        if let Some(age) = state_of(block).and_then(BlockState::age) {
            max_seen_age = max_seen_age.max(age);
        }
    }
    assert!(
        max_seen_age > 0,
        "isolated fire must advance age before extinguishing"
    );
    assert!(
        extinguished_tick.is_some(),
        "isolated fire on non-infiniburn stone with no flammable neighbors must extinguish after age > 3"
    );

    let mut state = authority(17);
    let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
    let netherrack_pos = BlockPos::new(7, 63, 7);
    let fire_origin = BlockPos::new(7, 64, 7);
    cells.retain(|(pos, _)| *pos != netherrack_pos);
    cells.push((netherrack_pos, NETHERRACK));
    cells.push((fire_origin, FIRE));

    let flammable_positions = [
        (BlockPos::new(8, 64, 7), OAK_PLANKS),
        (BlockPos::new(9, 64, 7), WHITE_WOOL),
        (BlockPos::new(10, 64, 7), OAK_LOG),
        (BlockPos::new(8, 64, 8), LEAVES),
        (BlockPos::new(8, 64, 6), WHITE_CARPET),
        (BlockPos::new(7, 64, 8), DANDELION),
        (BlockPos::new(9, 64, 8), WHITE_WOOL),
        (BlockPos::new(9, 65, 7), OAK_PLANKS),
    ];
    cells.extend(flammable_positions);

    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Top)
        .expect("oak slab")
        .with_waterlogged(true)
        .expect("wl slab")
        .id();
    let wl_fence = state_of(OAK_FENCE)
        .expect("oak fence")
        .with_waterlogged(true)
        .expect("wl fence")
        .id();
    let wl_stairs = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Top,
        StairShape::Straight,
    )
    .expect("oak stairs")
    .with_waterlogged(true)
    .expect("wl stairs")
    .id();
    let immune_positions = [
        (BlockPos::new(6, 63, 7), wl_slab),
        (BlockPos::new(7, 63, 6), wl_fence),
        (BlockPos::new(6, 63, 6), wl_stairs),
        (BlockPos::new(6, 64, 8), STONE),
        (BlockPos::new(6, 65, 7), GLASS),
    ];
    for &(pos, _) in &immune_positions {
        cells.retain(|(p, _)| *p != pos);
    }
    cells.extend(immune_positions);

    commit_chunk(
        &mut state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &cells,
        BiomeId::PLAINS,
    );
    install_active_player(
        &mut state,
        2,
        OVERWORLD,
        [2.5, 64.0, 2.5],
        look,
        InventoryRecord::empty(),
        Weather::Clear,
    );

    let mut saw_spread_fire = false;
    for _ in 1..=900 {
        state.advance_tick_full().expect("tick");
        for y in 64..=66 {
            for z in 5..=11 {
                for x in 5..=11 {
                    let p = BlockPos::new(x, y, z);
                    if p == fire_origin {
                        continue;
                    }
                    if live_block(&mut state, OVERWORLD, p).and_then(block_id)
                        == Some(BlockId::Fire)
                    {
                        saw_spread_fire = true;
                    }
                }
            }
        }
    }

    assert!(
        saw_spread_fire,
        "fire must spread to nearby flammable cells"
    );
    let burned_count = flammable_positions
        .iter()
        .filter(|&&(pos, original)| live_block(&mut state, OVERWORLD, pos) != Some(original))
        .count();
    assert!(
        burned_count >= 4,
        "expected flammable blocks to burn away, only {burned_count} burned"
    );
    assert!(
        live_drops_empty(&mut state, OVERWORLD, fire_origin),
        "burning flammable blocks must produce zero item drops"
    );
    for (pos, expected_block) in immune_positions {
        assert_eq!(
            live_block(&mut state, OVERWORLD, pos),
            Some(expected_block),
            "waterlogged wood, stone, and glass at {pos:?} must never burn"
        );
    }
}

#[test]
fn permanent_burn_bases_netherrack_and_soul_fire_semantics() {
    let mut ow_state = authority(23);
    let mut ow_cells = build_floor(0, 15, 0, 15, 63, STONE);
    let nr = BlockPos::new(7, 63, 7);
    let nr_fire = BlockPos::new(7, 64, 7);
    let nr_wood = BlockPos::new(8, 64, 7);
    ow_cells.retain(|(p, _)| *p != nr);
    ow_cells.extend([(nr, NETHERRACK), (nr_fire, FIRE), (nr_wood, OAK_PLANKS)]);
    commit_chunk(
        &mut ow_state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &ow_cells,
        BiomeId::PLAINS,
    );
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    install_active_player(
        &mut ow_state,
        1,
        OVERWORLD,
        [2.5, 64.0, 2.5],
        look,
        InventoryRecord::empty(),
        Weather::Rain,
    );
    for _ in 1..=2_500 {
        ow_state.advance_tick_full().expect("ow rain tick");
    }
    let nr_state =
        state_of(live_block(&mut ow_state, OVERWORLD, nr_fire).expect("nr fire")).expect("state");
    assert_eq!(nr_state.block(), BlockId::Fire);
    assert_eq!(
        nr_state.age(),
        Some(15),
        "netherrack fire must reach age 15 and stay permanently lit in rain"
    );
    assert_ne!(
        live_block(&mut ow_state, OVERWORLD, nr_wood),
        Some(OAK_PLANKS),
        "infiniburn netherrack fire must still burn adjacent wood"
    );

    let mut dep_state = authority(29);
    let mut dep_cells = build_floor(0, 15, 0, 15, 63, STONE);
    dep_cells.retain(|(p, _)| *p != nr);
    dep_cells.extend([(nr, NETHERRACK), (nr_fire, FIRE)]);
    commit_chunk(
        &mut dep_state,
        DEPTHS,
        ChunkPos::new(0, 0),
        &dep_cells,
        BiomeId::DEPTHS,
    );
    install_active_player(
        &mut dep_state,
        2,
        DEPTHS,
        [2.5, 64.0, 2.5],
        look,
        InventoryRecord::empty(),
        Weather::Clear,
    );
    for _ in 1..=2_500 {
        dep_state.advance_tick_full().expect("depths tick");
    }
    let dep_fire_state =
        state_of(live_block(&mut dep_state, DEPTHS, nr_fire).expect("dep fire")).expect("state");
    assert_eq!(dep_fire_state.block(), BlockId::Fire);
    assert_eq!(dep_fire_state.age(), Some(15));

    let mut soul_state = authority(31);
    let mut soul_cells = build_floor(0, 15, 0, 15, 63, STONE);
    let soul_base = BlockPos::new(7, 63, 7);
    let soul_fire = BlockPos::new(7, 64, 7);
    let soul_adj = [
        (BlockPos::new(8, 64, 7), OAK_PLANKS),
        (BlockPos::new(6, 64, 7), WHITE_WOOL),
        (BlockPos::new(7, 64, 8), OAK_PLANKS),
    ];
    soul_cells.retain(|(p, _)| *p != soul_base);
    soul_cells.extend([(soul_base, SOUL_SOIL), (soul_fire, SOUL_FIRE)]);
    soul_cells.extend(soul_adj);
    commit_chunk(
        &mut soul_state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &soul_cells,
        BiomeId::PLAINS,
    );
    install_active_player(
        &mut soul_state,
        3,
        OVERWORLD,
        [2.5, 64.0, 2.5],
        look,
        InventoryRecord::empty(),
        Weather::Rain,
    );
    for _ in 1..=500 {
        soul_state.advance_tick_full().expect("soul tick");
    }
    assert_eq!(
        live_block(&mut soul_state, OVERWORLD, soul_fire),
        Some(SOUL_FIRE)
    );
    for (pos, expected_block) in soul_adj {
        assert_eq!(
            live_block(&mut soul_state, OVERWORLD, pos),
            Some(expected_block),
            "soul fire must never burn or spread to adjacent flammable block at {pos:?}"
        );
    }

    for (fire_block, expected_health) in [(FIRE, 19.0_f32), (SOUL_FIRE, 18.0_f32)] {
        let mut dmg_auth = authority(5);
        let session = admit_session(&mut dmg_auth, 1, "Victim");
        let actor = ActorKey::Player(session);
        let mut ctx = TickContext::harness_full(&mut dmg_auth);
        ctx.stage(RuleEffect::Environment(env_with(5, 1, Weather::Clear, 0)))
            .expect("env");
        let mut cells = build_floor(0, 7, 0, 7, 63, STONE);
        let base_pos = BlockPos::new(3, 63, 3);
        cells.retain(|(p, _)| *p != base_pos);
        cells.push((base_pos, SOUL_SOIL));
        cells.push((BlockPos::new(3, 64, 3), fire_block));
        preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            OVERWORLD,
            [3.5, 64.0, 3.5],
            look,
            20.0,
        )))
        .expect("actor");
        ctx.stage(RuleEffect::Runtime(player_runtime(session, None)))
            .expect("runtime");
        ctx.preload_inventory(actor, InventoryRecord::empty());
        player_survival::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::PlayerPostPhysics,
                actor: Some(actor),
                command: None,
                internal: None,
            },
        )
        .expect("post physics");
        let health = match &ctx.read().actor(actor).expect("actor").body {
            ActorBody::Player(save) => save.health,
            _ => panic!("expected player"),
        };
        assert_eq!(
            health, expected_health,
            "contact damage for block {fire_block}"
        );
        assert_eq!(block_heat_bonus_c(fire_block), FIRE_HEAT_BONUS_C);
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), OVERWORLD, [4.5, 64.0, 3.5]),
            FIRE_HEAT_BONUS_C
        );
    }

    let mut conv_auth = authority(37);
    let mut ctx = TickContext::harness_full(&mut conv_auth);
    ctx.stage(RuleEffect::Environment(env_with(37, 1, Weather::Clear, 0)))
        .expect("env");
    let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
    let p_soul_break = BlockPos::new(3, 64, 3);
    let p_convert_support = BlockPos::new(6, 64, 6);
    let p_convert_tick = BlockPos::new(9, 64, 9);
    cells.retain(|(p, _)| *p != BlockPos::new(3, 63, 3) && *p != BlockPos::new(9, 63, 9));
    cells.extend([
        (BlockPos::new(3, 63, 3), SOUL_SOIL),
        (p_soul_break, SOUL_FIRE),
        (p_convert_support, BlockState::fire(5).expect("fire 5").id()),
        (BlockPos::new(9, 63, 9), SOUL_SOIL),
        (p_convert_tick, FIRE),
    ]);
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);

    set_block(&mut ctx, OVERWORLD, BlockPos::new(3, 63, 3), AIR);
    set_block(&mut ctx, OVERWORLD, BlockPos::new(6, 63, 6), SOUL_SOIL);
    supports::run(&mut ctx, support_call()).expect("supports");
    assert_eq!(ctx.read().block(OVERWORLD, p_soul_break), Some(AIR));
    assert!(
        ctx.read()
            .drops(chunk_key(OVERWORLD, p_soul_break))
            .is_empty()
    );
    assert_eq!(
        ctx.read().block(OVERWORLD, p_convert_support),
        Some(SOUL_FIRE)
    );

    let mut fire_sched = FireSchedule::new();
    fire_sched.enqueue(OVERWORLD, p_convert_tick, 1);
    fire::advance(
        &mut ctx,
        1,
        &mut fire_sched,
        &[chunk_key(OVERWORLD, p_convert_tick)],
    )
    .expect("fire advance");
    assert_eq!(ctx.read().block(OVERWORLD, p_convert_tick), Some(SOUL_FIRE));
    assert_eq!(fire_sched.due(OVERWORLD, p_convert_tick), None);

    let mut lava_auth = authority(7);
    let mut lava_ctx = TickContext::harness_full(&mut lava_auth);
    let mut lava_cells = build_floor(0, 15, 0, 15, 63, STONE);
    let lava_pos = BlockPos::new(8, 64, 8);
    lava_cells.push((lava_pos, LAVA_SOURCE));
    for dz in -1..=1 {
        for dx in -1..=1 {
            if dx == 0 && dz == 0 {
                continue;
            }
            lava_cells.push((BlockPos::new(8 + dx, 64, 8 + dz), SOUL_SOIL));
            lava_cells.push((BlockPos::new(8 + dx, 66, 8 + dz), OAK_PLANKS));
        }
    }
    preload_cells_biome(&mut lava_ctx, OVERWORLD, &lava_cells, BiomeId::PLAINS);
    let key = chunk_key(OVERWORLD, lava_pos);
    let mut saw_soul_fire = false;
    for tick in 1..=1200u64 {
        lava_ctx
            .stage(RuleEffect::Environment(env_with(
                7,
                tick,
                Weather::Clear,
                64,
            )))
            .expect("env");
        random_blocks::advance(&mut lava_ctx, &[key]).expect("random");
        for dz in -1..=1 {
            for dx in -1..=1 {
                if lava_ctx
                    .read()
                    .block(OVERWORLD, BlockPos::new(8 + dx, 65, 8 + dz))
                    == Some(SOUL_FIRE)
                {
                    saw_soul_fire = true;
                    break;
                }
            }
        }
        if saw_soul_fire {
            break;
        }
    }
    assert!(
        saw_soul_fire,
        "lava ignition directly over soul soil must create soul fire"
    );
}

#[test]
fn rain_extinguishes_exposed_non_infiniburn_fire_but_spares_roofed_and_desert_fire() {
    let fire_pos = BlockPos::new(8, 65, 8);
    let base_pos = BlockPos::new(8, 64, 8);

    let run_scenario =
        |biome: BiomeId, roofed: bool, max_ticks: u64| -> (Option<u64>, Option<u16>) {
            let mut state = authority(42);
            let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
            cells.push((base_pos, COAL_BLOCK));
            cells.push((fire_pos, FIRE));
            if roofed {
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        cells.push((BlockPos::new(8 + dx, 68, 8 + dz), STONE));
                    }
                }
            }
            commit_chunk(&mut state, OVERWORLD, ChunkPos::new(0, 0), &cells, biome);
            let look = LookAngles::try_new(0.0, 0.0).expect("look");
            install_active_player(
                &mut state,
                1,
                OVERWORLD,
                [2.5, 64.0, 2.5],
                look,
                InventoryRecord::empty(),
                Weather::Rain,
            );
            for tick in 1..=max_ticks {
                state.advance_tick_full().expect("rain tick");
                if live_block(&mut state, OVERWORLD, fire_pos) == Some(AIR) {
                    return (Some(tick), live_block(&mut state, OVERWORLD, base_pos));
                }
            }
            (None, live_block(&mut state, OVERWORLD, base_pos))
        };

    let (exposed_tick, exposed_base) = run_scenario(BiomeId::PLAINS, false, 600);
    let extinguish_tick = exposed_tick.expect("exposed fire in plains rain must extinguish");
    assert_eq!(
        exposed_base,
        Some(COAL_BLOCK),
        "coal block base must still be intact, proving rain extinguished the fire"
    );

    let (roofed_tick, _) = run_scenario(BiomeId::PLAINS, true, extinguish_tick);
    assert_eq!(
        roofed_tick, None,
        "roofed fire under 3x3 stone cover must stay lit through tick {extinguish_tick}"
    );

    let (desert_tick, _) = run_scenario(BiomeId::DESERT, false, extinguish_tick);
    assert_eq!(
        desert_tick, None,
        "desert biome fire must stay lit through tick {extinguish_tick}"
    );
}

#[test]
fn water_bucket_and_flowing_water_extinguish_fire_and_soul_fire() {
    let mut state = authority(19);
    let session = admit_session(&mut state, 1, "Firefighter");
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(19, 1, Weather::Clear, 0)))
        .expect("env");

    let direct_fire = BlockPos::new(6, 64, 4);
    let direct_soul = BlockPos::new(6, 64, 6);
    let adj_fire = BlockPos::new(6, 64, 8);
    let adj_soul = BlockPos::new(6, 64, 10);
    let wash_src = BlockPos::new(2, 64, 12);
    let wash_fire = BlockPos::new(3, 64, 12);
    let wash_soul = BlockPos::new(1, 64, 12);

    let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
    cells.retain(|(p, _)| {
        *p != BlockPos::new(6, 63, 6)
            && *p != BlockPos::new(6, 63, 10)
            && *p != BlockPos::new(1, 63, 12)
    });
    cells.extend([
        (BlockPos::new(6, 63, 6), SOUL_SOIL),
        (BlockPos::new(6, 63, 10), SOUL_SOIL),
        (BlockPos::new(1, 63, 12), SOUL_SOIL),
        (direct_fire, BlockState::fire(7).expect("fire 7").id()),
        (direct_soul, SOUL_FIRE),
        (adj_fire, BlockState::fire(4).expect("fire 4").id()),
        (adj_soul, SOUL_FIRE),
        (BlockPos::new(7, 64, 8), STONE),
        (BlockPos::new(7, 64, 10), STONE),
        (wash_src, WATER_SOURCE),
        (wash_fire, BlockState::fire(6).expect("fire 6").id()),
        (wash_soul, SOUL_FIRE),
        (BlockPos::new(2, 64, 11), STONE),
        (BlockPos::new(2, 64, 13), STONE),
    ]);
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);

    let pour = |ctx: &mut TickContext<'_>, seq: u64, stand: [f32; 3], aim: [f32; 3]| {
        let eye = [
            stand[0],
            stand[1] + domain::mining::DEFAULT_EYE_HEIGHT,
            stand[2],
        ];
        let look = look_at(eye, aim);
        ctx.stage(RuleEffect::Actor(player_actor(
            session, OVERWORLD, stand, look, 20.0,
        )))
        .expect("actor");
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_WATER_BUCKET, 1);
        ctx.preload_inventory(actor, inv);
        let env = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 1,
            session: session.get(),
            sequence: seq,
            arrival_index: 0,
            command: Command::PlaceWater(look),
        })
        .expect("env");
        tools::run(
            ctx,
            RuleCall {
                phase: RulePhase::Interaction,
                actor: None,
                command: Some(&env),
                internal: None,
            },
        )
        .expect("place water");
        assert_eq!(
            ctx.read().inventory(actor).expect("inv").slots[0].item,
            ITEM_EMPTY_BUCKET
        );
    };

    pour(&mut ctx, 1, [4.5, 64.0, 4.5], [6.5, 64.02, 4.5]);
    assert_eq!(ctx.read().block(OVERWORLD, direct_fire), Some(WATER_SOURCE));

    pour(&mut ctx, 2, [4.5, 64.0, 6.5], [6.5, 64.02, 6.5]);
    assert_eq!(ctx.read().block(OVERWORLD, direct_soul), Some(WATER_SOURCE));

    pour(&mut ctx, 3, [4.5, 64.0, 8.5], [7.0, 64.5, 8.5]);
    assert_eq!(ctx.read().block(OVERWORLD, adj_fire), Some(WATER_SOURCE));

    pour(&mut ctx, 4, [4.5, 64.0, 10.5], [7.0, 64.5, 10.5]);
    assert_eq!(ctx.read().block(OVERWORLD, adj_soul), Some(WATER_SOURCE));

    let mut fluid_sched = FluidSchedule::new();
    fluid_sched.enqueue_fluid(chunk_key(OVERWORLD, wash_src), wash_src, 1);
    fluids::update(&mut fluid_sched, &mut ctx, 1, 5).expect("fluid update");
    assert!(
        ctx.read()
            .block(OVERWORLD, wash_fire)
            .is_some_and(world::is_water),
        "flowing water must wash away aged fire"
    );
    assert!(
        ctx.read()
            .block(OVERWORLD, wash_soul)
            .is_some_and(world::is_water),
        "flowing water must wash away soul fire"
    );
    assert!(ctx.read().drops(chunk_key(OVERWORLD, wash_src)).is_empty());
}

#[test]
fn punching_directly_or_backing_face_extinguishes_fire_and_soul_fire_without_drops_or_tool_wear() {
    let mut state = authority(53);
    let direct_fire = BlockPos::new(6, 64, 4);
    let direct_soul = BlockPos::new(6, 64, 6);
    let wall_fire = BlockPos::new(6, 65, 8);
    let wall_stone = BlockPos::new(7, 65, 8);
    let bedrock_wall = BlockPos::new(7, 65, 10);
    let bedrock_fire = BlockPos::new(6, 65, 10);
    let soul_floor = BlockPos::new(6, 63, 12);
    let soul_wall = BlockPos::new(7, 64, 12);
    let soul_above = BlockPos::new(6, 64, 12);

    let mut cells = build_floor(0, 15, 0, 15, 63, STONE);
    cells.retain(|(p, _)| *p != BlockPos::new(6, 63, 6) && *p != soul_floor);
    cells.extend([
        (BlockPos::new(6, 63, 6), SOUL_SOIL),
        (direct_fire, BlockState::fire(5).expect("fire 5").id()),
        (direct_soul, SOUL_FIRE),
        (wall_stone, STONE),
        (BlockPos::new(6, 64, 8), STONE),
        (wall_fire, BlockState::fire(5).expect("fire 5").id()),
        (BlockPos::new(6, 64, 10), STONE),
        (bedrock_wall, BEDROCK),
        (bedrock_fire, BlockState::fire(5).expect("fire 5").id()),
        (soul_floor, SOUL_SOIL),
        (soul_wall, STONE),
        (soul_above, SOUL_FIRE),
    ]);
    commit_chunk(
        &mut state,
        OVERWORLD,
        ChunkPos::new(0, 0),
        &cells,
        BiomeId::PLAINS,
    );

    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_IRON_PICKAXE, 1);
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    let session = install_active_player(
        &mut state,
        1,
        OVERWORLD,
        [4.5, 64.0, 4.5],
        look,
        inv,
        Weather::Clear,
    );
    let actor = ActorKey::Player(session);

    let punch = |state: &mut AuthorityState, stand: [f32; 3], aim: [f32; 3]| {
        let eye = [
            stand[0],
            stand[1] + domain::mining::DEFAULT_EYE_HEIGHT,
            stand[2],
        ];
        let look = look_at(eye, aim);
        let mut ctx = TickContext::restage_full(state);
        ctx.stage(RuleEffect::Actor(player_actor(
            session, OVERWORLD, stand, look, 20.0,
        )))
        .expect("actor");
        ctx.stage(RuleEffect::Runtime(player_runtime(
            session,
            Some(control_with(look, true, false)),
        )))
        .expect("runtime");
        ctx.stage(RuleEffect::Mining {
            actor,
            progress: None,
        })
        .expect("clear mining");
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
        state.advance_tick_full().expect("punch tick");
    };

    punch(&mut state, [4.5, 64.0, 4.5], [6.5, 64.02, 4.5]);
    assert_eq!(live_block(&mut state, OVERWORLD, direct_fire), Some(AIR));

    punch(&mut state, [4.5, 64.0, 6.5], [6.5, 64.02, 6.5]);
    assert_eq!(live_block(&mut state, OVERWORLD, direct_soul), Some(AIR));

    punch(&mut state, [4.5, 64.0, 8.5], [7.0, 65.5, 8.5]);
    assert_eq!(live_block(&mut state, OVERWORLD, wall_fire), Some(AIR));
    assert_eq!(live_block(&mut state, OVERWORLD, wall_stone), Some(STONE));

    punch(&mut state, [4.5, 64.0, 10.5], [7.0, 65.5, 10.5]);
    assert_eq!(live_block(&mut state, OVERWORLD, bedrock_fire), Some(AIR));
    assert_eq!(
        live_block(&mut state, OVERWORLD, bedrock_wall),
        Some(BEDROCK)
    );

    punch(&mut state, [4.5, 64.0, 12.5], [7.0, 64.5, 12.5]);
    assert_eq!(live_block(&mut state, OVERWORLD, soul_above), Some(AIR));
    assert_eq!(live_block(&mut state, OVERWORLD, soul_wall), Some(STONE));
    assert_eq!(
        live_block(&mut state, OVERWORLD, soul_floor),
        Some(SOUL_SOIL)
    );

    assert!(live_drops_empty(&mut state, OVERWORLD, direct_fire));
    assert_eq!(
        state.residents().inventories[&actor].slots[0].durability,
        250,
        "extinguishing fire must not wear the held tool"
    );
}

#[test]
fn fire_schedule_overflow_preserves_and_burns_out_excess_fires() {
    let mut state = authority(71);
    let mut cells = Vec::with_capacity(16_400 * 2);
    let mut excess = Vec::with_capacity(16);
    for layer in 0..64 {
        let floor_y = -60 + layer * 2;
        let fire_y = floor_y + 1;
        for z in 0..16 {
            for x in 0..16 {
                cells.push((BlockPos::new(x, floor_y, z), STONE));
                cells.push((BlockPos::new(x, fire_y, z), FIRE));
            }
        }
    }
    let extra_floor_y = 70;
    let extra_fire_y = 71;
    for x in 0..16 {
        cells.push((BlockPos::new(x, extra_floor_y, 0), STONE));
        let pos = BlockPos::new(x, extra_fire_y, 0);
        cells.push((pos, FIRE));
        excess.push(pos);
    }

    let mut ctx = TickContext::restage_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(71, 0, Weather::Clear, 0)))
        .expect("env");
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);
    let active = vec![ChunkKey {
        dimension: OVERWORLD,
        pos: ChunkPos::new(0, 0),
    }];
    let mut schedule = FireSchedule::new();
    for tick in 0..=800u64 {
        fire::advance(&mut ctx, tick, &mut schedule, &active).expect("advance fire");
    }

    let frozen: Vec<(BlockPos, Option<u16>)> = excess
        .iter()
        .copied()
        .filter_map(|pos| {
            let block = ctx.read().block(OVERWORLD, pos);
            (block != Some(AIR)).then_some((pos, block))
        })
        .collect();
    assert!(
        frozen.is_empty(),
        "excess fires beyond schedule capacity remained frozen instead of burning out: {frozen:?}"
    );
}

#[test]
fn fire_schedule_capacity_rotates_permanent_infiniburn_fires_across_chunks() {
    let mut state = authority(73);
    let mut cells = build_floor(0, 31, 0, 15, 63, STONE);
    let fire_positions = [
        BlockPos::new(2, 64, 2),
        BlockPos::new(6, 64, 2),
        BlockPos::new(10, 64, 2),
        BlockPos::new(18, 64, 2),
        BlockPos::new(22, 64, 2),
        BlockPos::new(26, 64, 2),
    ];
    for &pos in &fire_positions {
        let base = BlockPos::new(pos.x(), pos.y() - 1, pos.z());
        cells.retain(|(p, _)| *p != base);
        cells.push((base, NETHERRACK));
        cells.push((pos, FIRE));
    }

    let mut ctx = TickContext::restage_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(73, 0, Weather::Clear, 0)))
        .expect("env");
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);
    let active = vec![
        ChunkKey {
            dimension: OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
        ChunkKey {
            dimension: OVERWORLD,
            pos: ChunkPos::new(1, 0),
        },
    ];
    let mut schedule = FireSchedule::with_capacity(4);
    let mut saw_carried = false;
    for tick in 0..=800u64 {
        let report = fire::advance(&mut ctx, tick, &mut schedule, &active).expect("advance fire");
        if report.carried > 0 {
            saw_carried = true;
        }
    }

    assert!(
        saw_carried,
        "overflowed permanent fires must report deferred chunks via PhaseReport.carried"
    );
    for pos in fire_positions {
        let block = ctx.read().block(OVERWORLD, pos).expect("fire block");
        let state = state_of(block).expect("fire state");
        assert_eq!(state.block(), BlockId::Fire);
        assert!(
            state.age().is_some_and(|age| age > 0),
            "permanent fire at {pos:?} starved at age 0 under capacity rotation"
        );
    }
}

#[test]
fn feed_fire_schedule_overflow_requeues_fire_in_previously_clean_chunk() {
    let mut state = authority(79);
    let mut cells = build_floor(0, 31, 0, 15, 63, STONE);
    let initial_fires = [
        BlockPos::new(2, 64, 2),
        BlockPos::new(6, 64, 2),
        BlockPos::new(10, 64, 2),
        BlockPos::new(14, 64, 2),
    ];
    for &pos in &initial_fires {
        cells.push((pos, FIRE));
    }

    let mut ctx = TickContext::restage_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_with(79, 0, Weather::Clear, 0)))
        .expect("env");
    preload_cells_biome(&mut ctx, OVERWORLD, &cells, BiomeId::PLAINS);
    let active = vec![
        ChunkKey {
            dimension: OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
        ChunkKey {
            dimension: OVERWORLD,
            pos: ChunkPos::new(1, 0),
        },
    ];
    let mut schedule = FireSchedule::with_capacity(4);
    let initial_report =
        fire::advance(&mut ctx, 0, &mut schedule, &active).expect("initial advance");
    assert!(schedule.is_full(), "four fires must fill capacity 4");
    assert_eq!(
        initial_report.carried, 0,
        "empty chunk (1, 0) must be marked Clean on initial scan"
    );

    let late_fire = BlockPos::new(20, 64, 4);
    set_block(&mut ctx, OVERWORLD, late_fire, FIRE);
    feed_fire_schedule(&mut schedule, &ctx, 1);
    assert!(
        schedule.has_deferred_work(&ctx, &active),
        "overflowing feed_fire_schedule must mark previously Clean chunk (1, 0) deferred"
    );
    let deferred_report =
        fire::advance(&mut ctx, 1, &mut schedule, &active).expect("deferred advance");
    assert!(
        deferred_report.carried > 0,
        "deferred chunk (1, 0) must surface in PhaseReport.carried while schedule is full"
    );

    let mut late_max_age = 0u8;
    let mut late_burned_out = false;
    for tick in 2..=1200u64 {
        fire::advance(&mut ctx, tick, &mut schedule, &active).expect("advance fire");
        match ctx.read().block(OVERWORLD, late_fire) {
            Some(AIR) => {
                late_burned_out = true;
                break;
            }
            Some(block) => {
                if let Some(age) = state_of(block).and_then(BlockState::age) {
                    late_max_age = late_max_age.max(age);
                }
            }
            None => panic!("late fire chunk unexpectedly unavailable"),
        }
    }

    assert!(
        late_max_age > 0,
        "newly placed fire in previously Clean chunk must age after capacity opens"
    );
    assert!(
        late_burned_out,
        "newly placed fire in previously Clean chunk must burn out to AIR instead of freezing"
    );
}
