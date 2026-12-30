use domain::blocks::{
    AIR, BED_FOOT_EAST, BED_FOOT_SOUTH, BED_HEAD_EAST, BED_HEAD_SOUTH, DIRT,
    DOOR_LOWER_SOUTH_CLOSED, DOOR_LOWER_SOUTH_OPEN, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, GLASS,
    GRASS, LEAVES, OAK_LOG, SAPLING, SHORT_GRASS, SNOW_LAYER_1, STONE, TORCH_STANDING,
    TORCH_WALL_POS_X, TORCH_WALL_POS_Z, WATER_FALLING, WATER_SOURCE, WHEAT_FIRST, WHEAT_MATURE,
};
use domain::items::{ITEM_BED, ITEM_DOOR, ITEM_TORCH, ITEM_WHEAT, ITEM_WHEAT_SEEDS};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    PlacementIntent, RejectReason, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, AuthorityInteraction, BlockObservation,
    BlockWrite, ChunkKey, EnvironmentState, InteractionKind, InventoryRecord, RuleCall, RuleEffect,
    RulePhase, RuleReject, RuleTunables, RuleTunablesParts, ServerLimits, SessionKey, SystemRule,
    TransportKind,
};
use server::core::mutation::resolve_place;
use server::core::world::ReadyChunk;
use server::rules::{random_blocks, supports, world_mutation};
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

fn env(
    tick: u64,
    attempts: u8,
    weather: Weather,
    world_time: u64,
    season_offset: u32,
) -> EnvironmentState {
    let tunables = RuleTunables::try_new(RuleTunablesParts {
        physics: RuleTunables::source_defaults().physics(),
        eating_ticks: 32,
        furnace_burn_ticks: 1600,
        furnace_smelt_ticks: 200,
        fluid_delay: 5,
        random_attempts: attempts,
        interaction_reach: 6.0,
        eye_height: 1.62,
        drop_pickup_delay_ticks: 10,
        player_drop_pickup_delay_ticks: 40,
        drop_lifetime_ticks: 6000,
    })
    .unwrap();
    EnvironmentState {
        seed: 7,
        next_tick: tick,
        world_time,
        day_phase_offset: 0,
        season_offset,
        weather,
        weather_remaining: 1000,
        difficulty: 0,
        tunables,
    }
}

fn obs(dim: Dimension, pos: BlockPos, block: u16) -> BlockObservation {
    BlockObservation::try_new(
        ChunkKey {
            dimension: dim,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        },
        1,
        1,
        pos,
        block,
    )
    .unwrap()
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

fn support_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Support,
        actor: None,
        command: None,
        internal: None,
    }
}

fn system_write(ctx: &mut TickContext<'_>, dim: Dimension, pos: BlockPos, block: u16) {
    let old = ctx.read().observation(dim, pos).unwrap();
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(old, block).unwrap()],
        )
        .unwrap();
}

fn player_actor(session: SessionKey, position: [f32; 3], yaw: f32, pitch: f32) -> ActorRecord {
    let mut id = [0u8; 16];
    id[0] = session.get() as u8;
    id[6] = 0x40;
    id[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).unwrap(),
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
            player_id: storage::PlayerId::from_bytes(id),
            revision: 1,
            display_name: "Ada".to_owned(),
            current: PlayerLocation {
                dimension: 0,
                position,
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
            armor: std::array::from_fn(|_| ItemStack::default()),
        }),
    )
    .unwrap()
}

fn sampled_pos(tick: u64, key: ChunkKey, section: u8) -> BlockPos {
    let cell = random_blocks::sample_cells(7, tick, key, section, 1).unwrap()[0];
    BlockPos::new(
        key.pos.x() * 16 + i32::from(cell & 15),
        -64 + i32::from(section) * 16 + i32::from(cell >> 8),
        key.pos.z() * 16 + i32::from((cell >> 4) & 15),
    )
}

