use std::collections::BTreeMap;

use domain::blocks::{
    AIR, BED_FOOT_SOUTH, BEDROCK, DIRT, DOOR_LOWER_SOUTH_CLOSED, FARMLAND_DRY, GLASS, GRASS,
    LEAVES, SAPLING, SHORT_GRASS, STONE, TORCH_STANDING, WATER_SOURCE, WHEAT_FIRST,
};
use domain::items::{
    ITEM_BED, ITEM_DIRT, ITEM_DOOR, ITEM_GLASS, ITEM_IRON_HOE, ITEM_LEAVES, ITEM_SAPLING,
    ITEM_STONE, ITEM_TORCH,
};
use domain::{
    BlockPos, ChunkPos, CommandText, CompanionId, Dimension, FiniteVec3, LookAngles, MotionState,
    MotionStateParts, PlayerId, RejectReason, SurvivalState, SurvivalStateParts, Weather,
};
use server::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, AgentPlan, BlockObservation, ChunkKey,
    CurrentWorld, EnvironmentState, InventoryRecord, PlanBlock, PlanStep, PlanningSnapshot,
    PlanningSnapshotParts, RuleEffect, RuleReject, RuleTunables, ServerLimits, SnapshotBlock,
    SnapshotChunkRevision, SnapshotCompanion, SnapshotIssuer, SnapshotTaskStatusText,
    SnapshotTerrain, TickBudget,
};
use server::core::companion_runner::plan_block_id;
use server::core::mutation::{resolve_companion_mine, resolve_companion_place};
use server::core::plan_validation::{PlanCheckFailure, validate_plan_against_snapshots};
use server::core::state::{AuthorityState, TickContext};
use storage::{CompanionBody, ItemStack};

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn companion_id(tag: u8) -> CompanionId {
    CompanionId::try_from_bytes(uuid(tag)).expect("companion id")
}

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority")
}

fn env() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 1_000,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn obs(pos: BlockPos, block: u16) -> BlockObservation {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    BlockObservation::try_new(key, 1, 1, pos, block).expect("observation")
}

fn companion_actor(id: CompanionId, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Companion(id),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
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
        ActorBody::Companion(CompanionBody {
            id: storage::PlayerId::from_bytes(id.bytes()),
            dimension: 0,
            position,
            yaw: 0.0,
            pitch: 0.0,
            inventory: storage::Inventory::default(),
        }),
    )
    .expect("companion actor")
}

fn inventory_with(item: u16, count: u8, durability: u16) -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item,
        count,
        durability,
        components: None,
    };
    inv
}

fn snapshot_with_cell(
    companion: CompanionId,
    target: BlockPos,
    block: u16,
) -> (PlanningSnapshot, CurrentWorld) {
    let origin = BlockPos::new(target.x() - 16, target.y() - 8, target.z() - 16);
    let ready_columns = vec![0xFFu8; (33 * 33usize).div_ceil(8)];
    let heights = vec![target.y() as i16; 33 * 33];
    let mut blocks = vec![AIR; 33 * 17 * 33];
    let dx = (target.x() - origin.x()) as usize;
    let dy = (target.y() - origin.y()) as usize;
    let dz = (target.z() - origin.z()) as usize;
    blocks[(dx * 17 + dy) * 33 + dz] = block;
    let chunk_pos = ChunkPos::new(target.x() >> 4, target.z() >> 4);
    let terrain =
        SnapshotTerrain::try_new(origin, [33, 17, 33], ready_columns, heights, blocks).unwrap();
    let frozen = PlanningSnapshot::try_new(PlanningSnapshotParts {
        source_tick: 1,
        world_time_ticks: 1_000,
        instruction: CommandText::try_from_canonical("挖方块".to_owned()).unwrap(),
        issuer: SnapshotIssuer {
            player_id: PlayerId::try_from_bytes(uuid(1)).unwrap(),
            position: FiniteVec3::try_new([0.5, target.y() as f32, 0.5]).unwrap(),
            look: LookAngles::try_new(0.0, 0.0).unwrap(),
            look_hit: None,
        },
        companion: SnapshotCompanion {
            companion_id: companion,
            position: FiniteVec3::try_new([
                target.x() as f32 - 1.5,
                target.y() as f32,
                target.z() as f32 + 0.5,
            ])
            .unwrap(),
            look: LookAngles::try_new(0.0, 0.0).unwrap(),
            task_status: SnapshotTaskStatusText::planning(),
            inventory: std::array::from_fn(|_| ItemStack::default()),
        },
        online_players: Vec::new(),
        chunk_revisions: vec![SnapshotChunkRevision {
            pos: chunk_pos,
            revision: 1,
        }],
        exposed_blocks: vec![SnapshotBlock {
            position: target,
            block_id: block,
        }],
        terrain,
    })
    .unwrap();
    let current = CurrentWorld {
        tick: 1,
        blocks: BTreeMap::from([(target, block)]),
        chunk_revisions: BTreeMap::from([(chunk_pos, 1)]),
        inventory: std::array::from_fn(|_| ItemStack::default()),
        online_players: BTreeMap::new(),
    };
    (frozen, current)
}

