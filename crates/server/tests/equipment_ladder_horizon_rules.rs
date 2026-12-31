use std::collections::BTreeMap;

use domain::blocks::{CRYING_OBSIDIAN, DIRT, OAK_LOG, OAK_PLANKS, OBSIDIAN, STONE};
use domain::combat::weapon_stats;
use domain::items::*;
use domain::mining::{has_correct_tool_for_drops, tool_speed};
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CooldownGroup,
    CraftingSize, Dimension, Event, FiniteVec3, HeldActions, HostileId, HotbarSlot, LookAngles,
    MenuAction, MenuClick, MenuTarget, MotionState, MotionStateParts, Movement, PassiveId,
    PlayerControl, PlayerControlParts, PlayerId, ProjectileId, ProjectileKind, SurvivalState,
    SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey,
    CombatRuntime, DamageCause, EatingProgress, EnvironmentState, HostileAux, HostileMeleeAttack,
    HostileMeleeBatch, InventoryRecord, PassiveAux, ProjectileRecord, RuleCall, RuleEffect,
    RulePhase, RuleTunables, ServerLimits, SessionKey, TransportKind,
};
use server::core::world::ReadyChunk;
use server::rules::explosions::{ExplosionSource, ExplosionSpec, explode};
use server::rules::player_survival::SurvivalDifficulty;
use server::rules::projectiles::{ProjectileScope, advance as advance_projectiles};
use server::rules::{eating, hostile_outcomes, inventory, menu, mining, tools};
use server::state::{AuthorityState, TickContext};
use storage::{
    Chunk, ContainerSnapshot, HostileMob, ItemStack, PassiveMob, PlayerLocation, PlayerSave,
    StorageKind,
};
use world::BlockInteraction;

const DIM: Dimension = Dimension::OVERWORLD;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap()
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let id = PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, tag])
        .unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn env_at(tick: u64) -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time: 6_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: SurvivalDifficulty::Normal.to_wire(),
        tunables: RuleTunables::source_defaults(),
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
        sections[section].packed[idx / 4] &= !(0x7fffu64 << ((idx % 4) * 15));
        sections[section].packed[idx / 4] |= u64::from(block) << ((idx % 4) * 15);
    }
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: (0..32).map(|_| Default::default()).collect(),
        furnaces: (0..32).map(|_| Default::default()).collect(),
        chests: (0..16).map(|_| Default::default()).collect(),
    }
}

fn preload_cells(ctx: &mut TickContext<'_>, cells: &[(BlockPos, u16)]) {
    let mut by_chunk: BTreeMap<ChunkPos, Vec<(BlockPos, u16)>> = BTreeMap::new();
    for &(pos, block) in cells {
        by_chunk
            .entry(ChunkPos::new(pos.x() >> 4, pos.z() >> 4))
            .or_default()
            .push((pos, block));
    }
    if by_chunk.is_empty() {
        by_chunk.insert(ChunkPos::new(0, 0), Vec::new());
    }
    for (pos, chunk_cells) in by_chunk {
        let key = ChunkKey {
            dimension: DIM,
            pos,
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&chunk_cells)).unwrap());
    }
}

fn player_actor(
    session: SessionKey,
    tag: u8,
    position: [f32; 3],
    look: LookAngles,
    health: f32,
    hunger: u8,
) -> ActorRecord {
    let id = [tag, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        look,
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            hunger,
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
            display_name: "Tester".to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position,
            },
            yaw: look.yaw(),
            pitch: look.pitch(),
            safe: None,
            inventory: storage::Inventory::default(),
            health,
            hunger,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::EMPTY; 4],
        }),
    )
    .unwrap()
}

fn player_runtime(
    session: SessionKey,
    controls: Option<PlayerControl>,
    eating: Option<EatingProgress>,
) -> ActorRuntime {
    ActorRuntime {
        key: ActorKey::Player(session),
        controls,
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: CombatRuntime {
            attack_ticker: 32,
            ..CombatRuntime::default()
        },
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: domain::survival::MAX_AIR_SUPPLY,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 5.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating,
        bow: None,
        path: None,
        drag: None,
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }
}