#[test]
fn placement_preflight_aligns_door_bed_and_torch_sturdiness() {
    let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();

    for (support, expect_ok) in [
        (GLASS, true),
        (STONE, true),
        (FARMLAND_DRY, false),
        (LEAVES, false),
        (BED_FOOT_SOUTH, false),
    ] {
        let mut state = authority();
        let session = state.admit(login(1, "Ada"), TransportKind::Memory).unwrap();
        let actor = ActorKey::Player(session);
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
            .unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            look.yaw(),
            look.pitch(),
        )))
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: ITEM_DOOR,
            count: 2,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(actor, inv);
        for (pos, block) in [
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), AIR),
            (BlockPos::new(0, 66, 1), AIR),
            (BlockPos::new(0, 65, 2), STONE),
            (BlockPos::new(0, 64, 1), support),
        ] {
            ctx.preload_block(obs(Dimension::OVERWORLD, pos, block));
        }
        let result = resolve_place(
            actor,
            &PlacementIntent::try_new(look, 0).unwrap(),
            &ctx.read(),
        );
        if expect_ok {
            assert!(result.is_ok(), "door should accept support {support}");
        } else {
            assert_eq!(
                result,
                Err(RuleReject::Wire(RejectReason::InvalidBlock)),
                "door should reject support {support}"
            );
        }
    }

    for (supports_below, expected) in [
        (
            (None, None),
            Err(RuleReject::Wire(RejectReason::ChunkNotReady)),
        ),
        (
            (Some(STONE), None),
            Err(RuleReject::Wire(RejectReason::ChunkNotReady)),
        ),
        (
            (Some(AIR), Some(STONE)),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            (Some(STONE), Some(AIR)),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            (Some(LEAVES), Some(STONE)),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        (
            (Some(STONE), Some(LEAVES)),
            Err(RuleReject::Wire(RejectReason::InvalidBlock)),
        ),
        ((Some(STONE), Some(STONE)), Ok(())),
    ] {
        let mut state = authority();
        let session = state.admit(login(2, "Bea"), TransportKind::Memory).unwrap();
        let actor = ActorKey::Player(session);
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
            .unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            look.yaw(),
            look.pitch(),
        )))
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = ItemStack {
            item: ITEM_BED,
            count: 1,
            durability: 0,
            components: None,
        };
        ctx.preload_inventory(actor, inv);
        for (pos, block) in [
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ] {
            ctx.preload_block(obs(Dimension::OVERWORLD, pos, block));
        }
        if let Some(foot_support) = supports_below.0 {
            ctx.preload_block(obs(
                Dimension::OVERWORLD,
                BlockPos::new(0, 64, 1),
                foot_support,
            ));
        }
        if let Some(head_support) = supports_below.1 {
            ctx.preload_block(obs(
                Dimension::OVERWORLD,
                BlockPos::new(0, 64, 0),
                head_support,
            ));
        }
        let result = resolve_place(
            actor,
            &PlacementIntent::try_new(look, 0).unwrap(),
            &ctx.read(),
        );
        match expected {
            Ok(()) => {
                let placed = result.expect("bed on sturdy foot and head support must succeed");
                ctx.transaction().try_place(placed).unwrap();
                assert_eq!(
                    ctx.read()
                        .block(Dimension::OVERWORLD, BlockPos::new(0, 65, 1)),
                    Some(78)
                );
                assert_eq!(
                    ctx.read()
                        .block(Dimension::OVERWORLD, BlockPos::new(0, 65, 0)),
                    Some(82)
                );
            }
            Err(expected_reject) => {
                assert_eq!(
                    result,
                    Err(expected_reject),
                    "bed support {supports_below:?} mismatch"
                );
            }
        }
    }
}

