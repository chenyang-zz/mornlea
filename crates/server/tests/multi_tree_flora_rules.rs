use std::collections::BTreeSet;

use domain::blocks::{
    AIR, ALLIUM, AZURE_BLUET, Axis, BLUE_ORCHID, BROWN_MUSHROOM, BlockState, CACTUS, CORNFLOWER,
    DANDELION, DIRT, FERN, GRASS, LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_SOURCE,
    LILY_OF_THE_VALLEY, MELON, OAK_LOG, OXEYE_DAISY, POPPY, PUMPKIN, RED_MUSHROOM, SAND, STONE,
    SUGAR_CANE, TALL_GRASS_LOWER, TALL_GRASS_UPPER, WATER_SOURCE, WoodSpecies, block_id,
};
use domain::items::*;
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CraftingSize, Dimension,
    FiniteVec3, HeldActions, LookAngles, MenuAction, MenuClick, MenuTarget, MotionState,
    MotionStateParts, Movement, PlacementIntent, PlayerControl, PlayerControlParts, PlayerId,
    RejectReason, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::*;
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::world::ReadyChunk;
use server::rules::{eating, harvest, menu, player_survival, random_blocks, supports, tools};
use server::state::{AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap()
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).unwrap();
    let start = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
    state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap()
}

fn player_actor(
    session: SessionKey,
    tag: u8,
    position: [f32; 3],
    look: LookAngles,
    health: f32,
    hunger: u8,
) -> ActorRecord {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(bytes),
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
        saturation: 0.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::default(); 4],
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        look,
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            oxygen: 300,
            hunger,
            saturation_zero: true,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap()
}

fn flat_chunk(blocks: &[(BlockPos, u16)]) -> storage::Chunk {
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
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Single,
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
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
    storage::Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn env(seed: i64, next_tick: u64, random_attempts: u8) -> EnvironmentState {
    let base = RuleTunables::source_defaults();
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: base.physics(),
        eating_ticks: base.eating_ticks(),
        furnace_burn_ticks: base.furnace_burn_ticks(),
        furnace_smelt_ticks: base.furnace_smelt_ticks(),
        fluid_delay: base.fluid_delay(),
        random_attempts,
        interaction_reach: base.interaction_reach(),
        eye_height: base.eye_height(),
        drop_pickup_delay_ticks: base.drop_pickup_delay_ticks(),
        player_drop_pickup_delay_ticks: base.player_drop_pickup_delay_ticks(),
        drop_lifetime_ticks: base.drop_lifetime_ticks(),
    })
    .unwrap();
    EnvironmentState {
        seed,
        next_tick,
        world_time: 6000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables,
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt();
    LookAngles::try_new((-dx).atan2(-dz), dy.atan2(horiz)).unwrap()
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: domain::durability_max(item).unwrap_or(0),
    }
}