fn cow_actor(id: u64, position: [f32; 3], health: f32) -> (ActorRecord, ActorRuntime) {
    let key = ActorKey::Passive(PassiveId::try_new(id).unwrap());
    let record = ActorRecord::try_new(
        key,
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            hunger: 20,
            oxygen: 300,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 0,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Passive(PassiveMob {
            id,
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health,
            kind: 0,
        }),
    )
    .unwrap();
    let runtime = ActorRuntime {
        key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: CombatRuntime::default(),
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
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Passive(PassiveAux::restored()),
    };
    (record, runtime)
}

fn hostile_actor(id: u64, position: [f32; 3]) -> (ActorRecord, ActorRuntime) {
    let key = ActorKey::Hostile(HostileId::try_new(id).unwrap());
    let record = ActorRecord::try_new(
        key,
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            hunger: 20,
            oxygen: 300,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 0,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Hostile(HostileMob {
            id,
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: 20.0,
            attack_cooldown: 0,
            hurt_cooldown: 0,
            fire_ticks: 0,
            has_target: false,
            player_id: storage::PlayerId::from_bytes([
                1, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
            ]),
            next_repath_ticks: 0,
            no_action_ticks: 0,
            kind: 0,
        }),
    )
    .unwrap();
    let runtime = ActorRuntime {
        key,
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: CombatRuntime::default(),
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
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Hostile(HostileAux::restored(0, 0)),
    };
    (record, runtime)
}

fn craft_grid_stacks(cells: [ItemStack; 9], size: CraftingSize) -> Option<ItemStack> {
    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Crafter");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(0))).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [4.5, 1.0, 4.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        20.0,
        20,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.crafting_size = size;
    inv.crafting = cells;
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
            MenuClick::try_new(target, MenuAction::QuickMove { slot: 0 }).unwrap(),
        ),
    })
    .unwrap();
    let _ = menu::admit_click(&mut ctx, &envelope);
    let out = ctx.read().inventory(actor).unwrap().slots[8].clone();
    (out.item != ITEM_NONE && out.count > 0).then_some(out)
}

fn craft_ids(cells: [u16; 9], size: CraftingSize) -> Option<ItemStack> {
    let mut stacks = [ItemStack::EMPTY; 9];
    match size {
        CraftingSize::Workbench => {
            for (i, &id) in cells.iter().enumerate() {
                if id != ITEM_NONE {
                    stacks[i] = ItemStack::plain(id, 1, 0);
                }
            }
        }
        CraftingSize::Personal => {
            for (dst, src) in [(0, 0), (1, 1), (2, 3), (3, 4)] {
                if cells[src] != ITEM_NONE {
                    stacks[dst] = ItemStack::plain(cells[src], 1, 0);
                }
            }
        }
    }
    craft_grid_stacks(stacks, size)
}

fn control_with(primary: bool, eating: bool, look: LookAngles) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary,
            eating,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn call_cmd(phase: RulePhase, command: &CommandEnvelope) -> RuleCall<'_> {
    RuleCall {
        phase,
        actor: None,
        command: Some(command),
        internal: None,
    }
}

fn call_actor(phase: RulePhase, actor: ActorKey) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: Some(actor),
        command: None,
        internal: None,
    }
}

fn player_hp(ctx: &TickContext<'_>, actor: ActorKey) -> f32 {
    match &ctx.read().actor(actor).unwrap().body {
        ActorBody::Player(save) => save.health,
        _ => panic!("expected player"),
    }
}