#[test]
fn farmland_reverts_under_solid_and_pops_unsupported_crop() {
    let dim = Dimension::OVERWORLD;
    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
        .unwrap();

    let farm_a = BlockPos::new(1, 64, 1);
    let above_a = BlockPos::new(1, 65, 1);
    let farm_b = BlockPos::new(2, 64, 1);
    let above_b = BlockPos::new(2, 65, 1);
    let farm_c = BlockPos::new(4, 64, 1);
    let above_c = BlockPos::new(4, 65, 1);
    for (pos, block) in [
        (farm_a, FARMLAND_DRY),
        (above_a, AIR),
        (farm_b, FARMLAND_WET),
        (above_b, AIR),
        (farm_c, FARMLAND_WET),
        (above_c, WHEAT_MATURE),
    ] {
        ctx.preload_block(obs(dim, pos, block));
    }
    system_write(&mut ctx, dim, above_a, BED_FOOT_EAST);
    system_write(&mut ctx, dim, above_b, BED_HEAD_EAST);
    system_write(&mut ctx, dim, farm_c, DIRT);
    let report = supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(report.applied, 3);
    assert_eq!(ctx.read().block(dim, farm_a), Some(DIRT));
    assert_eq!(ctx.read().block(dim, farm_b), Some(DIRT));
    assert_eq!(ctx.read().block(dim, above_a), Some(BED_FOOT_EAST));
    assert_eq!(ctx.read().block(dim, above_b), Some(BED_HEAD_EAST));
    assert_eq!(ctx.read().block(dim, above_c), Some(AIR));
    let view = ctx.read();
    let drops = view.drops(obs(dim, above_c, AIR).key);
    assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT));
    assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT_SEEDS));
}

#[test]
fn door_support_loss_clears_both_halves_with_one_drop_and_cascades_torches() {
    let dim = Dimension::OVERWORLD;
    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
        .unwrap();
    let base = BlockPos::new(5, 64, 5);
    let lower = BlockPos::new(5, 65, 5);
    let upper = BlockPos::new(5, 66, 5);
    let torch_lower = BlockPos::new(5, 65, 6);
    let torch_upper = BlockPos::new(5, 66, 6);
    for (pos, block) in [
        (base, STONE),
        (lower, DOOR_LOWER_SOUTH_CLOSED),
        (upper, DOOR_UPPER),
        (torch_lower, TORCH_WALL_POS_Z),
        (torch_upper, TORCH_WALL_POS_Z),
    ] {
        ctx.preload_block(obs(dim, pos, block));
    }
    system_write(&mut ctx, dim, base, AIR);
    let report = supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(report.applied, 4);
    for pos in [lower, upper, torch_lower, torch_upper] {
        assert_eq!(ctx.read().block(dim, pos), Some(AIR), "pos {pos:?}");
    }
    let view = ctx.read();
    let drops = view.drops(obs(dim, lower, AIR).key);
    assert_eq!(
        drops.iter().filter(|d| d.stack.item == ITEM_DOOR).count(),
        1
    );
    assert_eq!(
        drops.iter().filter(|d| d.stack.item == ITEM_TORCH).count(),
        2
    );
}

#[test]
fn orphaned_door_and_bed_halves_clear_without_duplicate_drops() {
    let dim = Dimension::OVERWORLD;
    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
        .unwrap();
    let d1_lower = BlockPos::new(1, 65, 1);
    let d1_upper = BlockPos::new(1, 66, 1);
    let d2_lower = BlockPos::new(3, 65, 1);
    let d2_upper = BlockPos::new(3, 66, 1);
    let b_foot = BlockPos::new(5, 65, 1);
    let b_head = BlockPos::new(5, 65, 2);
    for (pos, block) in [
        (d1_lower, DOOR_LOWER_SOUTH_CLOSED),
        (d1_upper, DOOR_UPPER),
        (d2_lower, DOOR_LOWER_SOUTH_CLOSED),
        (d2_upper, DOOR_UPPER),
        (b_foot, BED_FOOT_SOUTH),
        (b_head, BED_HEAD_SOUTH),
    ] {
        ctx.preload_block(obs(dim, pos, block));
    }
    system_write(&mut ctx, dim, d1_upper, AIR);
    system_write(&mut ctx, dim, d2_lower, AIR);
    system_write(&mut ctx, dim, b_foot, AIR);
    let report = supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(report.applied, 3);
    assert_eq!(ctx.read().block(dim, d1_lower), Some(AIR));
    assert_eq!(ctx.read().block(dim, d2_upper), Some(AIR));
    assert_eq!(ctx.read().block(dim, b_head), Some(AIR));
    let view = ctx.read();
    let drops = view.drops(obs(dim, d1_lower, AIR).key);
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].stack.item, ITEM_DOOR);
}