fn try_place_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    item: u16,
) -> Result<MutationOutcome, RuleReject> {
    let actor = ActorKey::Player(session);
    let look = look_at([pos[0], pos[1] + 1.62, pos[2]], target_point);
    ctx.stage(RuleEffect::Actor(player_actor(
        session, tag, pos, look, 20.0, 20,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(item, 4);
    ctx.preload_inventory(actor, inv);
    let intent = PlacementIntent::try_new(look, 0).unwrap();
    let resolved = resolve_place(actor, &intent, &ctx.read())?;
    ctx.transaction().try_place(resolved)
}

fn mine_from(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    tool: u16,
) -> MutationOutcome {
    let actor = ActorKey::Player(session);
    let look = look_at([pos[0], pos[1] + 1.62, pos[2]], target_point);
    ctx.stage(RuleEffect::Actor(player_actor(
        session, tag, pos, look, 20.0, 20,
    )))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    if tool != 0 {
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
    let resolved = resolve_mine(actor, &ctrl, &ctx.read())
        .expect("mine resolves")
        .expect("mine target");
    ctx.transaction().try_mine(resolved).expect("mine commits")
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
    let obs = ctx
        .read()
        .observation(Dimension::OVERWORLD, pos)
        .expect("block observed");
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(obs, block).unwrap()],
        )
        .unwrap();
}

#[test]
fn multi_species_logs_leaves_shears_decay_and_sapling_growth() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let new_species = [
        WoodSpecies::Birch,
        WoodSpecies::Spruce,
        WoodSpecies::Jungle,
        WoodSpecies::Acacia,
    ];

    for (idx, species) in new_species.into_iter().enumerate() {
        let mut state = authority(42);
        let session = admit_player(&mut state, idx as u8 + 1, "Forester");
        let trunk = BlockPos::new(8, 2, 8);
        let leaf_pos = BlockPos::new(9, 2, 8);
        let persistent_leaf = BlockPos::new(5, 2, 5);
        let seed = (1i64..200)
            .find(|&s| harvest::leaf_sapling(s, 0, leaf_pos))
            .expect("seed with sapling roll");

        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(seed, 1, 64)))
            .unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                flat_chunk(&[
                    (BlockPos::new(8, 1, 8), STONE),
                    (trunk, species.log_block().default_state_id()),
                    (
                        leaf_pos,
                        BlockState::wood_leaves(species, 1, false).unwrap().id(),
                    ),
                    (
                        persistent_leaf,
                        BlockState::wood_leaves(species, 7, true).unwrap().id(),
                    ),
                ]),
            )
            .unwrap(),
        );

        // Place species log sideways (+X face) and verify axis + drop.
        try_place_from(
            &mut ctx,
            session,
            idx as u8 + 1,
            [11.5, 1.0, 8.5],
            [9.0, 1.5, 8.5],
            species.log_item(),
        )
        .expect("place sideways log");
        let side_log = BlockPos::new(9, 1, 8);
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, side_log),
            Some(BlockState::wood_log(species, Axis::X).id())
        );

        // Place species leaves next to the trunk -> persistent=true, distance=1.
        try_place_from(
            &mut ctx,
            session,
            idx as u8 + 1,
            [8.5, 3.0, 6.5],
            [8.5, 3.0, 8.5],
            species.leaves_item(),
        )
        .expect("place leaves");
        let placed_leaf = BlockPos::new(8, 3, 8);
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, placed_leaf),
            Some(BlockState::wood_leaves(species, 1, true).unwrap().id())
        );

        // Shearing species leaves drops the matching species leaves item and wears shears.
        mine_from(
            &mut ctx,
            session,
            idx as u8 + 1,
            [8.5, 3.0, 6.5],
            [8.5, 3.5, 8.5],
            ITEM_SHEARS,
        );
        assert!(
            ctx.read()
                .drops(key)
                .iter()
                .any(|d| d.stack.item == species.leaves_item() && d.stack.count == 1),
            "shears should drop leaves item for {species:?}"
        );
        assert_eq!(
            ctx.read()
                .inventory(ActorKey::Player(session))
                .unwrap()
                .slots[0]
                .durability,
            237
        );

        // Removing both logs cascades natural leaf distance to 7 while preserving species BlockId.
        set_block(&mut ctx, trunk, AIR);
        set_block(&mut ctx, side_log, AIR);
        run_support(&mut ctx);
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, leaf_pos),
            Some(BlockState::wood_leaves(species, 7, false).unwrap().id())
        );

        // Random ticks decay natural distance-7 leaves into the matching species sapling,
        // while leaving persistent distance-7 leaves intact.
        for tick in 2..400u64 {
            ctx.stage(RuleEffect::Environment(env(seed, tick, 64)))
                .unwrap();
            random_blocks::advance(&mut ctx, &[key]).unwrap();
            if ctx.read().block(Dimension::OVERWORLD, leaf_pos) == Some(AIR) {
                break;
            }
        }
        assert_eq!(ctx.read().block(Dimension::OVERWORLD, leaf_pos), Some(AIR));
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, persistent_leaf),
            Some(BlockState::wood_leaves(species, 7, true).unwrap().id())
        );
        assert!(
            ctx.read()
                .drops(key)
                .iter()
                .any(|d| d.stack.item == species.sapling_item()),
            "decayed {species:?} leaves should drop matching sapling"
        );
    }

    // Verify cross-species log support: oak log supports birch leaves at distance 1.
    let mut state = authority(42);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(42, 1, 3))).unwrap();
    let cross_leaf = BlockPos::new(6, 2, 6);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[(
                cross_leaf,
                BlockState::wood_leaves(WoodSpecies::Birch, 7, false)
                    .unwrap()
                    .id(),
            )]),
        )
        .unwrap(),
    );
    set_block(&mut ctx, BlockPos::new(5, 2, 6), OAK_LOG);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, cross_leaf),
        Some(
            BlockState::wood_leaves(WoodSpecies::Birch, 1, false)
                .unwrap()
                .id()
        )
    );

    // Random-tick and bone-meal growth for all 4 new saplings + height bound (>305 refused).
    for (idx, species) in new_species.into_iter().enumerate() {
        let root = BlockPos::new(8, 2, 8);
        let mut state = authority(77);
        let session = admit_player(&mut state, idx as u8 + 20, "Gardener");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(77, 1, 64))).unwrap();
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                flat_chunk(&[
                    (BlockPos::new(8, 1, 8), GRASS),
                    (root, species.sapling_block().default_state_id()),
                    (BlockPos::new(9, 2, 8), DANDELION),
                ]),
            )
            .unwrap(),
        );
        let actor = ActorKey::Player(session);
        let look = look_at([6.5, 3.62, 8.5], [8.5, 2.3, 8.5]);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            idx as u8 + 20,
            [6.5, 2.0, 8.5],
            look,
            20.0,
            20,
        )))
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(ITEM_BONE_MEAL, 32);
        ctx.preload_inventory(actor, inv);

        let mut grew = false;
        for attempt in 1..40u64 {
            ctx.stage(RuleEffect::Environment(env(77 + attempt as i64, 1, 3)))
                .unwrap();
            let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
                tick: 1,
                session: session.get(),
                sequence: attempt,
                arrival_index: 0,
                command: Command::BoneMeal(look),
            })
            .unwrap();
            tools::run(
                &mut ctx,
                RuleCall {
                    phase: RulePhase::Interaction,
                    actor: None,
                    command: Some(&cmd),
                    internal: None,
                },
            )
            .expect("bone meal succeeds on species sapling");
            if ctx.read().block(Dimension::OVERWORLD, root)
                == Some(species.log_block().default_state_id())
            {
                grew = true;
                break;
            }
        }
        assert!(grew, "bone meal should grow {species:?} sapling");

        let mut found_leaves = false;
        for dy in 1..=14 {
            for dz in -4..=4 {
                for dx in -4..=4 {
                    if ctx
                        .read()
                        .block(
                            Dimension::OVERWORLD,
                            BlockPos::new(root.x() + dx, root.y() + dy, root.z() + dz),
                        )
                        .and_then(block_id)
                        == Some(species.leaves_block())
                    {
                        found_leaves = true;
                    }
                }
            }
        }
        assert!(found_leaves, "grown {species:?} tree must generate leaves");
    }

    // Random-tick sapling growth for Birch at root Y <= 305 vs rejected at Y = 306.
    let mut state = authority(91);
    let mut ctx = TickContext::harness_full(&mut state);
    let rt_root = BlockPos::new(8, 2, 8);
    let high_root = BlockPos::new(4, 306, 4);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (BlockPos::new(8, 1, 8), DIRT),
                (
                    rt_root,
                    WoodSpecies::Birch.sapling_block().default_state_id(),
                ),
                (BlockPos::new(4, 305, 4), DIRT),
                (
                    high_root,
                    WoodSpecies::Birch.sapling_block().default_state_id(),
                ),
            ]),
        )
        .unwrap(),
    );
    for tick in 1..3000u64 {
        ctx.stage(RuleEffect::Environment(env(91, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(Dimension::OVERWORLD, rt_root)
            == Some(WoodSpecies::Birch.log_block().default_state_id())
        {
            break;
        }
    }
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, rt_root),
        Some(WoodSpecies::Birch.log_block().default_state_id())
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, high_root),
        Some(WoodSpecies::Birch.sapling_block().default_state_id())
    );
}

