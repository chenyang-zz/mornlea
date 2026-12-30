use domain::blocks::{
    AIR, ANVIL, BED_FOOT_SOUTH, BED_HEAD_SOUTH, BEDROCK, BlockId, BlockState, CHEST, ChestType,
    DIRT, ENCHANTING_TABLE, FIRE, HorizontalFacing, LAVA_SOURCE, NETHERRACK, OAK_PLANKS, OBSIDIAN,
    STONE, SlabType, TNT, WATER_SOURCE, block_id,
};
use domain::items::{
    ITEM_BED, ITEM_DIAMOND, ITEM_DIRT, ITEM_FLINT_AND_STEEL, ITEM_GOLD_INGOT, ITEM_GUNPOWDER,
    ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_INGOT, ITEM_IRON_LEGGINGS,
    ITEM_IRON_SWORD, ITEM_RED_SAND, ITEM_SAND, ITEM_TNT,
};
use domain::{
    BlockPos, ChatIntent, ChunkPos, Command, CommandText, ContainerKind, Dimension, Event,
    FiniteVec3, HeldActions, HostileId, LookAngles, MenuAction, MenuClick, MenuTarget, MotionState,
    MotionStateParts, Movement, PlacementIntent, PlayerControl, PlayerControlParts, PrimedTntId,
    SurvivalState, SurvivalStateParts, Weather, chunk_block_index,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey,
    CombatRuntime, ContainerSlots, DropBatch, DropSource, EnvironmentState, HostileAux,
    InventoryRecord, PrimedTntRecord, RuleCall, RuleEffect, RulePhase, RuleTunables, ServerLimits,
    SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::world::ReadyChunk;
use server::rules::explosions::{
    DEFAULT_TNT_FUSE, DEFAULT_TNT_POWER, ExplosionSource, ExplosionSpec, advance_primed_tnt,
    explode, prime_tnt, seen_percent,
};
use server::rules::player_survival::SurvivalDifficulty;
use server::rules::{fire, hostile_actions, hostile_actors, hostile_outcomes, inventory};
use server::state::{AuthorityState, TickContext};
use storage::{
    ChestSlot, Chunk, ContainerSnapshot, HostileMob, ItemStack, PlayerId as StoredPlayerId,
    PlayerLocation, PlayerSave, StorageKind,
};
use world::BlockInteraction;

const DIM: Dimension = Dimension::OVERWORLD;
const CREEPER_WIRE: u8 = 2;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap()
}

fn admit_session(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn env(seed: i64, tick: u64, world_time: u64, difficulty: SurvivalDifficulty) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick: tick,
        world_time,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: difficulty.to_wire(),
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

fn flat_floor_cells(y: i32, block: u16) -> Vec<(BlockPos, u16)> {
    let mut cells = Vec::with_capacity(256);
    for x in 0..16 {
        for z in 0..16 {
            cells.push((BlockPos::new(x, y, z), block));
        }
    }
    cells
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = f64::from(target[0] - eye[0]);
    let dy = f64::from(target[1] - eye[1]);
    let dz = f64::from(target[2] - eye[2]);
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz) as f32, dy.atan2(horiz) as f32).unwrap()
}

fn full_iron_armor() -> [ItemStack; 4] {
    [
        ItemStack {
            item: ITEM_IRON_HELMET,
            count: 1,
            durability: 165,
            components: None,
        },
        ItemStack {
            item: ITEM_IRON_CHESTPLATE,
            count: 1,
            durability: 240,
            components: None,
        },
        ItemStack {
            item: ITEM_IRON_LEGGINGS,
            count: 1,
            durability: 225,
            components: None,
        },
        ItemStack {
            item: ITEM_IRON_BOOTS,
            count: 1,
            durability: 195,
            components: None,
        },
    ]
}

fn stage_player(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    dimension: Dimension,
    pos: [f32; 3],
    look: LookAngles,
    armor: [ItemStack; 4],
    held: ItemStack,
) -> ActorKey {
    let actor = ActorKey::Player(session);
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    let armor_points = inventory::armor_points(&armor);
    let mut inv = InventoryRecord::empty();
    inv.armor = armor.clone();
    inv.slots[0] = held;
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            dimension,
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
                display_name: "Tester".into(),
                current: PlayerLocation {
                    dimension: i32::from(dimension.get()),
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
                armor: armor.clone(),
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
        combat: CombatRuntime::default(),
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
    }))
    .unwrap();
    ctx.preload_inventory(actor, inv);
    actor
}

fn stage_creeper(ctx: &mut TickContext<'_>, id: u64, pos: [f32; 3], health: f32) -> ActorKey {
    let key = ActorKey::Hostile(HostileId::try_new(id).unwrap());
    let body = HostileMob {
        id,
        dimension: 0,
        position: pos,
        velocity: [0.0; 3],
        on_ground: true,
        yaw: 0.0,
        health,
        attack_cooldown: 0,
        hurt_cooldown: 0,
        fire_ticks: 0,
        has_target: false,
        player_id: StoredPlayerId::from_bytes([0u8; 16]),
        next_repath_ticks: 0,
        no_action_ticks: 0,
        kind: CREEPER_WIRE,
    };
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
                health: domain::survival::health_to_wire(health),
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Hostile(body),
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
        aux: ActorAux::Hostile(HostileAux::restored(0, 0)),
        item_cooldowns: Default::default(),
    }))
    .unwrap();
    key
}

fn player_health(ctx: &TickContext<'_>, actor: ActorKey) -> f32 {
    let record = ctx.read().actor(actor).unwrap();
    match &record.body {
        ActorBody::Player(body) => body.health,
        _ => panic!("expected player"),
    }
}