#[test]
fn toggling_door_pops_wall_torches_on_both_lower_and_upper_halves() {
    let dim = Dimension::OVERWORLD;
    let mut state = authority();
    let session = state.admit(login(3, "Cal"), TransportKind::Memory).unwrap();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(1, 1, Weather::Clear, 6000, 0)))
        .unwrap();
    let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        [0.5, 64.0, 0.5],
        look.yaw(),
        look.pitch(),
    )))
    .unwrap();
    let lower = BlockPos::new(0, 65, 1);
    let upper = BlockPos::new(0, 66, 1);
    let torch_lower_south = BlockPos::new(0, 65, 2);
    let torch_upper_south = BlockPos::new(0, 66, 2);
    let torch_east = BlockPos::new(1, 66, 1);
    for (pos, block) in [
        (BlockPos::new(0, 65, 0), AIR),
        (lower, DOOR_LOWER_SOUTH_CLOSED),
        (upper, DOOR_UPPER),
        (torch_lower_south, TORCH_WALL_POS_Z),
        (torch_upper_south, TORCH_WALL_POS_Z),
        (torch_east, TORCH_WALL_POS_X),
    ] {
        ctx.preload_block(obs(dim, pos, block));
    }
    let toggle = AuthorityInteraction {
        session,
        look,
        kind: InteractionKind::Door,
        sequence: 1,
    };
    world_mutation::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: Some(&toggle),
        },
    )
    .unwrap();
    assert_eq!(ctx.read().block(dim, lower), Some(DOOR_LOWER_SOUTH_OPEN));
    let report = supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(report.applied, 2);
    assert_eq!(ctx.read().block(dim, torch_lower_south), Some(AIR));
    assert_eq!(ctx.read().block(dim, torch_upper_south), Some(AIR));
    assert_eq!(ctx.read().block(dim, torch_east), Some(TORCH_WALL_POS_X));
}

#[test]
fn section_mask_skips_inactive_sections_and_tracks_live_mutations_and_snow_seams() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    for cells in [
        vec![],
        vec![
            (BlockPos::new(1, 0, 1), STONE),
            (BlockPos::new(2, 0, 2), WATER_SOURCE),
        ],
        vec![(BlockPos::new(3, 64, 3), DIRT)],
    ] {
        let mut state = authority();
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        ctx.stage(RuleEffect::Environment(env(
            1,
            3,
            Weather::Clear,
            6000,
            66_000,
        )))
        .unwrap();
        let report = random_blocks::advance(&mut ctx, &[key]).unwrap();
        assert_eq!(report.examined, 0);
        assert_eq!(report.applied, 0);
    }

    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&[])).unwrap());
    ctx.stage(RuleEffect::Environment(env(
        1,
        3,
        Weather::Clear,
        6000,
        66_000,
    )))
    .unwrap();
    assert_eq!(
        random_blocks::advance(&mut ctx, &[key]).unwrap().examined,
        0
    );
    system_write(
        &mut ctx,
        Dimension::OVERWORLD,
        BlockPos::new(1, 64, 1),
        GRASS,
    );
    assert_eq!(
        random_blocks::advance(&mut ctx, &[key]).unwrap().examined,
        3
    );
    system_write(
        &mut ctx,
        Dimension::OVERWORLD,
        BlockPos::new(1, 64, 1),
        STONE,
    );
    assert_eq!(
        random_blocks::advance(&mut ctx, &[key]).unwrap().examined,
        0
    );

    let (tick, crown) = (0..512)
        .find_map(|t| {
            let p = sampled_pos(t, key, 8);
            (p.y() == 79).then_some((t, p))
        })
        .expect("must sample y=79 in section 8");
    let snow_pos = BlockPos::new(crown.x(), 80, crown.z());
    for canopy in [OAK_LOG, LEAVES] {
        let mut state = authority();
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                make_chunk(&[(crown, canopy), (snow_pos, SNOW_LAYER_1 + 1)]),
            )
            .unwrap(),
        );
        ctx.stage(RuleEffect::Environment(env(
            tick,
            1,
            Weather::Clear,
            6000,
            66_000,
        )))
        .unwrap();
        let report = random_blocks::advance(&mut ctx, &[key]).unwrap();
        assert_eq!(report.examined, 1);
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, snow_pos),
            Some(SNOW_LAYER_1)
        );
    }
}