#[test]
fn wood_planks_tag_crafting_melon_crafting_and_eating() {
    let mut state = authority(7);
    let session = admit_player(&mut state, 30, "Crafter");
    let actor = ActorKey::Player(session);
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(7, 1, 3))).unwrap();
    let look = LookAngles::try_new(0.0, 0.0).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        30,
        [0.5, 64.0, 0.5],
        look,
        20.0,
        14,
    )))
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
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: Some(BlockPos::new(1, 64, 1)),
        },
    }))
    .unwrap();

    let empty = ItemStack::default();
    let cases = [
        // 4 species log -> 4 matching planks
        (
            [
                stack(ITEM_BIRCH_LOG, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_BIRCH_PLANKS, 4),
        ),
        (
            [
                stack(ITEM_SPRUCE_LOG, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_SPRUCE_PLANKS, 4),
        ),
        (
            [
                stack(ITEM_JUNGLE_LOG, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_JUNGLE_PLANKS, 4),
        ),
        (
            [
                stack(ITEM_ACACIA_LOG, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_ACACIA_PLANKS, 4),
        ),
        // Mixed species planks -> sticks
        (
            [
                stack(ITEM_BIRCH_PLANKS, 1),
                empty,
                empty,
                stack(ITEM_ACACIA_PLANKS, 1),
                empty,
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_STICK, 4),
        ),
        // Mixed species planks -> workbench
        (
            [
                stack(ITEM_BIRCH_PLANKS, 1),
                stack(ITEM_SPRUCE_PLANKS, 1),
                empty,
                stack(ITEM_JUNGLE_PLANKS, 1),
                stack(ITEM_ACACIA_PLANKS, 1),
                empty,
                empty,
                empty,
                empty,
            ],
            stack(ITEM_WORKBENCH, 1),
        ),
        // Mixed species planks -> chest
        (
            [
                stack(ITEM_OAK_PLANKS, 1),
                stack(ITEM_BIRCH_PLANKS, 1),
                stack(ITEM_SPRUCE_PLANKS, 1),
                stack(ITEM_JUNGLE_PLANKS, 1),
                empty,
                stack(ITEM_ACACIA_PLANKS, 1),
                stack(ITEM_BIRCH_PLANKS, 1),
                stack(ITEM_SPRUCE_PLANKS, 1),
                stack(ITEM_JUNGLE_PLANKS, 1),
            ],
            stack(ITEM_CHEST, 1),
        ),
        // 9x melon slice -> melon
        ([stack(ITEM_MELON_SLICE, 1); 9], stack(ITEM_MELON, 1)),
    ];

    for (seq, (grid, expected)) in cases.into_iter().enumerate() {
        let mut inv = InventoryRecord::empty();
        inv.crafting_size = CraftingSize::Workbench;
        inv.crafting = grid;
        ctx.preload_inventory(actor, inv);
        let cmd = CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 1,
            session: session.get(),
            sequence: seq as u64 + 1,
            arrival_index: 0,
            command: Command::MenuClick(
                MenuClick::try_new(MenuTarget::Workbench, MenuAction::QuickMove { slot: 0 })
                    .unwrap(),
            ),
        })
        .unwrap();
        menu::admit_click(&mut ctx, &cmd).unwrap();
        assert_eq!(
            ctx.read().inventory(actor).unwrap().slots[8],
            expected,
            "recipe {seq}"
        );
    }

    // Melon slice food properties and eating flow (+2 hunger, +1.2 saturation).
    let props = player_survival::food_properties(ITEM_MELON_SLICE).expect("melon slice food");
    assert_eq!(props.nutrition, 2);
    assert!((props.saturation - 1.2).abs() < 1.0e-6);

    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_MELON_SLICE, 2);
    ctx.preload_inventory(actor, inv);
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
            eating: true,
            sprinting: false,
            sneaking: false,
        },
    }));
    ctx.stage(RuleEffect::Runtime(rt)).unwrap();
    for _ in 0..32 {
        eating::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::Eating,
                actor: Some(actor),
                command: None,
                internal: None,
            },
        )
        .unwrap();
    }
    assert_eq!(ctx.read().actor(actor).unwrap().survival.hunger(), 16);
    assert!((ctx.read().runtime(actor).unwrap().saturation - 1.2).abs() < 1.0e-5);
    assert_eq!(ctx.read().inventory(actor).unwrap().slots[0].count, 1);

    // Melon slice is not placeable.
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, flat_chunk(&[])).unwrap());
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            30,
            [4.5, 1.0, 4.5],
            [6.5, 1.0, 4.5],
            ITEM_MELON_SLICE,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
}