#[test]
fn closed_plan_block_registry_round_trips_and_rejects_non_plan_blocks() {
    assert_eq!(PlanBlock::ALL.len(), 23);
    for window in PlanBlock::ALL.windows(2) {
        assert!(
            window[0].name < window[1].name,
            "PlanBlock::ALL must remain sorted alphabetically"
        );
    }

    let id = companion_id(5);
    let actor = ActorKey::Companion(id);
    let target = BlockPos::new(2, 64, 0);

    for spec in PlanBlock::ALL {
        assert_eq!(PlanBlock::from_name(spec.name), Some(spec.block));
        assert_eq!(PlanBlock::from_block_id(spec.block_id), Some(spec.block));
        assert_eq!(plan_block_id(spec.block), spec.block_id);
        assert_eq!(spec.block.block_id(), spec.block_id);
        assert_eq!(spec.block.item_id(), spec.item_id);

        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env())).unwrap();
        ctx.stage(RuleEffect::Actor(companion_actor(id, [0.5, 64.0, 0.5])))
            .unwrap();
        ctx.preload_inventory(actor, inventory_with(spec.item_id, 1, 0));
        ctx.preload_block(obs(target, AIR));

        let resolved = resolve_companion_place(id, target, spec.block_id, &ctx.read())
            .expect("every PlanBlock places cleanly");
        ctx.transaction().try_place(resolved).unwrap();
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(spec.block_id)
        );
    }

    for (block, item) in [
        (DOOR_LOWER_SOUTH_CLOSED, ITEM_DOOR),
        (BED_FOOT_SOUTH, ITEM_BED),
        (SAPLING, ITEM_SAPLING),
        (TORCH_STANDING, ITEM_TORCH),
        (WHEAT_FIRST, ITEM_DIRT),
        (FARMLAND_DRY, ITEM_DIRT),
        (WATER_SOURCE, ITEM_DIRT),
    ] {
        assert_eq!(PlanBlock::from_block_id(block), None);
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env())).unwrap();
        ctx.stage(RuleEffect::Actor(companion_actor(id, [0.5, 64.0, 0.5])))
            .unwrap();
        ctx.preload_inventory(actor, inventory_with(item, 1, 0));
        ctx.preload_block(obs(target, AIR));

        let err = resolve_companion_place(id, target, block, &ctx.read()).unwrap_err();
        assert_eq!(err, RuleReject::Wire(RejectReason::InvalidBlock));
        assert_eq!(ctx.read().block(Dimension::OVERWORLD, target), Some(AIR));
        assert_eq!(ctx.read().inventory(actor).unwrap().slots[0].count, 1);
    }
}