#[test]
fn blast_rays_break_vulnerable_blocks_and_spare_high_resistance_and_shielded_blocks() {
    let mut state = authority(77);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        77,
        0,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();

    let mut cells = flat_floor_cells(64, STONE);
    let vulnerable = [
        (BlockPos::new(7, 65, 8), DIRT),
        (BlockPos::new(9, 65, 8), STONE),
        (BlockPos::new(8, 65, 7), OAK_PLANKS),
    ];
    let indestructible = [
        (BlockPos::new(8, 65, 9), OBSIDIAN),
        (BlockPos::new(8, 66, 8), BEDROCK),
        (BlockPos::new(8, 64, 8), ENCHANTING_TABLE),
        (BlockPos::new(9, 65, 9), ANVIL),
    ];
    let shielded = BlockPos::new(8, 65, 10);
    for dx in -1..=1 {
        for dy in -1..=1 {
            cells.push((BlockPos::new(8 + dx, 65 + dy, 9), OBSIDIAN));
        }
    }
    cells.push((shielded, DIRT));
    cells.extend_from_slice(&vulnerable);
    cells.extend_from_slice(&indestructible);

    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());

    let outcome = explode(
        &mut ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [8.5, 65.5, 8.5],
            radius: 4.0,
            interaction: BlockInteraction::DestroyWithDecay,
            fire: false,
            source: ExplosionSource::PrimedTnt {
                id: PrimedTntId::try_new(1).unwrap(),
                owner: None,
            },
        },
    )
    .unwrap();

    assert!(outcome.blocks_broken >= vulnerable.len());
    for (pos, _) in vulnerable {
        assert_eq!(
            ctx.read().block(DIM, pos),
            Some(AIR),
            "vulnerable block at {pos:?} must break"
        );
    }
    for (pos, expected) in indestructible {
        assert_eq!(
            ctx.read().block(DIM, pos),
            Some(expected),
            "high-resistance block at {pos:?} must survive"
        );
    }
    assert_eq!(
        ctx.read().block(DIM, shielded),
        Some(DIRT),
        "dirt behind obsidian shield must survive"
    );
}

#[test]
fn fluid_and_waterlogged_blocks_absorb_blast_terrain_while_still_hurting_entities() {
    for fluid in [WATER_SOURCE, LAVA_SOURCE] {
        let mut state = authority(88);
        let session = admit_session(&mut state, 1, "Diver");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(
            88,
            0,
            6000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();

        let mut cells = flat_floor_cells(64, STONE);
        cells.push((BlockPos::new(8, 65, 8), fluid));
        let adjacent_dirt = [
            BlockPos::new(7, 65, 8),
            BlockPos::new(9, 65, 8),
            BlockPos::new(8, 65, 7),
            BlockPos::new(8, 65, 9),
        ];
        for pos in adjacent_dirt {
            cells.push((pos, DIRT));
        }
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        let actor = stage_player(
            &mut ctx,
            session,
            DIM,
            [8.5, 66.0, 8.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            std::array::from_fn(|_| ItemStack::default()),
            ItemStack::default(),
        );

        let outcome = explode(
            &mut ctx,
            ExplosionSpec {
                dimension: DIM,
                center: [8.5, 65.5, 8.5],
                radius: 4.0,
                interaction: BlockInteraction::DestroyWithDecay,
                fire: false,
                source: ExplosionSource::PrimedTnt {
                    id: PrimedTntId::try_new(2).unwrap(),
                    owner: None,
                },
            },
        )
        .unwrap();

        assert_eq!(outcome.blocks_broken, 0, "fluid {fluid} must absorb blast");
        for pos in adjacent_dirt {
            assert_eq!(ctx.read().block(DIM, pos), Some(DIRT));
        }
        assert!(
            player_health(&ctx, actor) < 20.0,
            "fluid blast must still hurt nearby player"
        );
        let vel = ctx.read().actor(actor).unwrap().motion.velocity().get();
        assert!(
            vel[1] > 0.0,
            "fluid blast must still apply upward knockback, got {vel:?}"
        );
    }

    let mut state = authority(89);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        89,
        0,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();
    let wl_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .with_waterlogged(true)
        .unwrap()
        .id();
    let wl_chest = BlockState::chest(HorizontalFacing::North, ChestType::Single)
        .with_waterlogged(true)
        .unwrap()
        .id();
    let slab_pos = BlockPos::new(7, 65, 8);
    let chest_pos = BlockPos::new(9, 65, 8);
    let mut cells = flat_floor_cells(64, STONE);
    cells.push((slab_pos, wl_slab));
    cells.push((chest_pos, wl_chest));
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());

    explode(
        &mut ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [8.5, 65.5, 8.5],
            radius: 4.0,
            interaction: BlockInteraction::DestroyWithDecay,
            fire: false,
            source: ExplosionSource::PrimedTnt {
                id: PrimedTntId::try_new(3).unwrap(),
                owner: None,
            },
        },
    )
    .unwrap();
    assert_eq!(ctx.read().block(DIM, slab_pos), Some(wl_slab));
    assert_eq!(ctx.read().block(DIM, chest_pos), Some(wl_chest));
}