#[test]
fn grass_spread_blocks_water_preserves_snow_and_sapling_uses_one_in_seven_chance() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let (tick, grass_pos, dirt_pos) = (0..512)
        .find_map(|t| {
            let p = sampled_pos(t, key, 8);
            if !(1..15).contains(&p.x()) || !(1..15).contains(&p.z()) || !(67..78).contains(&p.y())
            {
                return None;
            }
            let target = BlockPos::new(p.x() + 1, p.y() + 1, p.z());
            let mut state = authority();
            let mut ctx = TickContext::harness_full(&mut state);
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, make_chunk(&[(p, GRASS), (target, DIRT)])).unwrap(),
            );
            ctx.stage(RuleEffect::Environment(env(
                t,
                1,
                Weather::Clear,
                6000,
                66_000,
            )))
            .unwrap();
            random_blocks::advance(&mut ctx, &[key]).unwrap();
            (ctx.read().block(Dimension::OVERWORLD, target) == Some(GRASS))
                .then_some((t, p, target))
        })
        .expect("grass must spread uphill to dy=+1 dirt");
    let dirt_above = BlockPos::new(dirt_pos.x(), dirt_pos.y() + 1, dirt_pos.z());
    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk(&[
                (grass_pos, GRASS),
                (dirt_pos, DIRT),
                (dirt_above, WATER_FALLING),
            ]),
        )
        .unwrap(),
    );
    ctx.stage(RuleEffect::Environment(env(
        tick,
        1,
        Weather::Clear,
        6000,
        66_000,
    )))
    .unwrap();
    random_blocks::advance(&mut ctx, &[key]).unwrap();
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, dirt_pos), Some(DIRT));

    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            make_chunk(&[(grass_pos, GRASS), (dirt_pos, DIRT)]),
        )
        .unwrap(),
    );
    ctx.stage(RuleEffect::Environment(env(
        tick,
        1,
        Weather::Rain,
        6000,
        216_000,
    )))
    .unwrap();
    let report = random_blocks::advance(&mut ctx, &[key]).unwrap();
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, dirt_pos),
        Some(GRASS)
    );
    assert_eq!(
        ctx.read().block(
            Dimension::OVERWORLD,
            BlockPos::new(grass_pos.x(), grass_pos.y() + 1, grass_pos.z()),
        ),
        Some(SNOW_LAYER_1)
    );
    assert_eq!(report.applied, 2);

    let grew = (0..256u64).any(|t| {
        let p = sampled_pos(t, key, 8);
        if !(3..13).contains(&p.x()) || !(3..13).contains(&p.z()) {
            return false;
        }
        let below = BlockPos::new(p.x(), p.y() - 1, p.z());
        let mut state = authority();
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(key, 1, 1, make_chunk(&[(p, SAPLING), (below, DIRT)])).unwrap(),
        );
        ctx.stage(RuleEffect::Environment(env(
            t,
            1,
            Weather::Clear,
            6000,
            66_000,
        )))
        .unwrap();
        random_blocks::advance(&mut ctx, &[key]).unwrap();
        ctx.read().block(Dimension::OVERWORLD, p) == Some(OAK_LOG)
    });
    assert!(grew);
}