#[test]
fn companion_placement_refuses_body_overlap_and_allows_tangent() {
    let id = companion_id(6);
    let actor = ActorKey::Companion(id);

    for (position, target) in [
        ([0.5, 64.0, 0.5], BlockPos::new(0, 64, 0)),
        ([0.5, 64.0, 0.5], BlockPos::new(0, 65, 0)),
        ([0.75, 64.0, 0.5], BlockPos::new(1, 64, 0)),
    ] {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Environment(env())).unwrap();
        ctx.stage(RuleEffect::Actor(companion_actor(id, position)))
            .unwrap();
        ctx.preload_inventory(actor, inventory_with(ITEM_STONE, 2, 0));
        ctx.preload_block(obs(target, AIR));

        let err = resolve_companion_place(id, target, STONE, &ctx.read()).unwrap_err();
        assert_eq!(err, RuleReject::Wire(RejectReason::Occupied));
        assert_eq!(ctx.read().inventory(actor).unwrap().slots[0].count, 2);
    }

    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.stage(RuleEffect::Actor(companion_actor(id, [0.7, 64.0, 0.5])))
        .unwrap();
    let tangent = BlockPos::new(1, 64, 0);
    ctx.preload_inventory(actor, inventory_with(ITEM_DIRT, 1, 0));
    ctx.preload_block(obs(tangent, AIR));
    let resolved = resolve_companion_place(id, tangent, DIRT, &ctx.read())
        .expect("exact horizontal tangent is allowed");
    ctx.transaction().try_place(resolved).unwrap();
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, tangent), Some(DIRT));
}

#[test]
fn plan_validation_rejects_silk_touch_only_blocks_while_runtime_mining_breaks_leaves_cleanly() {
    let id = companion_id(7);
    let target = BlockPos::new(10, 64, 10);

    for rejected in [
        LEAVES,
        GLASS,
        BEDROCK,
        WATER_SOURCE,
        FARMLAND_DRY,
        WHEAT_FIRST,
        TORCH_STANDING,
        SHORT_GRASS,
    ] {
        let (frozen, current) = snapshot_with_cell(id, target, rejected);
        let plan = AgentPlan::try_new(
            "采矿".to_owned(),
            vec![PlanStep::Mine {
                x: target.x(),
                y: target.y(),
                z: target.z(),
            }],
        )
        .unwrap();
        assert_eq!(
            validate_plan_against_snapshots(&frozen, &plan, Some(&current)),
            Err(PlanCheckFailure::InvalidPlan),
            "planner must reject block {rejected}"
        );
    }

    for accepted in [STONE, DIRT, GRASS] {
        let (frozen, current) = snapshot_with_cell(id, target, accepted);
        let plan = AgentPlan::try_new(
            "采矿".to_owned(),
            vec![PlanStep::Mine {
                x: target.x(),
                y: target.y(),
                z: target.z(),
            }],
        )
        .unwrap();
        assert_eq!(
            validate_plan_against_snapshots(&frozen, &plan, Some(&current)),
            Ok(()),
            "planner must accept single-drop block {accepted}"
        );
    }

    for (block, suppressed_item) in [(LEAVES, ITEM_LEAVES), (GLASS, ITEM_GLASS)] {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let actor = ActorKey::Companion(id);
        let mine_target = BlockPos::new(2, 65, 0);
        ctx.stage(RuleEffect::Environment(env())).unwrap();
        ctx.stage(RuleEffect::Actor(companion_actor(id, [0.5, 64.0, 0.5])))
            .unwrap();
        ctx.preload_inventory(actor, inventory_with(ITEM_IRON_HOE, 1, 250));
        for x in 0..=2 {
            for y in 64..=66 {
                ctx.preload_block(obs(BlockPos::new(x, y, 0), AIR));
            }
        }
        ctx.preload_block(obs(mine_target, block));

        let resolved = resolve_companion_mine(id, mine_target, &ctx.read())
            .expect("direct companion mine accepts leaves/glass");
        ctx.transaction().try_mine(resolved).unwrap();
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, mine_target),
            Some(AIR)
        );
        let inv = ctx.read().inventory(actor).unwrap();
        assert!(
            inv.slots.iter().all(|slot| slot.item != suppressed_item),
            "non-silk-touch block {block} credits no item"
        );
    }
}