#[test]
fn entity_exposure_armor_difficulty_drop_destruction_and_container_spilling() {
    let run_player_blast = |difficulty: SurvivalDifficulty,
                            armor: [ItemStack; 4],
                            walled: bool|
     -> (f32, [f32; 3], [ItemStack; 4], f32) {
        let mut state = authority(101);
        let session = admit_session(&mut state, 1, "Victim");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(101, 5, 6000, difficulty)))
            .unwrap();
        let mut cells = flat_floor_cells(64, STONE);
        if walled {
            for y in 65..=67 {
                for z in 6..=10 {
                    cells.push((BlockPos::new(8, y, z), OBSIDIAN));
                }
            }
        }
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        let actor = stage_player(
            &mut ctx,
            session,
            DIM,
            [11.5, 65.0, 8.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            armor,
            ItemStack::default(),
        );
        let exposure = seen_percent(
            &ctx.read(),
            DIM,
            [6.5, 65.5, 8.5],
            [11.2, 65.0, 8.2],
            [11.8, 66.8, 8.8],
        );
        explode(
            &mut ctx,
            ExplosionSpec {
                dimension: DIM,
                center: [6.5, 65.5, 8.5],
                radius: 4.0,
                interaction: BlockInteraction::Keep,
                fire: false,
                source: ExplosionSource::PrimedTnt {
                    id: PrimedTntId::try_new(10).unwrap(),
                    owner: None,
                },
            },
        )
        .unwrap();
        let damage_taken = 20.0 - player_health(&ctx, actor);
        let vel = ctx.read().actor(actor).unwrap().motion.velocity().get();
        let after_armor = ctx.read().inventory(actor).unwrap().armor.clone();
        (damage_taken, vel, after_armor, exposure)
    };

    let (open_dmg, open_vel, _, open_exp) = run_player_blast(
        SurvivalDifficulty::Normal,
        std::array::from_fn(|_| ItemStack::default()),
        false,
    );
    let (wall_dmg, wall_vel, _, wall_exp) = run_player_blast(
        SurvivalDifficulty::Normal,
        std::array::from_fn(|_| ItemStack::default()),
        true,
    );
    assert!((open_exp - 1.0).abs() < 1e-5);
    assert_eq!(wall_exp, 0.0);
    assert!(open_dmg > wall_dmg + 5.0);
    assert!(open_vel[0] > 0.1);
    assert_eq!(wall_vel, [0.0; 3]);

    let iron = full_iron_armor();
    let (armored_dmg, _, worn_after, _) =
        run_player_blast(SurvivalDifficulty::Normal, iron.clone(), false);
    assert!(
        armored_dmg < open_dmg,
        "full iron must reduce blast damage: {armored_dmg} vs {open_dmg}"
    );
    for slot in 0..4 {
        assert!(
            worn_after[slot].durability < iron[slot].durability,
            "armor slot {slot} must wear on explosion"
        );
    }

    let (peaceful_dmg, peaceful_vel, _, _) = run_player_blast(
        SurvivalDifficulty::Peaceful,
        std::array::from_fn(|_| ItemStack::default()),
        false,
    );
    let (easy_dmg, _, _, _) = run_player_blast(
        SurvivalDifficulty::Easy,
        std::array::from_fn(|_| ItemStack::default()),
        false,
    );
    let (hard_dmg, _, _, _) = run_player_blast(
        SurvivalDifficulty::Hard,
        std::array::from_fn(|_| ItemStack::default()),
        false,
    );
    assert_eq!(peaceful_dmg, 0.0);
    assert!(
        peaceful_vel[0] > 0.1,
        "peaceful blast must still apply knockback"
    );
    assert!(easy_dmg > 0.0 && easy_dmg < open_dmg);
    assert!(hard_dmg > open_dmg);

    let mut state = authority(102);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        102,
        1,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();
    let chest_pos = BlockPos::new(9, 65, 8);
    let dirt_pos = BlockPos::new(7, 65, 8);
    let mut cells = flat_floor_cells(64, OBSIDIAN);
    cells.push((chest_pos, CHEST));
    cells.push((dirt_pos, DIRT));
    let mut chunk = make_chunk(&cells);
    let mut chest_items = std::array::from_fn(|_| ItemStack::default());
    chest_items[0] = ItemStack {
        item: ITEM_DIAMOND,
        count: 3,
        durability: 0,
        components: None,
    };
    chest_items[1] = ItemStack {
        item: ITEM_IRON_INGOT,
        count: 5,
        durability: 0,
        components: None,
    };
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: chunk_block_index(chest_pos),
        items: chest_items,
    };
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());
    let pre_drop_pos = BlockPos::new(8, 65, 8);
    let pre_batch = DropBatch::try_new(
        DropSource::System {
            rule: SystemRule::Support,
            tick: 1,
            target: pre_drop_pos,
        },
        DIM,
        FiniteVec3::try_new([8.5, 65.5, 8.5]).unwrap(),
        vec![ItemStack {
            item: ITEM_GOLD_INGOT,
            count: 2,
            durability: 0,
            components: None,
        }],
        0,
    )
    .unwrap();
    ctx.stage(RuleEffect::Drops(pre_batch)).unwrap();

    explode(
        &mut ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [8.5, 65.5, 8.5],
            radius: 4.0,
            interaction: BlockInteraction::Destroy,
            fire: false,
            source: ExplosionSource::PrimedTnt {
                id: PrimedTntId::try_new(11).unwrap(),
                owner: None,
            },
        },
    )
    .unwrap();

    assert_eq!(ctx.read().block(DIM, chest_pos), Some(AIR));
    assert_eq!(ctx.read().block(DIM, dirt_pos), Some(AIR));
    assert!(
        ctx.read()
            .container_at(DIM, chest_pos, ContainerKind::Chest)
            .is_none(),
        "exploded chest container slot must clear"
    );
    let view = ctx.read();
    let drops = view.drops(key);
    assert!(
        !drops.iter().any(|d| d.stack.item == ITEM_GOLD_INGOT),
        "pre-existing drop near center must be destroyed"
    );
    assert!(
        drops.iter().any(|d| d.stack.item == ITEM_DIRT),
        "newly spawned block drops must survive"
    );
    let diamonds: u32 = drops
        .iter()
        .filter(|d| d.stack.item == ITEM_DIAMOND)
        .map(|d| u32::from(d.stack.count))
        .sum();
    let iron_ingots: u32 = drops
        .iter()
        .filter(|d| d.stack.item == ITEM_IRON_INGOT)
        .map(|d| u32::from(d.stack.count))
        .sum();
    assert_eq!(diamonds, 3, "chest diamonds must spill without loss");
    assert_eq!(iron_ingots, 5, "chest iron ingots must spill without loss");
}