#[test]
fn sugar_cane_water_placement_cascade_and_random_tick_growth() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut state = authority(12);
    let session = admit_player(&mut state, 40, "Farmer");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(12, 1, 64))).unwrap();
    let dry_sand = BlockPos::new(4, 1, 4);
    let wet_sand = BlockPos::new(8, 1, 8);
    let water_pos = BlockPos::new(9, 1, 8);
    let water_cell = BlockPos::new(9, 2, 8);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (dry_sand, SAND),
                (wet_sand, SAND),
                (water_pos, WATER_SOURCE),
                (water_cell, WATER_SOURCE),
            ]),
        )
        .unwrap(),
    );

    // Refuses dry sand, water target cell, and unobserved horizontal neighbor with no water.
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            40,
            [2.5, 2.0, 4.5],
            [4.5, 2.0, 4.5],
            ITEM_SUGAR_CANE,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            40,
            [11.5, 2.0, 8.5],
            [9.5, 2.0, 8.5],
            ITEM_SUGAR_CANE,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
    let edge_sand = BlockPos::new(15, 1, 8);
    set_block(&mut ctx, edge_sand, SAND);
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            40,
            [13.5, 2.0, 8.5],
            [15.5, 2.0, 8.5],
            ITEM_SUGAR_CANE,
        ),
        Err(RuleReject::Wire(RejectReason::ChunkNotReady))
    );

    // Succeeds on sand adjacent to water, and stays intact while at least one water remains.
    let second_water = BlockPos::new(8, 1, 9);
    set_block(&mut ctx, second_water, WATER_SOURCE);
    try_place_from(
        &mut ctx,
        session,
        40,
        [6.5, 2.0, 8.5],
        [8.5, 2.0, 8.5],
        ITEM_SUGAR_CANE,
    )
    .expect("sugar cane on watered sand");
    let base_cane = BlockPos::new(8, 2, 8);
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, base_cane),
        Some(SUGAR_CANE)
    );
    set_block(&mut ctx, second_water, AIR);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, base_cane),
        Some(SUGAR_CANE),
        "sugar cane survives while another adjacent water remains"
    );

    // Random ticks advance age and grow sugar cane up to height 3, then cap there.
    let mut aged = false;
    for tick in 2..400u64 {
        ctx.stage(RuleEffect::Environment(env(12, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(Dimension::OVERWORLD, base_cane) != Some(SUGAR_CANE) {
            aged = true;
            break;
        }
    }
    assert!(aged, "sugar cane should advance age under random ticks");
    for y in [2, 3] {
        set_block(
            &mut ctx,
            BlockPos::new(8, y, 8),
            BlockState::sugar_cane(15).unwrap().id(),
        );
        for tick in 500..900u64 {
            ctx.stage(RuleEffect::Environment(env(12, tick + y as u64 * 1000, 64)))
                .unwrap();
            random_blocks::advance(&mut ctx, &[key]).unwrap();
            if ctx
                .read()
                .block(Dimension::OVERWORLD, BlockPos::new(8, y + 1, 8))
                .is_some_and(domain::mining::is_sugar_cane)
            {
                break;
            }
        }
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(8, y, 8)),
            Some(SUGAR_CANE),
            "parent cane resets to age 0 on upward growth"
        );
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(8, y + 1, 8)),
            Some(SUGAR_CANE),
            "new cane grows at age 0"
        );
    }
    // Further ticks do not exceed height 3.
    set_block(
        &mut ctx,
        BlockPos::new(8, 4, 8),
        BlockState::sugar_cane(15).unwrap().id(),
    );
    for tick in 1200..1300u64 {
        ctx.stage(RuleEffect::Environment(env(12, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
    }
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(8, 5, 8)),
        Some(AIR)
    );

    // Removing the adjacent water breaks the entire 3-tall column and drops 3 sugar cane.
    set_block(&mut ctx, water_pos, AIR);
    run_support(&mut ctx);
    for y in 2..=4 {
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(8, y, 8)),
            Some(AIR)
        );
    }
    let cane_drops: u32 = ctx
        .read()
        .drops(key)
        .iter()
        .filter(|d| d.stack.item == ITEM_SUGAR_CANE)
        .map(|d| u32::from(d.stack.count))
        .sum();
    assert_eq!(cane_drops, 3);
}