#[test]
fn equipment_tiers_mining_fuels_and_armor_toughness_follow_horizon() {
    assert_eq!(tool_speed(STONE, ITEM_GOLDEN_PICKAXE), 12.0);
    assert!(!has_correct_tool_for_drops(
        domain::blocks::IRON_ORE,
        ITEM_GOLDEN_PICKAXE
    ));
    assert!(!has_correct_tool_for_drops(OBSIDIAN, ITEM_IRON_PICKAXE));
    assert!(has_correct_tool_for_drops(OBSIDIAN, ITEM_DIAMOND_PICKAXE));
    assert!(!has_correct_tool_for_drops(
        CRYING_OBSIDIAN,
        ITEM_IRON_PICKAXE
    ));
    assert!(has_correct_tool_for_drops(
        CRYING_OBSIDIAN,
        ITEM_DIAMOND_PICKAXE
    ));
    assert_eq!(tool_speed(OAK_LOG, ITEM_DIAMOND_AXE), 8.0);
    assert_eq!(tool_speed(OAK_PLANKS, ITEM_STONE_AXE), 4.0);
    assert_eq!(weapon_stats(ITEM_DIAMOND_AXE).damage, 9.0);
    assert_eq!(weapon_stats(ITEM_DIAMOND_SWORD).damage, 7.0);
    for wood_tool in [
        ITEM_WOODEN_SWORD,
        ITEM_WOODEN_PICKAXE,
        ITEM_WOODEN_SHOVEL,
        ITEM_WOODEN_AXE,
        ITEM_WOODEN_HOE,
    ] {
        assert_eq!(fuel_burn_ticks(wood_tool), Some(200));
    }
    assert_eq!(fuel_burn_ticks(ITEM_SHIELD), None);

    let mut diamond_set = [
        ItemStack::plain(ITEM_DIAMOND_HELMET, 1, 363),
        ItemStack::plain(ITEM_DIAMOND_CHESTPLATE, 1, 528),
        ItemStack::plain(ITEM_DIAMOND_LEGGINGS, 1, 495),
        ItemStack::plain(ITEM_DIAMOND_BOOTS, 1, 429),
    ];
    let points = inventory::armor_points(&diamond_set);
    assert_eq!(points, 20);
    assert_eq!(inventory::armor_toughness(&diamond_set), 8.0);
    let dealt = inventory::settle_damage(DamageCause::Melee, 20.0, points, &mut diamond_set);
    assert!((dealt - 8.0).abs() < 1e-5, "got {dealt}");
    assert_eq!(diamond_set[0].durability, 358);

    let mut brittle = [
        ItemStack::plain(ITEM_LEATHER_HELMET, 1, 1),
        ItemStack::plain(ITEM_CHAINMAIL_CHESTPLATE, 1, 1),
        ItemStack::plain(ITEM_GOLDEN_LEGGINGS, 1, 1),
        ItemStack::plain(ITEM_DIAMOND_BOOTS, 1, 1),
    ];
    let _ = inventory::settle_damage(DamageCause::Melee, 4.0, 12, &mut brittle);
    assert_eq!(brittle, [ItemStack::EMPTY; 4]);
}

#[test]
fn equipment_recipes_chainmail_restriction_string_and_repair() {
    let wb = CraftingSize::Workbench;
    assert_eq!(
        craft_ids(
            [
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                0,
                ITEM_STICK,
                0,
                0,
                ITEM_STICK,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_WOODEN_PICKAXE, 1, 59))
    );
    // Both left and mirrored right axe shapes match.
    assert_eq!(
        craft_ids(
            [
                ITEM_COBBLESTONE,
                ITEM_COBBLESTONE,
                0,
                ITEM_COBBLESTONE,
                ITEM_STICK,
                0,
                0,
                ITEM_STICK,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_STONE_AXE, 1, 131))
    );
    assert_eq!(
        craft_ids(
            [
                0,
                ITEM_IRON_INGOT,
                ITEM_IRON_INGOT,
                0,
                ITEM_STICK,
                ITEM_IRON_INGOT,
                0,
                ITEM_STICK,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_IRON_AXE, 1, 250))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_GOLD_INGOT,
                0,
                0,
                ITEM_GOLD_INGOT,
                0,
                0,
                ITEM_STICK,
                0,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_GOLDEN_SWORD, 1, 32))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_DIAMOND,
                ITEM_DIAMOND,
                ITEM_DIAMOND,
                0,
                ITEM_STICK,
                0,
                0,
                ITEM_STICK,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_DIAMOND_PICKAXE, 1, 1561))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_LEATHER,
                ITEM_LEATHER,
                ITEM_LEATHER,
                ITEM_LEATHER,
                0,
                ITEM_LEATHER,
                0,
                0,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_LEATHER_HELMET, 1, 55))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_GOLD_INGOT,
                0,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT,
                ITEM_GOLD_INGOT
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_GOLDEN_CHESTPLATE, 1, 112))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_DIAMOND,
                0,
                ITEM_DIAMOND,
                ITEM_DIAMOND,
                0,
                ITEM_DIAMOND,
                0,
                0,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_DIAMOND_BOOTS, 1, 429))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_OAK_PLANKS,
                ITEM_IRON_INGOT,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                ITEM_OAK_PLANKS,
                0,
                ITEM_OAK_PLANKS,
                0
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_SHIELD, 1, 336))
    );
    assert_eq!(
        craft_ids(
            [
                ITEM_STRING,
                ITEM_STRING,
                0,
                ITEM_STRING,
                ITEM_STRING,
                0,
                0,
                0,
                0
            ],
            CraftingSize::Personal
        ),
        Some(ItemStack::plain(ITEM_WHITE_WOOL, 1, 0))
    );
    assert_eq!(
        craft_ids(
            [
                0,
                ITEM_STICK,
                ITEM_STRING,
                ITEM_STICK,
                0,
                ITEM_STRING,
                0,
                ITEM_STICK,
                ITEM_STRING
            ],
            wb
        ),
        Some(ItemStack::plain(ITEM_BOW, 1, 384))
    );
    // Chainmail has no crafting recipe.
    assert_eq!(
        craft_ids(
            [
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                0,
                ITEM_IRON_NUGGET,
                0,
                0,
                0
            ],
            wb
        ),
        None
    );

    let mut repair_grid = [ItemStack::EMPTY; 9];
    repair_grid[0] = ItemStack::plain(ITEM_SHIELD, 1, 100);
    repair_grid[1] = ItemStack::plain(ITEM_SHIELD, 1, 100);
    let expected = 100 + 100 + (336 * 5 / 100);
    assert_eq!(
        craft_grid_stacks(repair_grid, CraftingSize::Personal),
        Some(ItemStack::plain(ITEM_SHIELD, 1, expected))
    );
}