#[test]
fn flint_and_steel_and_fire_prime_80_tick_tnt_with_physics_and_wire_events() {
    let mut state = authority(120);
    let session = admit_session(&mut state, 1, "Igniter");
    let tnt_pos = BlockPos::new(6, 65, 6);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let mut cells = flat_floor_cells(64, STONE);
    cells.push((tnt_pos, TNT));
    cells.push((BlockPos::new(7, 65, 6), DIRT));
    let eye = [4.5_f32, 65.0 + 1.62, 6.5];
    let look = look_at(eye, [6.5, 65.5, 6.5]);

    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(
            120,
            0,
            6000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        stage_player(
            &mut ctx,
            session,
            DIM,
            [4.5, 65.0, 6.5],
            look,
            std::array::from_fn(|_| ItemStack::default()),
            ItemStack {
                item: ITEM_FLINT_AND_STEEL,
                count: 1,
                durability: 64,
                components: None,
            },
        );
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    state.advance_tick_full().unwrap();

    state
        .submit(
            session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
            },
        )
        .unwrap();
    let prime_pub = state.advance_tick_full().unwrap();
    let tnts = state.resident_primed_tnts();
    assert_eq!(tnts.len(), 1);
    let primed_id = tnts[0].id;
    assert_eq!(tnts[0].fuse, DEFAULT_TNT_FUSE);
    assert_eq!(tnts[0].power, DEFAULT_TNT_POWER);
    assert_eq!(tnts[0].owner, Some(ActorKey::Player(session)));
    assert_eq!(
        state.settled_read().unwrap().block(DIM, tnt_pos),
        Some(AIR),
        "primed TNT block must clear to air"
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[0].durability,
        63,
        "flint and steel must wear by 1"
    );
    assert!(
        prime_pub.events.iter().any(|e| matches!(
            e.event(),
            Event::PrimedTntSpawn(b) if b.spawns().iter().any(|s| s.id() == primed_id && s.fuse() == 80)
        )),
        "expected PrimedTntSpawn wire event"
    );

    let step1_pub = state.advance_tick_full().unwrap();
    assert!(
        step1_pub.events.iter().any(|e| matches!(
            e.event(),
            Event::PrimedTntState(b) if b.states().iter().any(|s| s.id() == primed_id && s.fuse() == 79)
        )),
        "expected PrimedTntState wire event"
    );
    assert!(
        state.resident_primed_tnts()[0].position.get()[1] > 65.0,
        "initial upward velocity must lift primed TNT"
    );

    let mut saw_on_ground = false;
    for _ in 0..78 {
        state.advance_tick_full().unwrap();
        if let Some(t) = state.resident_primed_tnts().first()
            && t.on_ground
        {
            let vy = t.velocity.get()[1];
            assert_eq!(vy, 0.0, "grounded TNT must stay settled on solid floor");
            assert!(
                !vy.is_sign_negative(),
                "grounded TNT vertical velocity must be +0.0, got {vy:?}"
            );
            saw_on_ground = true;
        }
    }
    assert!(saw_on_ground, "primed TNT must fall and land on ground");
    assert_eq!(state.resident_primed_tnts().len(), 1);
    assert_eq!(state.resident_primed_tnts()[0].fuse, 1);

    let det_pub = state.advance_tick_full().unwrap();
    assert!(state.resident_primed_tnts().is_empty());
    assert_eq!(
        state
            .settled_read()
            .unwrap()
            .block(DIM, BlockPos::new(7, 65, 6)),
        Some(AIR)
    );
    assert!(
        det_pub.events.iter().any(|e| matches!(
            e.event(),
            Event::PrimedTntDespawn(b) if b.ids().contains(&primed_id)
        )),
        "expected PrimedTntDespawn wire event"
    );

    let mut sneak_state = authority(121);
    let sneak_session = admit_session(&mut sneak_state, 2, "Sneaker");
    let mut cells = flat_floor_cells(64, STONE);
    cells.push((tnt_pos, TNT));
    {
        let mut ctx = TickContext::restage(&mut sneak_state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(
            121,
            0,
            6000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        let actor = stage_player(
            &mut ctx,
            sneak_session,
            DIM,
            [4.5, 65.0, 6.5],
            look,
            std::array::from_fn(|_| ItemStack::default()),
            ItemStack {
                item: ITEM_FLINT_AND_STEEL,
                count: 1,
                durability: 64,
                components: None,
            },
        );
        let mut rt = ctx.read().runtime(actor).unwrap().clone();
        rt.controls = Some(PlayerControl::new(PlayerControlParts {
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
                sneaking: true,
            },
        }));
        ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        let residents = ctx.resident_snapshot();
        drop(ctx);
        sneak_state.commit_residents(residents);
    }
    sneak_state
        .submit(
            sneak_session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::PlaceBlock(PlacementIntent::try_new(look, 0).unwrap()),
            },
        )
        .unwrap();
    sneak_state.advance_tick_full().unwrap();
    assert!(
        sneak_state.resident_primed_tnts().is_empty(),
        "sneaking must not prime TNT"
    );
    assert_eq!(
        sneak_state.settled_read().unwrap().block(DIM, tnt_pos),
        Some(TNT)
    );
    assert_eq!(
        block_id(
            sneak_state
                .settled_read()
                .unwrap()
                .block(DIM, BlockPos::new(5, 65, 6))
                .unwrap()
        ),
        Some(BlockId::Fire)
    );

    let mut fire_state = authority(122);
    let mut schedule = fire::FireSchedule::new();
    let mut fire_ctx = TickContext::harness_full(&mut fire_state);
    let fire_pos = BlockPos::new(8, 65, 8);
    let burn_tnt_pos = BlockPos::new(9, 65, 8);
    let mut cells = flat_floor_cells(64, NETHERRACK);
    cells.push((fire_pos, FIRE));
    cells.push((burn_tnt_pos, TNT));
    fire_ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
    schedule.enqueue(DIM, fire_pos, 1);

    let mut primed_by_fire = false;
    for tick in 1..=600u64 {
        fire_ctx
            .stage(RuleEffect::Environment(env(
                122,
                tick,
                6000 + tick,
                SurvivalDifficulty::Normal,
            )))
            .unwrap();
        fire::advance(&mut fire_ctx, tick, &mut schedule, &[key]).unwrap();
        if let Some(tnt) = fire_ctx.read().primed_tnts().first() {
            assert_eq!(tnt.fuse, DEFAULT_TNT_FUSE);
            assert_eq!(tnt.owner, None);
            assert_ne!(fire_ctx.read().block(DIM, burn_tnt_pos), Some(TNT));
            primed_by_fire = true;
            break;
        }
    }
    assert!(
        primed_by_fire,
        "fire burning TNT must prime a 80-tick PrimedTnt"
    );
}