#[test]
fn companion_mining_applies_multi_drop_ore_yields_and_capacity_preflight() {
    use domain::blocks::{
        COPPER_ORE, DEEPSLATE_COPPER_ORE, DEEPSLATE_LAPIS_ORE, DEEPSLATE_REDSTONE_ORE, LAPIS_ORE,
        REDSTONE_ORE,
    };
    use domain::items::{
        ITEM_IRON_PICKAXE, ITEM_LAPIS_LAZULI, ITEM_RAW_COPPER, ITEM_REDSTONE, ITEM_STONE,
        ITEM_STONE_PICKAXE,
    };

    let id = CompanionId::try_from_bytes(uuid(12)).unwrap();
    let actor = ActorKey::Companion(id);
    let target = BlockPos::new(2, 65, 0);

    for (block, tool, tool_dur, expected_item, min_count, max_count) in [
        (
            COPPER_ORE,
            ITEM_STONE_PICKAXE,
            131,
            ITEM_RAW_COPPER,
            2u8,
            5u8,
        ),
        (
            DEEPSLATE_COPPER_ORE,
            ITEM_STONE_PICKAXE,
            131,
            ITEM_RAW_COPPER,
            2,
            5,
        ),
        (REDSTONE_ORE, ITEM_IRON_PICKAXE, 250, ITEM_REDSTONE, 4, 5),
        (
            DEEPSLATE_REDSTONE_ORE,
            ITEM_IRON_PICKAXE,
            250,
            ITEM_REDSTONE,
            4,
            5,
        ),
        (LAPIS_ORE, ITEM_STONE_PICKAXE, 131, ITEM_LAPIS_LAZULI, 4, 9),
        (
            DEEPSLATE_LAPIS_ORE,
            ITEM_STONE_PICKAXE,
            131,
            ITEM_LAPIS_LAZULI,
            4,
            9,
        ),
    ] {
        let mut counts = std::collections::BTreeSet::new();
        for sample in 0..24u64 {
            let mut state = authority();
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            let mut e = env();
            e.seed = 200 + sample as i64;
            e.next_tick = sample * 17 + 1;
            ctx.stage(RuleEffect::Environment(e)).unwrap();
            ctx.stage(RuleEffect::Actor(companion_actor(id, [0.5, 64.0, 0.5])))
                .unwrap();
            ctx.preload_inventory(actor, inventory_with(tool, 1, tool_dur));
            for x in 0..=2 {
                for y in 64..=66 {
                    ctx.preload_block(obs(BlockPos::new(x, y, 0), AIR));
                }
            }
            ctx.preload_block(obs(target, block));

            let resolved = resolve_companion_mine(id, target, &ctx.read())
                .unwrap_or_else(|err| panic!("companion mine block {block} failed: {err:?}"));
            ctx.transaction().try_mine(resolved).unwrap();
            let inv = ctx.read().inventory(actor).unwrap();
            let total: u8 = inv
                .slots
                .iter()
                .filter(|slot| slot.item == expected_item)
                .map(|slot| slot.count)
                .sum();
            assert!(
                (min_count..=max_count).contains(&total),
                "companion yield {total} outside {min_count}..={max_count} for block {block}"
            );
            counts.insert(total);
        }
        assert!(
            counts.len() >= 2,
            "companion ore yield for block {block} should vary across seeds/ticks, got {counts:?}"
        );
    }

    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.stage(RuleEffect::Actor(companion_actor(id, [0.5, 64.0, 0.5])))
        .unwrap();
    let mut almost_full = InventoryRecord::empty();
    almost_full.slots = std::array::from_fn(|_| storage::ItemStack {
        item: ITEM_STONE,
        count: 64,
        durability: 0,
        components: None,
    });
    almost_full.slots[0] = storage::ItemStack {
        item: ITEM_STONE_PICKAXE,
        count: 1,
        durability: 131,
        components: None,
    };
    almost_full.slots[1] = storage::ItemStack {
        item: ITEM_RAW_COPPER,
        count: 63,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(actor, almost_full);
    for x in 0..=2 {
        for y in 64..=66 {
            ctx.preload_block(obs(BlockPos::new(x, y, 0), AIR));
        }
    }
    ctx.preload_block(obs(target, COPPER_ORE));
    assert_eq!(
        resolve_companion_mine(id, target, &ctx.read()),
        Err(RuleReject::Wire(RejectReason::HotbarFull)),
        "only 1 slot space remains, so copper's 2..=5 yield must fail capacity preflight"
    );
    assert_eq!(
        ctx.read().block(Dimension::OVERWORLD, target),
        Some(COPPER_ORE),
        "failed capacity preflight must leave the ore block untouched"
    );
}