#[test]
fn cactus_placement_cascade_growth_and_contact_damage_cooldown() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut state = authority(19);
    let session = admit_player(&mut state, 50, "Desert");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(19, 1, 64))).unwrap();
    let dirt_base = BlockPos::new(4, 1, 4);
    let blocked_sand = BlockPos::new(6, 1, 4);
    let sand_base = BlockPos::new(8, 1, 8);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (dirt_base, DIRT),
                (blocked_sand, SAND),
                (BlockPos::new(7, 2, 4), STONE),
                (sand_base, SAND),
            ]),
        )
        .unwrap(),
    );

    // Cactus rejects dirt, horizontally obstructed sand, and unobserved chunk-edge neighbors.
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            50,
            [2.5, 2.0, 4.5],
            [4.5, 2.0, 4.5],
            ITEM_CACTUS,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            50,
            [4.5, 2.0, 4.5],
            [6.5, 2.0, 4.5],
            ITEM_CACTUS,
        ),
        Err(RuleReject::Wire(RejectReason::InvalidBlock))
    );
    let edge_sand = BlockPos::new(15, 1, 8);
    set_block(&mut ctx, edge_sand, SAND);
    assert_eq!(
        try_place_from(
            &mut ctx,
            session,
            50,
            [13.5, 2.0, 8.5],
            [15.5, 2.0, 8.5],
            ITEM_CACTUS,
        ),
        Err(RuleReject::Wire(RejectReason::ChunkNotReady))
    );

    // Succeeds on clear sand, grows to height 2 when age=15, and resets if blocked at height 3.
    try_place_from(
        &mut ctx,
        session,
        50,
        [6.5, 2.0, 8.5],
        [8.5, 2.0, 8.5],
        ITEM_CACTUS,
    )
    .expect("cactus on clear sand");
    let c1 = BlockPos::new(8, 2, 8);
    let c2 = BlockPos::new(8, 3, 8);
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c1), Some(CACTUS));

    set_block(&mut ctx, c1, BlockState::cactus(15).unwrap().id());
    for tick in 2..400u64 {
        ctx.stage(RuleEffect::Environment(env(19, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(Dimension::OVERWORLD, c2) == Some(CACTUS) {
            break;
        }
    }
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c1), Some(CACTUS));
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c2), Some(CACTUS));

    // When a horizontal neighbor blocks growth above c2, age=15 resets to 0 without growing.
    let c3 = BlockPos::new(8, 4, 8);
    set_block(&mut ctx, BlockPos::new(9, 4, 8), STONE);
    set_block(&mut ctx, c2, BlockState::cactus(15).unwrap().id());
    for tick in 401..800u64 {
        ctx.stage(RuleEffect::Environment(env(19, tick, 64)))
            .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        if ctx.read().block(Dimension::OVERWORLD, c2) == Some(CACTUS) {
            break;
        }
    }
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c2), Some(CACTUS));
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c3), Some(AIR));

    // Placing a blocking neighbor (lava or solid) beside c1 cascades both c1 and c2.
    set_block(&mut ctx, BlockPos::new(9, 2, 8), LAVA_SOURCE);
    run_support(&mut ctx);
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c1), Some(AIR));
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, c2), Some(AIR));
    let cactus_drops: u32 = ctx
        .read()
        .drops(key)
        .iter()
        .filter(|d| d.stack.item == ITEM_CACTUS)
        .map(|d| u32::from(d.stack.count))
        .sum();
    assert_eq!(cactus_drops, 2);

    // Player cactus contact damage + hurt cooldown across full authority ticks.
    let mut live = authority(23);
    let live_session = admit_player(&mut live, 51, "Prickled");
    let live_actor = ActorKey::Player(live_session);
    let look = LookAngles::try_new(0.0, 0.0).unwrap();
    {
        let mut init = TickContext::restage(&mut live, TickBudget::full());
        init.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                flat_chunk(&[
                    (BlockPos::new(8, 1, 8), SAND),
                    (BlockPos::new(8, 2, 8), CACTUS),
                ]),
            )
            .unwrap(),
        );
        init.stage(RuleEffect::Environment(env(23, 0, 0))).unwrap();
        // Stand directly on top of the cactus at y = 3.0.
        init.stage(RuleEffect::Actor(player_actor(
            live_session,
            51,
            [8.5, 3.0, 8.5],
            look,
            20.0,
            20,
        )))
        .unwrap();
        init.preload_inventory(live_actor, InventoryRecord::empty());
        let residents = init.resident_snapshot();
        drop(init);
        live.commit_residents(residents);
    }

    let read_health = |s: &AuthorityState| -> u8 {
        s.settled_read()
            .unwrap()
            .actor(live_actor)
            .unwrap()
            .survival
            .health()
    };
    live.advance_tick_full().unwrap();
    assert_eq!(
        read_health(&live),
        19,
        "first cactus contact deals 1 damage"
    );
    for tick_idx in 2..=10 {
        live.advance_tick_full().unwrap();
        assert_eq!(
            read_health(&live),
            19,
            "invulnerability cooldown blocks repeat damage on tick {tick_idx}"
        );
    }
    live.advance_tick_full().unwrap();
    assert_eq!(
        read_health(&live),
        18,
        "cactus deals 1 damage again once cooldown drops to 10"
    );
}