#[test]
fn chain_tnt_primes_short_fuse_without_item_drop_and_cannon_pushes_primed_tnt() {
    let mut state = authority(130);
    let session = admit_session(&mut state, 1, "Demo");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        130,
        1,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let chain_pos = BlockPos::new(8, 65, 6);
    let mut cells = flat_floor_cells(64, OBSIDIAN);
    cells.push((chain_pos, TNT));
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());

    let owner = Some(ActorKey::Player(session));
    let booster = prime_tnt(&mut ctx, DIM, BlockPos::new(6, 65, 6), false, owner)
        .unwrap()
        .unwrap();
    let mut short_booster = booster.clone();
    short_booster.fuse = 1;
    short_booster.velocity = FiniteVec3::try_new([0.0; 3]).unwrap();
    ctx.stage(RuleEffect::PrimedTnt {
        before: Some(booster),
        after: Some(short_booster),
    })
    .unwrap();

    let projectile = PrimedTntRecord {
        id: PrimedTntId::try_new(999).unwrap(),
        dimension: DIM,
        position: FiniteVec3::try_new([6.5 + 2.0, 66.0, 6.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        fuse: 40,
        power: DEFAULT_TNT_POWER,
        owner,
        on_ground: false,
    };
    ctx.stage(RuleEffect::PrimedTnt {
        before: None,
        after: Some(projectile.clone()),
    })
    .unwrap();

    advance_primed_tnt(&mut ctx, 1).unwrap();

    assert_eq!(ctx.read().block(DIM, chain_pos), Some(AIR));
    assert!(
        !ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_TNT),
        "exploded TNT must never drop ITEM_TNT"
    );
    let live = ctx.read().primed_tnts().to_vec();
    let chained = live
        .iter()
        .find(|t| t.id != projectile.id)
        .expect("chain-primed TNT must spawn");
    assert!(
        (10..=29).contains(&chained.fuse),
        "chain TNT fuse must be in 10..=29, got {}",
        chained.fuse
    );
    assert_eq!(chained.owner, owner, "chain TNT must inherit owner");

    let pushed = live
        .iter()
        .find(|t| t.id == projectile.id)
        .expect("cannon projectile must survive booster blast");
    assert!(
        pushed.velocity.get()[0] > 0.1,
        "TNT cannon booster must push projectile along +X, got {:?}",
        pushed.velocity.get()
    );
}