#[test]
fn cow_milking_hoes_and_milk_bucket_drinking_with_cooldown() {
    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Milker");
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(1))).unwrap();
    let look_north = LookAngles::try_new(0.0, -0.35).unwrap();
    preload_cells(&mut ctx, &[(BlockPos::new(4, 63, 4), DIRT)]);
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [4.5, 64.0, 6.0],
        look_north,
        20.0,
        20,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(
        session,
        Some(control_with(false, true, look_north)),
        None,
    )))
    .unwrap();
    let (cow, cow_rt) = cow_actor(10, [4.5, 64.0, 4.0], 10.0);
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Actor(cow),
        RuleEffect::Runtime(cow_rt),
    ]))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack::plain(ITEM_EMPTY_BUCKET, 1, 0);
    ctx.preload_inventory(actor, inv);

    let milk_cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 1,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::CollectWater(look_north),
    })
    .unwrap();
    tools::run(&mut ctx, call_cmd(RulePhase::Interaction, &milk_cmd)).unwrap();
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_MILK_BUCKET
    );

    // Drink milk bucket at full hunger; returns empty bucket without changing hunger/saturation.
    let eating_ticks = env_at(1).tunables.eating_ticks();
    for _ in 0..eating_ticks {
        eating::run(&mut ctx, call_actor(RulePhase::Eating, actor)).unwrap();
    }
    assert_eq!(
        ctx.read().inventory(actor).unwrap().slots[0].item,
        ITEM_EMPTY_BUCKET
    );
    assert_eq!(ctx.read().actor(actor).unwrap().survival.hunger(), 20);
    assert_eq!(ctx.read().runtime(actor).unwrap().saturation, 5.0);

    // Wall between player and cow refuses milking.
    preload_cells(&mut ctx, &[(BlockPos::new(4, 65, 5), STONE)]);
    let wall_cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 1,
        session: session.get(),
        sequence: 2,
        arrival_index: 0,
        command: Command::CollectWater(look_north),
    })
    .unwrap();
    assert!(tools::run(&mut ctx, call_cmd(RulePhase::Interaction, &wall_cmd)).is_err());

    // Wooden hoe tills dirt and breaks to broken wooden hoe at durability 1.
    let look_down = LookAngles::try_new(0.0, -1.5).unwrap();
    let mut hoe_inv = InventoryRecord::empty();
    hoe_inv.slots[0] = ItemStack::plain(ITEM_WOODEN_HOE, 1, 1);
    ctx.preload_inventory(actor, hoe_inv);
    let mut state2 = authority(7);
    let s2 = admit_player(&mut state2, 2, "Tiller");
    let a2 = ActorKey::Player(s2);
    let mut ctx2 = TickContext::harness_full(&mut state2);
    ctx2.stage(RuleEffect::Environment(env_at(1))).unwrap();
    preload_cells(&mut ctx2, &[(BlockPos::new(4, 63, 4), DIRT)]);
    ctx2.stage(RuleEffect::Actor(player_actor(
        s2,
        2,
        [4.5, 64.0, 4.5],
        look_down,
        20.0,
        20,
    )))
    .unwrap();
    let mut inv2 = InventoryRecord::empty();
    inv2.slots[0] = ItemStack::plain(ITEM_WOODEN_HOE, 1, 1);
    ctx2.preload_inventory(a2, inv2);
    let till_cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 1,
        session: s2.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::TillSoil(look_down),
    })
    .unwrap();
    tools::run(&mut ctx2, call_cmd(RulePhase::Interaction, &till_cmd)).unwrap();
    assert_eq!(
        ctx2.read().inventory(a2).unwrap().slots[0].item,
        ITEM_BROKEN_WOODEN_HOE
    );
}