#[test]
fn dual_dimensions_isolate_support_and_random_tick_mutations() {
    let pos = BlockPos::new(4, 65, 4);
    let below = BlockPos::new(4, 64, 4);
    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        1,
        1,
        Weather::Clear,
        6000,
        66_000,
    )))
    .unwrap();
    for dim in [Dimension::OVERWORLD, Dimension::DEPTHS] {
        ctx.preload_block(obs(dim, below, FARMLAND_WET));
        ctx.preload_block(obs(dim, pos, WHEAT_FIRST));
    }
    system_write(&mut ctx, Dimension::DEPTHS, below, DIRT);
    let report = supports::run(&mut ctx, support_call()).unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(ctx.read().block(Dimension::DEPTHS, pos), Some(AIR));
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, pos),
        Some(WHEAT_FIRST)
    );
    assert_eq!(
        ctx.read().drops(obs(Dimension::DEPTHS, pos, AIR).key)[0]
            .stack
            .item,
        ITEM_WHEAT_SEEDS
    );
    assert!(
        ctx.read()
            .drops(obs(Dimension::OVERWORLD, pos, AIR).key)
            .is_empty()
    );

    let mut state = authority();
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env(
        1,
        1,
        Weather::Clear,
        6000,
        66_000,
    )))
    .unwrap();
    let g = BlockPos::new(2, 64, 2);
    let sg = BlockPos::new(2, 65, 2);
    let t = BlockPos::new(2, 66, 2);
    ctx.preload_block(obs(Dimension::DEPTHS, g, GRASS));
    ctx.preload_block(obs(Dimension::DEPTHS, sg, SHORT_GRASS));
    ctx.preload_block(obs(Dimension::DEPTHS, t, TORCH_STANDING));
    system_write(&mut ctx, Dimension::DEPTHS, g, AIR);
    assert_eq!(supports::run(&mut ctx, support_call()).unwrap().applied, 2);
    assert_eq!(ctx.read().block(Dimension::DEPTHS, sg), Some(AIR));
    assert_eq!(ctx.read().block(Dimension::DEPTHS, t), Some(AIR));
}

#[test]
fn support_overflow_from_changed_cells_persists_and_drains_next_tick() {
    let dim = Dimension::OVERWORLD;
    let key = ChunkKey {
        dimension: dim,
        pos: ChunkPos::new(0, 0),
    };

    let mut cells = Vec::new();
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                cells.push((BlockPos::new(x, y, z), STONE));
            }
        }
    }
    let torch_base = BlockPos::new(0, 20, 0);
    let torch_pos = BlockPos::new(0, 21, 0);
    let door_base = BlockPos::new(2, 20, 0);
    let door_lower = BlockPos::new(2, 21, 0);
    let door_upper = BlockPos::new(2, 22, 0);
    let crop_base = BlockPos::new(4, 20, 0);
    let crop_pos = BlockPos::new(4, 21, 0);
    cells.extend_from_slice(&[
        (torch_base, STONE),
        (torch_pos, TORCH_STANDING),
        (door_base, STONE),
        (door_lower, DOOR_LOWER_SOUTH_CLOSED),
        (door_upper, DOOR_UPPER),
        (crop_base, FARMLAND_WET),
        (crop_pos, WHEAT_MATURE),
    ]);

    let mut state = authority();
    {
        let mut ctx = TickContext::restage_full(&mut state);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&cells)).unwrap());
        ctx.stage(RuleEffect::Environment(env(1, 0, Weather::Clear, 6000, 0)))
            .unwrap();
        for y_range in [0..8, 8..16] {
            let mut writes = Vec::with_capacity(2048);
            for y in y_range {
                for z in 0..16 {
                    for x in 0..16 {
                        let old = ctx.read().observation(dim, BlockPos::new(x, y, z)).unwrap();
                        writes.push(BlockWrite::try_new(old, DIRT).unwrap());
                    }
                }
            }
            ctx.transaction()
                .try_system(SystemRule::Support, writes)
                .unwrap();
        }
        let tail_writes = vec![
            BlockWrite::try_new(ctx.read().observation(dim, torch_base).unwrap(), AIR).unwrap(),
            BlockWrite::try_new(ctx.read().observation(dim, door_base).unwrap(), AIR).unwrap(),
            BlockWrite::try_new(ctx.read().observation(dim, crop_base).unwrap(), DIRT).unwrap(),
        ];
        ctx.transaction()
            .try_system(SystemRule::Support, tail_writes)
            .unwrap();

        let report = supports::run(&mut ctx, support_call()).unwrap();
        assert_eq!(report.examined, 4096);
        assert_eq!(report.carried, 3);
        assert_eq!(ctx.read().block(dim, torch_pos), Some(TORCH_STANDING));
        assert_eq!(
            ctx.read().block(dim, door_lower),
            Some(DOOR_LOWER_SOUTH_CLOSED)
        );
        assert_eq!(ctx.read().block(dim, door_upper), Some(DOOR_UPPER));
        assert_eq!(ctx.read().block(dim, crop_pos), Some(WHEAT_MATURE));

        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    state.advance_tick_full().unwrap();
    let settled = state.settled_read().unwrap();
    assert_eq!(settled.block(dim, torch_pos), Some(AIR));
    assert_eq!(settled.block(dim, door_lower), Some(AIR));
    assert_eq!(settled.block(dim, door_upper), Some(AIR));
    assert_eq!(settled.block(dim, crop_pos), Some(AIR));
    let drops = settled.drops(key);
    assert_eq!(
        drops.iter().filter(|d| d.stack.item == ITEM_TORCH).count(),
        1
    );
    assert_eq!(
        drops.iter().filter(|d| d.stack.item == ITEM_DOOR).count(),
        1
    );
    assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT));
    assert!(drops.iter().any(|d| d.stack.item == ITEM_WHEAT_SEEDS));
}