#[test]
fn creeper_swells_stops_defuses_detonates_drops_gunpowder_and_resists_sunlight() {
    let mut state = authority(140);
    let session = admit_session(&mut state, 1, "Explorer");
    let mut ctx = TickContext::harness_full(&mut state);
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let mut cells = flat_floor_cells(64, DIRT);
    cells.push((BlockPos::new(5, 65, 5), DIRT));
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
    let player_key = stage_player(
        &mut ctx,
        session,
        DIM,
        [8.5, 65.0, 6.5],
        LookAngles::try_new(0.0, 0.0).unwrap(),
        std::array::from_fn(|_| ItemStack::default()),
        ItemStack::default(),
    );
    let creeper_key = stage_creeper(&mut ctx, 50, [6.5, 65.0, 6.5], 20.0);

    ctx.stage(RuleEffect::Environment(env(
        140,
        0,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();
    for _ in 0..10 {
        hostile_actors::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::HostileBurnDistant,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .unwrap();
    }
    let ActorBody::Hostile(sun_body) = &ctx.read().actor(creeper_key).unwrap().body else {
        panic!("expected hostile");
    };
    assert_eq!(sun_body.fire_ticks, 0);
    assert_eq!(sun_body.health, 20.0);

    let start_pos = sun_body.position;
    for expected_swell in 1..=5i16 {
        let plan = hostile_actions::plan(&ctx).unwrap();
        hostile_actions::apply(&mut ctx, plan).unwrap();
        hostile_actors::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::HostileMotion,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .unwrap();
        let ActorAux::Hostile(aux) = ctx.read().runtime(creeper_key).unwrap().aux else {
            panic!("expected hostile aux");
        };
        assert_eq!(aux.swell, expected_swell);
        assert_eq!(aux.swell_dir, 1);
    }
    let pos_while_swelling = ctx
        .read()
        .actor(creeper_key)
        .unwrap()
        .motion
        .position()
        .get();
    assert!(
        (pos_while_swelling[0] - start_pos[0]).abs() < 0.05
            && (pos_while_swelling[2] - start_pos[2]).abs() < 0.05,
        "swelling creeper must hold position"
    );

    let mut far_player = ctx.read().actor(player_key).unwrap().clone();
    far_player.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([14.5, 65.0, 6.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    ctx.stage(RuleEffect::Actor(far_player)).unwrap();
    for _ in 0..5 {
        let plan = hostile_actions::plan(&ctx).unwrap();
        hostile_actions::apply(&mut ctx, plan).unwrap();
    }
    let ActorAux::Hostile(defused_aux) = ctx.read().runtime(creeper_key).unwrap().aux else {
        panic!("expected hostile aux");
    };
    assert_eq!(defused_aux.swell, 0);
    assert_eq!(defused_aux.swell_dir, -1);

    let mut near_player = ctx.read().actor(player_key).unwrap().clone();
    near_player.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([8.5, 65.0, 6.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    ctx.stage(RuleEffect::Actor(near_player)).unwrap();
    for _ in 0..3 {
        let plan = hostile_actions::plan(&ctx).unwrap();
        hostile_actions::apply(&mut ctx, plan).unwrap();
    }
    let wall_writes = [65, 66]
        .into_iter()
        .map(|y| {
            let obs = ctx.read().observation(DIM, BlockPos::new(7, y, 6)).unwrap();
            server::contracts::BlockWrite::try_new(obs, STONE).unwrap()
        })
        .collect();
    ctx.transaction()
        .try_system(SystemRule::Support, wall_writes)
        .unwrap();
    for _ in 0..3 {
        let plan = hostile_actions::plan(&ctx).unwrap();
        hostile_actions::apply(&mut ctx, plan).unwrap();
    }
    let ActorAux::Hostile(wall_aux) = ctx.read().runtime(creeper_key).unwrap().aux else {
        panic!("expected hostile aux");
    };
    assert_eq!(wall_aux.swell, 0, "wall blocking LOS must defuse creeper");

    let clear_writes = [65, 66]
        .into_iter()
        .map(|y| {
            let obs = ctx.read().observation(DIM, BlockPos::new(7, y, 6)).unwrap();
            server::contracts::BlockWrite::try_new(obs, AIR).unwrap()
        })
        .collect();
    ctx.transaction()
        .try_system(SystemRule::Support, clear_writes)
        .unwrap();
    for tick_step in 1..=30 {
        let plan = hostile_actions::plan(&ctx).unwrap();
        hostile_actions::apply(&mut ctx, plan).unwrap();
        if tick_step < 30 {
            assert_eq!(
                ctx.read().actor(creeper_key).unwrap().lifecycle,
                ActorLifecycle::Active
            );
        }
    }
    assert_eq!(
        ctx.read().actor(creeper_key).unwrap().lifecycle,
        ActorLifecycle::Dead,
        "creeper must self-destruct on tick 30"
    );
    assert_eq!(
        ctx.read().block(DIM, BlockPos::new(5, 65, 5)),
        Some(AIR),
        "creeper blast must break adjacent dirt"
    );
    assert!(
        player_health(&ctx, player_key) < 20.0,
        "creeper blast must hurt nearby player"
    );
    assert!(
        !ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_GUNPOWDER),
        "self-destructing creeper must not drop gunpowder"
    );

    let mut seen_counts = [false; 3];
    for id in 1..=60u64 {
        let mut kill_state = authority(141);
        let mut kill_ctx = TickContext::harness_full(&mut kill_state);
        kill_ctx
            .stage(RuleEffect::Environment(env(
                141,
                0,
                18_000 + id,
                SurvivalDifficulty::Normal,
            )))
            .unwrap();
        kill_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&flat_floor_cells(64, STONE))).unwrap(),
        );
        let mob_key = stage_creeper(&mut kill_ctx, id, [6.5, 65.0, 6.5], 0.0);
        let mut rt = kill_ctx.read().runtime(mob_key).unwrap().clone();
        if let ActorAux::Hostile(aux) = &mut rt.aux {
            aux.hurt_by_player = true;
        }
        kill_ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        hostile_outcomes::run(
            &mut kill_ctx,
            RuleCall {
                phase: RulePhase::HostilePlayerDeaths,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .unwrap();
        let kill_view = kill_ctx.read();
        let drops = kill_view.drops(key);
        let count: u8 = drops
            .iter()
            .map(|d| {
                assert_eq!(d.stack.item, ITEM_GUNPOWDER);
                d.stack.count
            })
            .sum();
        assert!(count <= 2);
        seen_counts[usize::from(count)] = true;
    }
    assert_eq!(
        seen_counts,
        [true, true, true],
        "killed creepers must drop 0, 1, and 2 gunpowder across seeds"
    );
}

#[test]
fn depths_bed_explosion_removes_both_halves_lights_fire_and_settles_player_death_same_tick() {
    let mut state = authority(150);
    let session = admit_session(&mut state, 1, "Sleeper");
    let foot = BlockPos::new(6, 65, 6);
    let head = BlockPos::new(6, 65, 7);
    let key = ChunkKey {
        dimension: Dimension::DEPTHS,
        pos: ChunkPos::new(0, 0),
    };
    let mut cells = flat_floor_cells(64, NETHERRACK);
    cells.extend(flat_floor_cells(63, BEDROCK));
    cells.push((foot, BED_FOOT_SOUTH));
    cells.push((head, BED_HEAD_SOUTH));
    let eye = [6.5_f32, 65.0 + 1.62, 5.5];
    let look = look_at(eye, [6.5, 65.3, 6.5]);

    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(
            150,
            0,
            18_000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        stage_player(
            &mut ctx,
            session,
            Dimension::DEPTHS,
            [6.5, 65.0, 5.5],
            look,
            std::array::from_fn(|_| ItemStack::default()),
            ItemStack::default(),
        );
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    state
        .submit(
            session,
            PlayIntent::Sequenced {
                sequence: 1,
                command: Command::SleepBed(look),
            },
        )
        .unwrap();
    state.advance_tick_full().unwrap();

    let view = state.settled_read().unwrap();
    assert_eq!(view.block(Dimension::DEPTHS, foot), Some(AIR));
    assert_eq!(view.block(Dimension::DEPTHS, head), Some(AIR));
    assert!(
        !view.drops(key).iter().any(|d| d.stack.item == ITEM_BED),
        "exploding depths bed must not drop a bed item"
    );

    let mut broken_netherrack = 0usize;
    let mut fire_blocks = 0usize;
    for x in 1..=12 {
        for y in 64..=68 {
            for z in 1..=12 {
                let block = view
                    .block(Dimension::DEPTHS, BlockPos::new(x, y, z))
                    .unwrap();
                if y == 64 && block != NETHERRACK {
                    broken_netherrack += 1;
                }
                if matches!(block_id(block), Some(BlockId::Fire | BlockId::SoulFire)) {
                    fire_blocks += 1;
                }
            }
        }
    }
    assert!(
        broken_netherrack > 0,
        "radius-5 depths bed blast must carve netherrack"
    );
    assert!(
        fire_blocks > 0,
        "depths bed blast must light at least one fire block"
    );

    let residents = state.residents();
    assert!(residents.sleeping.is_empty());
    let actor = view.actor(ActorKey::Player(session)).unwrap();
    assert_eq!(
        actor.lifecycle,
        ActorLifecycle::Respawning,
        "point-blank depths bed blast must kill and settle player death on the same tick"
    );
    assert!(
        matches!(
            residents.runtimes[&ActorKey::Player(session)].aux,
            ActorAux::Player { respawn: None, .. }
        ),
        "exploding bed must not set respawn anchor"
    );
}

#[test]
fn tnt_crafting_and_slash_give_commands() {
    let mut state = authority(160);
    let session = admit_session(&mut state, 1, "Crafter");
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env(
            160,
            0,
            6000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&flat_floor_cells(64, STONE))).unwrap(),
        );
        stage_player(
            &mut ctx,
            session,
            DIM,
            [4.5, 65.0, 4.5],
            LookAngles::try_new(0.0, 0.0).unwrap(),
            std::array::from_fn(|_| ItemStack::default()),
            ItemStack::default(),
        );
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    for text in ["/give tnt 4", "/give gunpowder 5"] {
        state
            .submit(
                session,
                PlayIntent::Chat(
                    ChatIntent::try_new(CommandText::try_from_canonical(text.to_owned()).unwrap())
                        .unwrap(),
                ),
            )
            .unwrap();
    }
    state.advance_tick_full().unwrap();

    let inv = &state.residents().inventories[&ActorKey::Player(session)];
    assert_eq!(
        inv.slots[0],
        ItemStack {
            item: ITEM_TNT,
            count: 4,
            durability: 0,
            components: None,
        }
    );
    assert_eq!(
        inv.slots[1],
        ItemStack {
            item: ITEM_GUNPOWDER,
            count: 5,
            durability: 0,
            components: None,
        }
    );

    let s = |item| ItemStack {
        item,
        count: 1,
        durability: 0,
        components: None,
    };
    let bench_pos = BlockPos::new(5, 65, 4);
    let bench_eye = [3.5_f32, 65.0 + 1.62, 4.5];
    let bench_look = look_at(bench_eye, [5.5, 65.5, 4.5]);
    for (idx, sands) in [
        [ITEM_SAND; 4],
        [ITEM_RED_SAND; 4],
        [ITEM_SAND, ITEM_RED_SAND, ITEM_SAND, ITEM_RED_SAND],
    ]
    .into_iter()
    .enumerate()
    {
        let mut bench_state = authority(161 + idx as i64);
        let bench_session = admit_session(&mut bench_state, 2 + idx as u8, "BenchCrafter");
        {
            let mut ctx = TickContext::restage(&mut bench_state, TickBudget::full());
            ctx.stage(RuleEffect::Environment(env(
                161 + idx as i64,
                0,
                6000,
                SurvivalDifficulty::Normal,
            )))
            .unwrap();
            let mut cells = flat_floor_cells(64, STONE);
            cells.push((bench_pos, domain::blocks::WORKBENCH));
            ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
            let actor = stage_player(
                &mut ctx,
                bench_session,
                DIM,
                [3.5, 65.0, 4.5],
                bench_look,
                std::array::from_fn(|_| ItemStack::default()),
                ItemStack::default(),
            );
            let mut inv = ctx.read().inventory(actor).unwrap().clone();
            inv.crafting_size = domain::CraftingSize::Workbench;
            inv.crafting = [
                s(ITEM_GUNPOWDER),
                s(sands[0]),
                s(ITEM_GUNPOWDER),
                s(sands[1]),
                s(ITEM_GUNPOWDER),
                s(sands[2]),
                s(ITEM_GUNPOWDER),
                s(sands[3]),
                s(ITEM_GUNPOWDER),
            ];
            ctx.preload_inventory(actor, inv);
            let mut rt = ctx.read().runtime(actor).unwrap().clone();
            rt.aux = ActorAux::Player {
                respawn: None,
                workbench: Some(bench_pos),
            };
            ctx.stage(RuleEffect::Runtime(rt)).unwrap();
            let residents = ctx.resident_snapshot();
            drop(ctx);
            bench_state.commit_residents(residents);
        }

        bench_state
            .submit(
                bench_session,
                PlayIntent::Sequenced {
                    sequence: 1,
                    command: Command::MenuClick(
                        MenuClick::try_new(
                            MenuTarget::Workbench,
                            MenuAction::Pickup {
                                slot: 0,
                                primary: true,
                            },
                        )
                        .unwrap(),
                    ),
                },
            )
            .unwrap();
        bench_state.advance_tick_full().unwrap();

        let after_inv = &bench_state.residents().inventories[&ActorKey::Player(bench_session)];
        assert_eq!(
            after_inv.carried,
            ItemStack {
                item: ITEM_TNT,
                count: 1,
                durability: 0,
                components: None,
            },
            "workbench craft variant {idx} must yield 1 TNT"
        );
        assert_eq!(
            after_inv.crafting,
            std::array::from_fn(|_| ItemStack::default())
        );
    }
}

#[test]
fn explosion_preserves_container_contents_when_chunk_drops_reach_capacity() {
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let chest_a = BlockPos::new(7, 65, 8);
    let chest_b = BlockPos::new(9, 65, 8);
    let chest_state = BlockState::chest(HorizontalFacing::North, ChestType::Single).id();

    let mut cells = flat_floor_cells(64, STONE);
    cells.push((chest_a, chest_state));
    cells.push((chest_b, chest_state));
    let mut chunk = make_chunk(&cells);
    chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: chunk_block_index(chest_a),
        items: std::array::from_fn(|i| {
            if i < 20 {
                ItemStack {
                    item: ITEM_IRON_SWORD,
                    count: 1,
                    durability: (i + 1) as u16,
                    components: None,
                }
            } else {
                ItemStack::default()
            }
        }),
    };
    chunk.chests[1] = ChestSlot {
        generation: 1,
        active: true,
        block_index: chunk_block_index(chest_b),
        items: std::array::from_fn(|i| {
            if i < 20 {
                ItemStack {
                    item: ITEM_IRON_SWORD,
                    count: 1,
                    durability: (i + 21) as u16,
                    components: None,
                }
            } else {
                ItemStack::default()
            }
        }),
    };

    let mut state = authority(170);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        170,
        0,
        6000,
        SurvivalDifficulty::Normal,
    )))
    .unwrap();
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).unwrap());

    explode(
        &mut ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [8.5, 65.5, 8.5],
            radius: 4.0,
            interaction: BlockInteraction::DestroyWithDecay,
            fire: false,
            source: ExplosionSource::PrimedTnt {
                id: PrimedTntId::try_new(17).unwrap(),
                owner: None,
            },
        },
    )
    .unwrap();

    let view = ctx.read();
    let mut conserved: Vec<u16> = view
        .drops(key)
        .iter()
        .filter(|d| d.stack.item == ITEM_IRON_SWORD)
        .map(|d| d.stack.durability)
        .collect();
    let mut intact_chests = 0usize;
    for pos in [chest_a, chest_b] {
        let block_is_chest = block_id(view.block(DIM, pos).unwrap()) == Some(BlockId::Chest);
        let container = view.container_at(DIM, pos, ContainerKind::Chest);
        assert_eq!(
            block_is_chest,
            container.is_some(),
            "chest block and container slot at {pos:?} must stay synchronized"
        );
        if let Some(record) = container {
            intact_chests += 1;
            let ContainerSlots::Chest(items) = record.slots else {
                panic!("expected chest slots");
            };
            conserved.extend(
                items
                    .iter()
                    .filter(|stack| stack.item == ITEM_IRON_SWORD && stack.count > 0)
                    .map(|stack| stack.durability),
            );
        }
    }
    conserved.sort_unstable();
    let expected: Vec<u16> = (1..=40).collect();
    assert_eq!(
        intact_chests, 1,
        "one chest spills into 20 slots and the overflowing second chest must stay intact"
    );
    assert_eq!(
        conserved, expected,
        "all 40 stored swords must be conserved across drops and intact containers"
    );

    let mut sat_cells = flat_floor_cells(64, STONE);
    let sat_chest = BlockPos::new(11, 65, 12);
    let sat_dirt = BlockPos::new(13, 65, 12);
    sat_cells.push((sat_chest, chest_state));
    sat_cells.push((sat_dirt, DIRT));
    let mut sat_chunk = make_chunk(&sat_cells);
    sat_chunk.chests[0] = ChestSlot {
        generation: 1,
        active: true,
        block_index: chunk_block_index(sat_chest),
        items: {
            let mut items = std::array::from_fn(|_| ItemStack::default());
            items[0] = ItemStack {
                item: ITEM_DIAMOND,
                count: 5,
                durability: 0,
                components: None,
            };
            items[1] = ItemStack {
                item: ITEM_GOLD_INGOT,
                count: 3,
                durability: 0,
                components: None,
            };
            items
        },
    };
    let mut sat_state = authority(171);
    let mut sat_ctx = TickContext::harness_full(&mut sat_state);
    sat_ctx
        .stage(RuleEffect::Environment(env(
            171,
            0,
            6000,
            SurvivalDifficulty::Normal,
        )))
        .unwrap();
    sat_ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, sat_chunk).unwrap());
    let far_pos = BlockPos::new(0, 65, 0);
    let far_origin = FiniteVec3::try_new([0.5, 65.5, 0.5]).unwrap();
    for slot_idx in 0..32u16 {
        let batch = DropBatch::try_new(
            DropSource::System {
                rule: SystemRule::Support,
                tick: 0,
                target: far_pos,
            },
            DIM,
            far_origin,
            vec![ItemStack {
                item: ITEM_IRON_SWORD,
                count: 1,
                durability: slot_idx + 1,
                components: None,
            }],
            0,
        )
        .unwrap();
        sat_ctx.stage(RuleEffect::Drops(batch)).unwrap();
    }

    explode(
        &mut sat_ctx,
        ExplosionSpec {
            dimension: DIM,
            center: [12.5, 65.5, 12.5],
            radius: 3.0,
            interaction: BlockInteraction::DestroyWithDecay,
            fire: false,
            source: ExplosionSource::PrimedTnt {
                id: PrimedTntId::try_new(18).unwrap(),
                owner: None,
            },
        },
    )
    .unwrap();

    let sat_view = sat_ctx.read();
    assert_eq!(
        sat_view.block(DIM, sat_dirt),
        Some(AIR),
        "ordinary dirt still breaks even when chunk drop slots are saturated"
    );
    assert_eq!(
        sat_view.block(DIM, sat_chest),
        Some(chest_state),
        "stocked chest must remain intact when chunk drop slots are saturated"
    );
    let preserved = sat_view
        .container_at(DIM, sat_chest, ContainerKind::Chest)
        .expect("stocked chest container record must stay active");
    let ContainerSlots::Chest(items) = preserved.slots else {
        panic!("expected chest slots");
    };
    assert_eq!(
        items[0],
        ItemStack {
            item: ITEM_DIAMOND,
            count: 5,
            durability: 0,
            components: None,
        }
    );
    assert_eq!(
        items[1],
        ItemStack {
            item: ITEM_GOLD_INGOT,
            count: 3,
            durability: 0,
            components: None,
        }
    );
}