#[test]
fn flowers_mushrooms_fern_double_plants_and_melon_drops() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut state = authority(31);
    let session = admit_player(&mut state, 60, "Botanist");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(31, 1, 3))).unwrap();

    // Flowers (all 8) + fern place on grass/dirt and pop on support removal.
    let flowers = [
        (ITEM_DANDELION, DANDELION),
        (ITEM_POPPY, POPPY),
        (ITEM_BLUE_ORCHID, BLUE_ORCHID),
        (ITEM_ALLIUM, ALLIUM),
        (ITEM_AZURE_BLUET, AZURE_BLUET),
        (ITEM_OXEYE_DAISY, OXEYE_DAISY),
        (ITEM_CORNFLOWER, CORNFLOWER),
        (ITEM_LILY_OF_THE_VALLEY, LILY_OF_THE_VALLEY),
    ];
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (BlockPos::new(4, 1, 4), GRASS),
                (BlockPos::new(6, 1, 4), STONE),
                (
                    BlockPos::new(8, 1, 4),
                    BlockState::leaves(1, true).unwrap().id(),
                ),
                (BlockPos::new(4, 1, 8), GRASS),
                (BlockPos::new(4, 2, 8), TALL_GRASS_LOWER),
                (BlockPos::new(4, 3, 8), TALL_GRASS_UPPER),
                (BlockPos::new(6, 1, 8), DIRT),
                (BlockPos::new(6, 2, 8), LARGE_FERN_LOWER),
                (BlockPos::new(6, 3, 8), LARGE_FERN_UPPER),
                (BlockPos::new(8, 1, 8), STONE),
                (BlockPos::new(8, 2, 8), LARGE_FERN_UPPER),
                (BlockPos::new(10, 1, 8), GRASS),
                (BlockPos::new(10, 2, 8), TALL_GRASS_LOWER),
                (BlockPos::new(10, 3, 8), TALL_GRASS_UPPER),
                (BlockPos::new(12, 1, 8), PUMPKIN),
            ]),
        )
        .unwrap(),
    );

    for (item, block) in flowers {
        assert_eq!(
            try_place_from(
                &mut ctx,
                session,
                60,
                [6.5, 2.0, 2.5],
                [6.5, 2.0, 4.5],
                item
            ),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
            "flower {item} must not place on stone"
        );
        try_place_from(
            &mut ctx,
            session,
            60,
            [4.5, 2.0, 2.5],
            [4.5, 2.0, 4.5],
            item,
        )
        .expect("flower places on grass");
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(4, 2, 4)),
            Some(block)
        );
        set_block(&mut ctx, BlockPos::new(4, 1, 4), AIR);
        run_support(&mut ctx);
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(4, 2, 4)),
            Some(AIR)
        );
        assert!(
            ctx.read().drops(key).iter().any(|d| d.stack.item == item),
            "broken flower support must drop {item}"
        );
        set_block(&mut ctx, BlockPos::new(4, 1, 4), GRASS);
    }

    // Fern places on grass, shears drop ITEM_FERN.
    try_place_from(
        &mut ctx,
        session,
        60,
        [4.5, 2.0, 2.5],
        [4.5, 2.0, 4.5],
        ITEM_FERN,
    )
    .expect("fern places on grass");
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(4, 2, 4)),
        Some(FERN)
    );
    mine_from(
        &mut ctx,
        session,
        60,
        [4.5, 2.0, 2.5],
        [4.5, 2.3, 4.5],
        ITEM_SHEARS,
    );
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_FERN && d.stack.count == 1)
    );

    // Mushrooms require sturdy full top face (stone ok, leaves rejected) and pop on support break.
    for (item, block) in [
        (ITEM_BROWN_MUSHROOM, BROWN_MUSHROOM),
        (ITEM_RED_MUSHROOM, RED_MUSHROOM),
    ] {
        assert_eq!(
            try_place_from(
                &mut ctx,
                session,
                60,
                [8.5, 2.0, 2.5],
                [8.5, 2.0, 4.5],
                item
            ),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
            "mushroom {item} must not place on leaves"
        );
        try_place_from(
            &mut ctx,
            session,
            60,
            [6.5, 2.0, 2.5],
            [6.5, 2.0, 4.5],
            item,
        )
        .expect("mushroom places on stone");
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(6, 2, 4)),
            Some(block)
        );
        set_block(&mut ctx, BlockPos::new(6, 1, 4), AIR);
        run_support(&mut ctx);
        assert_eq!(
            ctx.read()
                .block(Dimension::OVERWORLD, BlockPos::new(6, 2, 4)),
            Some(AIR)
        );
        assert!(ctx.read().drops(key).iter().any(|d| d.stack.item == item));
        set_block(&mut ctx, BlockPos::new(6, 1, 4), STONE);
    }

    // Double plant mining: mining TallGrass upper clears both halves atomically.
    mine_from(&mut ctx, session, 60, [4.5, 2.0, 6.5], [4.5, 3.3, 8.5], 0);
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(4, 2, 8)),
        Some(AIR)
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(4, 3, 8)),
        Some(AIR)
    );

    // Mining LargeFern lower with shears clears both halves and drops 2 ITEM_FERN.
    mine_from(
        &mut ctx,
        session,
        60,
        [6.5, 2.0, 6.5],
        [6.5, 2.3, 8.5],
        ITEM_SHEARS,
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(6, 2, 8)),
        Some(AIR)
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(6, 3, 8)),
        Some(AIR)
    );
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_FERN && d.stack.count == 2)
    );

    // Mining an orphaned Upper half does not delete the unrelated Stone block beneath it.
    mine_from(&mut ctx, session, 60, [8.5, 2.0, 6.5], [8.5, 2.3, 8.5], 0);
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(8, 2, 8)),
        Some(AIR)
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(8, 1, 8)),
        Some(STONE)
    );

    // Breaking dirt beneath TallGrass cascades both halves to air.
    set_block(&mut ctx, BlockPos::new(10, 1, 8), AIR);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(10, 2, 8)),
        Some(AIR)
    );
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(10, 3, 8)),
        Some(AIR)
    );

    // Removing the upper half of LargeFern cascades the lower half via settle_below.
    set_block(&mut ctx, BlockPos::new(10, 1, 8), GRASS);
    set_block(&mut ctx, BlockPos::new(10, 2, 8), LARGE_FERN_LOWER);
    set_block(&mut ctx, BlockPos::new(10, 3, 8), LARGE_FERN_UPPER);
    set_block(&mut ctx, BlockPos::new(10, 3, 8), AIR);
    run_support(&mut ctx);
    assert_eq!(
        ctx.read()
            .block(Dimension::OVERWORLD, BlockPos::new(10, 2, 8)),
        Some(AIR)
    );

    // Pumpkin drops 1 ITEM_PUMPKIN.
    mine_from(&mut ctx, session, 60, [12.5, 1.0, 6.5], [12.5, 1.5, 8.5], 0);
    assert!(
        ctx.read()
            .drops(key)
            .iter()
            .any(|d| d.stack.item == ITEM_PUMPKIN && d.stack.count == 1)
    );

    // Melon drops 3..=7 ITEM_MELON_SLICE and varies across seeds/ticks.
    let mut counts = BTreeSet::new();
    for sample in 0..24u64 {
        let mut m_state = authority(100 + sample as i64);
        let m_session = admit_player(&mut m_state, sample as u8 + 80, "Melon");
        let mut m_ctx = TickContext::harness_full(&mut m_state);
        m_ctx
            .stage(RuleEffect::Environment(env(
                100 + sample as i64,
                sample * 11 + 1,
                3,
            )))
            .unwrap();
        let m_pos = BlockPos::new(4, 1, 4);
        m_ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, flat_chunk(&[(m_pos, MELON)])).unwrap(),
        );
        mine_from(
            &mut m_ctx,
            m_session,
            sample as u8 + 80,
            [4.5, 1.0, 2.5],
            [4.5, 1.5, 4.5],
            0,
        );
        let read = m_ctx.read();
        let drop = read
            .drops(key)
            .iter()
            .find(|d| d.stack.item == ITEM_MELON_SLICE)
            .expect("melon drops slices");
        assert!((3..=7).contains(&drop.stack.count));
        counts.insert(drop.stack.count);
    }
    assert!(
        counts.len() >= 3,
        "melon slice count should vary: {counts:?}"
    );
}