#[test]
fn support_overflow_from_propagation_persists_and_drains_next_tick() {
    let dim = Dimension::OVERWORLD;
    let key = ChunkKey {
        dimension: dim,
        pos: ChunkPos::new(0, 0),
    };

    let mut prop_cells = Vec::new();
    let mut grass_positions = Vec::with_capacity(2050);
    for layer in 0..9 {
        let y = layer * 3;
        for z in 0..16 {
            for x in 0..16 {
                if grass_positions.len() == 2050 {
                    break;
                }
                let base = BlockPos::new(x, y, z);
                grass_positions.push(base);
                prop_cells.push((base, GRASS));
                prop_cells.push((BlockPos::new(x, y + 1, z), SHORT_GRASS));
            }
        }
    }
    let stacked_positions: Vec<BlockPos> = grass_positions[2046..]
        .iter()
        .map(|p| BlockPos::new(p.x(), p.y() + 2, p.z()))
        .collect();
    for &pos in &stacked_positions {
        prop_cells.push((pos, SHORT_GRASS));
    }

    let mut state = authority();
    {
        let mut ctx = TickContext::restage_full(&mut state);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, make_chunk(&prop_cells)).unwrap());
        ctx.stage(RuleEffect::Environment(env(1, 0, Weather::Clear, 6000, 0)))
            .unwrap();
        let writes: Vec<BlockWrite> = grass_positions
            .iter()
            .map(|&pos| {
                BlockWrite::try_new(ctx.read().observation(dim, pos).unwrap(), DIRT).unwrap()
            })
            .collect();
        ctx.transaction()
            .try_system(SystemRule::Support, writes)
            .unwrap();

        let report = supports::run(&mut ctx, support_call()).unwrap();
        assert_eq!(report.examined, 4096);
        assert_eq!(report.carried, 4);
        for &pos in &stacked_positions {
            assert_eq!(ctx.read().block(dim, pos), Some(SHORT_GRASS));
        }

        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    state.advance_tick_full().unwrap();
    let settled = state.settled_read().unwrap();
    for &pos in &stacked_positions {
        assert_eq!(settled.block(dim, pos), Some(AIR));
    }
}