#[test]
fn shield_delay_frontal_blocking_rear_hit_axe_disable_projectile_and_explosion() {
    let mut state = authority(7);
    let defender = admit_player(&mut state, 1, "Guard");
    let attacker = admit_player(&mut state, 2, "AxeMan");
    let def_key = ActorKey::Player(defender);
    let atk_key = ActorKey::Player(attacker);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(1))).unwrap();
    let face_north = LookAngles::try_new(0.0, 0.0).unwrap();
    let face_south = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
    preload_cells(
        &mut ctx,
        &[
            (BlockPos::new(4, 63, 4), STONE),
            (BlockPos::new(4, 63, 3), STONE),
            (BlockPos::new(4, 63, 6), STONE),
        ],
    );
    ctx.stage(RuleEffect::Actor(player_actor(
        defender,
        1,
        [4.5, 64.0, 4.5],
        face_north,
        20.0,
        20,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(
        defender,
        Some(control_with(true, true, face_north)),
        None,
    )))
    .unwrap();
    let mut def_inv = InventoryRecord::empty();
    def_inv.slots[0] = ItemStack::plain(ITEM_SHIELD, 1, 336);
    ctx.preload_inventory(def_key, def_inv);

    // Mining is suppressed while raising shield.
    let mine_rep = mining::run(&mut ctx, call_actor(RulePhase::MiningStep, def_key)).unwrap();
    assert_eq!(mine_rep.applied, 0);

    // Ticks 1..=4 are below the 5-tick delay; hostile melee hits through.
    let (mob, mob_rt) = hostile_actor(20, [4.5, 64.0, 3.2]);
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Actor(mob),
        RuleEffect::Runtime(mob_rt),
    ]))
    .unwrap();
    for _ in 0..4 {
        eating::run(&mut ctx, call_actor(RulePhase::Eating, def_key)).unwrap();
    }
    assert_eq!(
        ctx.read().runtime(def_key).unwrap().eating.unwrap().ticks,
        4
    );
    let early_batch = HostileMeleeBatch::try_new(
        ctx.read().tick(),
        &[HostileMeleeAttack::new(
            HostileId::try_new(20).unwrap(),
            defender,
        )],
    )
    .unwrap();
    let early = hostile_outcomes::advance(&mut ctx, &early_batch).unwrap();
    assert_eq!(early.damaged_players, vec![defender]);
    assert!(player_hp(&ctx, def_key) < 20.0);
    // Unblocked hit must keep shield raised.
    assert_eq!(
        ctx.read().runtime(def_key).unwrap().eating.unwrap().item,
        ITEM_SHIELD
    );

    // Reset health/cooldown, reach tick 5, block frontal hostile hit (damage 3.0 -> wear 4).
    let mut reset_def = ctx.read().actor(def_key).unwrap().clone();
    if let ActorBody::Player(ref mut b) = reset_def.body {
        b.health = 20.0;
    }
    reset_def.survival = SurvivalState::try_new(SurvivalStateParts {
        health: 20,
        hunger: 20,
        oxygen: 300,
        saturation_zero: false,
        armor_points: 0,
        attack_ticker: 32,
        freeze_ticks: 0,
    })
    .unwrap();
    let mut reset_rt = ctx.read().runtime(def_key).unwrap().clone();
    reset_rt.hurt_cooldown = 0;
    reset_rt.combat.last_hurt = 0.0;
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Actor(reset_def),
        RuleEffect::Runtime(reset_rt),
    ]))
    .unwrap();
    let mut mob_reset = ctx
        .read()
        .actor(ActorKey::Hostile(HostileId::try_new(20).unwrap()))
        .unwrap()
        .clone();
    if let ActorBody::Hostile(ref mut b) = mob_reset.body {
        b.attack_cooldown = 0;
    }
    ctx.stage(RuleEffect::Actor(mob_reset)).unwrap();
    eating::run(&mut ctx, call_actor(RulePhase::Eating, def_key)).unwrap();
    assert_eq!(
        ctx.read().runtime(def_key).unwrap().eating.unwrap().ticks,
        5
    );
    let block_batch = HostileMeleeBatch::try_new(
        ctx.read().tick(),
        &[HostileMeleeAttack::new(
            HostileId::try_new(20).unwrap(),
            defender,
        )],
    )
    .unwrap();
    let blocked = hostile_outcomes::advance(&mut ctx, &block_batch).unwrap();
    assert!(blocked.damaged_players.is_empty());
    assert_eq!(player_hp(&ctx, def_key), 20.0);
    assert_eq!(
        ctx.read().inventory(def_key).unwrap().slots[0].durability,
        332
    );

    // Projectile from front is deflected and wears shield (speed 2.0 * base 2.0 = 4.0 -> wear 5).
    ctx.stage(RuleEffect::Projectile {
        before: None,
        after: Some(ProjectileRecord {
            id: ProjectileId::try_new(99).unwrap(),
            owner: atk_key,
            dimension: DIM,
            position: FiniteVec3::try_new([4.5, 65.0, 3.8]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, 0.0, 2.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 2.0,
            critical: false,
            stuck: None,
            age: 5,
        }),
    })
    .unwrap();
    let proj_out = advance_projectiles(
        &mut ctx,
        &[ProjectileScope {
            dimension: DIM,
            center: ChunkPos::new(0, 0),
            radius: 2,
        }],
    )
    .unwrap();
    assert!(proj_out.damaged_players.is_empty());
    let after_arrow = ctx.read().inventory(def_key).unwrap().slots[0].durability;
    let remaining_projs = ctx.read().projectiles().to_vec();
    let rt_eat = ctx.read().runtime(def_key).unwrap().eating;
    assert_eq!(
        after_arrow, 327,
        "proj_out={:?} remaining={remaining_projs:?} eating={rt_eat:?}",
        proj_out.report
    );

    // Frontal explosion is blocked without health damage.
    let exp_out = explode(
        &mut ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [4.5, 64.5, 3.0],
            radius: 4.0,
            interaction: BlockInteraction::Keep,
            fire: false,
            source: ExplosionSource::Bed,
        },
    )
    .unwrap();
    assert!(exp_out.damaged_players.is_empty());
    assert_eq!(player_hp(&ctx, def_key), 20.0);
    assert!(ctx.read().inventory(def_key).unwrap().slots[0].durability < 327);

    // Axe melee hit from front disables shield for 100 ticks and emits Event::ItemCooldown.
    ctx.stage(RuleEffect::Actor(player_actor(
        attacker,
        2,
        [4.5, 64.0, 3.0],
        face_south,
        20.0,
        20,
    )))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(player_runtime(
        attacker,
        Some(control_with(true, false, face_south)),
        None,
    )))
    .unwrap();
    let mut atk_inv = InventoryRecord::empty();
    atk_inv.slots[0] = ItemStack::plain(ITEM_IRON_AXE, 1, 250);
    ctx.preload_inventory(atk_key, atk_inv);
    let empty_batch = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).unwrap();
    hostile_outcomes::advance(&mut ctx, &empty_batch).unwrap();
    assert!(ctx.read().runtime(def_key).unwrap().eating.is_none());
    assert!(
        ctx.read()
            .runtime(def_key)
            .unwrap()
            .item_cooldowns
            .is_on_cooldown(&CooldownGroup::Item(ITEM_SHIELD))
    );
    assert!(ctx.events().iter().any(|ev| matches!(
        ev.event(),
        Event::ItemCooldown(cd) if cd.duration_ticks() == SHIELD_DISABLE_TICKS
    )));
    // Cooldown prevents re-raising shield.
    eating::run(&mut ctx, call_actor(RulePhase::Eating, def_key)).unwrap();
    assert!(ctx.read().runtime(def_key).unwrap().eating.is_none());

    // Low damage (< 3.0) wears shield by 0; fatal wear breaks shield to empty.
    let mut rt_clear = ctx.read().runtime(def_key).unwrap().clone();
    rt_clear.item_cooldowns.clear();
    rt_clear.eating = Some(EatingProgress {
        slot: HotbarSlot::new(0).unwrap(),
        item: ITEM_SHIELD,
        ticks: 5,
    });
    rt_clear.hurt_cooldown = 0;
    rt_clear.combat.last_hurt = 0.0;
    let mut inv_low = InventoryRecord::empty();
    inv_low.slots[0] = ItemStack::plain(ITEM_SHIELD, 1, 2);
    ctx.stage(RuleEffect::Runtime(rt_clear)).unwrap();
    ctx.preload_inventory(def_key, inv_low);
    ctx.stage(RuleEffect::Projectile {
        before: None,
        after: Some(ProjectileRecord {
            id: ProjectileId::try_new(100).unwrap(),
            owner: atk_key,
            dimension: DIM,
            position: FiniteVec3::try_new([4.5, 65.0, 3.8]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, 0.0, 1.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 2.0,
            critical: false,
            stuck: None,
            age: 5,
        }),
    })
    .unwrap();
    advance_projectiles(
        &mut ctx,
        &[ProjectileScope {
            dimension: DIM,
            center: ChunkPos::new(0, 0),
            radius: 2,
        }],
    )
    .unwrap();
    assert_eq!(
        ctx.read().inventory(def_key).unwrap().slots[0].durability,
        2
    );

    // Arrow from behind bypasses shield and keeps shield raised.
    let mut rt_rear = ctx.read().runtime(def_key).unwrap().clone();
    rt_rear.hurt_cooldown = 0;
    rt_rear.combat.last_hurt = 0.0;
    ctx.stage(RuleEffect::Runtime(rt_rear)).unwrap();
    ctx.stage(RuleEffect::Projectile {
        before: None,
        after: Some(ProjectileRecord {
            id: ProjectileId::try_new(101).unwrap(),
            owner: atk_key,
            dimension: DIM,
            position: FiniteVec3::try_new([4.5, 65.0, 5.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, 0.0, -2.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 2.0,
            critical: false,
            stuck: None,
            age: 5,
        }),
    })
    .unwrap();
    let rear_out = advance_projectiles(
        &mut ctx,
        &[ProjectileScope {
            dimension: DIM,
            center: ChunkPos::new(0, 0),
            radius: 2,
        }],
    )
    .unwrap();
    assert_eq!(rear_out.damaged_players, vec![defender]);
    assert_eq!(
        ctx.read().runtime(def_key).unwrap().eating.unwrap().item,
        ITEM_SHIELD
    );

    // Frontal arrow with wear >= remaining durability breaks shield to empty.
    let mut rt_break = ctx.read().runtime(def_key).unwrap().clone();
    rt_break.hurt_cooldown = 0;
    rt_break.combat.last_hurt = 0.0;
    ctx.stage(RuleEffect::Runtime(rt_break)).unwrap();
    ctx.stage(RuleEffect::Projectile {
        before: None,
        after: Some(ProjectileRecord {
            id: ProjectileId::try_new(102).unwrap(),
            owner: atk_key,
            dimension: DIM,
            position: FiniteVec3::try_new([4.5, 65.0, 3.8]).unwrap(),
            velocity: FiniteVec3::try_new([0.0, 0.0, 2.0]).unwrap(),
            kind: ProjectileKind::Arrow,
            base_damage: 2.0,
            critical: false,
            stuck: None,
            age: 5,
        }),
    })
    .unwrap();
    advance_projectiles(
        &mut ctx,
        &[ProjectileScope {
            dimension: DIM,
            center: ChunkPos::new(0, 0),
            radius: 2,
        }],
    )
    .unwrap();
    assert_eq!(
        ctx.read().inventory(def_key).unwrap().slots[0],
        ItemStack::EMPTY
    );
    assert!(ctx.read().runtime(def_key).unwrap().eating.is_none());
}
