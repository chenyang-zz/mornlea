use domain::items::*;
use domain::{
    BlockPos, ChunkPos, CompanionId, Dimension, FiniteVec3, HeldActions, HotbarSlot, LookAngles,
    MotionState, MotionStateParts, Movement, PlayerControl, PlayerControlParts, PlayerId,
    RejectReason, SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    ChunkKey, EnvironmentState, InventoryRecord, MiningEntry, RuleCall, RuleEffect, RulePhase,
    RuleReject, RuleTunables, ServerLimits, SessionKey, TickBudget, TransportKind,
};
use server::core::mutation::resolve_companion_place;
use server::rules::mining as provider;
use server::state::{AuthorityState, TickContext};
use storage::{CompanionBody, ItemStack, PlayerLocation, PlayerSave};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

fn env() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 1000,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn obs(pos: BlockPos, block: u16) -> BlockObservation {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    BlockObservation::try_new(key, 1, 1, pos, block).unwrap()
}

fn stack(item: u16, count: u8, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count,
        durability,
        components: None,
    }
}

fn control(primary: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
        actions: HeldActions {
            primary,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn setup_player<'a>(
    ctx: &mut TickContext<'a>,
    session: SessionKey,
    on_ground: bool,
    inventory: InventoryRecord,
    cells: &[(BlockPos, u16)],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).unwrap(),
                on_ground,
            }),
            LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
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
                player_id: storage::PlayerId::from_bytes([session.get() as u8; 16]),
                revision: 1,
                display_name: "Miner".into(),
                current: PlayerLocation {
                    dimension: 0,
                    position: [0.5, 64.0, 0.5],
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
                respawn_position: [0.0, 0.0, 0.0],
                respawn_dimension: 0,
                armor: std::array::from_fn(|_| ItemStack::default()),
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    ctx.stage(RuleEffect::Runtime(ActorRuntime {
        drag: None,
        key: actor,
        controls: Some(control(true)),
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
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }))
    .unwrap();
    ctx.preload_inventory(actor, inventory);
    ctx.preload_block(obs(BlockPos::new(0, 65, 0), 0));
    for &(pos, block) in cells {
        ctx.preload_block(obs(pos, block));
    }
    actor
}

fn call(actor: ActorKey) -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(actor),
        command: None,
        internal: None,
    }
}

fn uuid(seed: u8) -> [u8; 16] {
    [seed, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]
}

fn admit(state: &mut AuthorityState, seed: u8) -> SessionKey {
    let start = LoginStart::new(PlayerId::try_from_bytes(uuid(seed)).unwrap(), "Miner", 8).unwrap();
    state
        .admit(
            admit_login(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()).unwrap(),
            TransportKind::Memory,
        )
        .unwrap()
}

#[test]
fn drops_wear_and_broken_tool_parity() {
    let target = BlockPos::new(0, 65, 1);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    for (block, held, ticks, expected_drop, expected_held, expected_delay) in [
        (
            4,
            ItemStack::default(),
            18,
            Some(ITEM_DIRT),
            ItemStack::default(),
            Some(5),
        ),
        (
            20,
            ItemStack::default(),
            9,
            None,
            ItemStack::default(),
            Some(5),
        ),
        (
            25,
            stack(ITEM_STONE_PICKAXE, 1, 20),
            20,
            None,
            stack(ITEM_STONE_PICKAXE, 1, 19),
            Some(5),
        ),
        (
            71,
            stack(ITEM_STONE_PICKAXE, 1, 20),
            1,
            Some(ITEM_TORCH),
            stack(ITEM_STONE_PICKAXE, 1, 20),
            None,
        ),
        (
            71,
            stack(ITEM_WOODEN_SWORD, 1, 2),
            1,
            Some(ITEM_TORCH),
            stack(ITEM_WOODEN_SWORD, 1, 2),
            None,
        ),
        (
            3,
            stack(ITEM_WOODEN_SWORD, 1, 2),
            15,
            Some(ITEM_DIRT),
            stack(ITEM_BROKEN_WOODEN_SWORD, 1, 0),
            Some(5),
        ),
        (
            2,
            ItemStack::default(),
            45,
            Some(ITEM_COBBLESTONE),
            ItemStack::default(),
            Some(5),
        ),
        (
            7,
            stack(ITEM_BROKEN_STONE_PICKAXE, 1, 0),
            301,
            None,
            stack(ITEM_BROKEN_STONE_PICKAXE, 1, 0),
            Some(5),
        ),
    ] {
        let mut state = authority();
        let session = admit(&mut state, block as u8 + 1);
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = held.clone();
        let actor = setup_player(&mut ctx, session, true, inv, &[(target, block)]);
        for _ in 0..ticks {
            provider::run(&mut ctx, call(actor)).unwrap();
        }
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(0),
            "block {block}"
        );
        let read = ctx.read();
        let drops = read.drops(key);
        assert_eq!(
            drops.first().map(|d| d.stack.item),
            expected_drop,
            "drop for {block}"
        );
        assert_eq!(
            ctx.read().inventory(actor).unwrap().slots[0],
            expected_held,
            "held for {block}"
        );
        assert_eq!(
            ctx.read().mining(actor).map(|p| p.state.clone()),
            expected_delay.map(|remaining| MiningEntry::Cooldown { remaining }),
            "delay for {block}"
        );
    }
}

#[test]
fn airborne_and_eye_water_slow_without_reset_and_slot_switch_resets() {
    let target = BlockPos::new(0, 65, 1);
    let mut state = authority();
    let session = admit(&mut state, 40);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_STONE_PICKAXE, 1, 100);
    inv.slots[1] = stack(ITEM_STONE_PICKAXE, 1, 100);
    let actor = setup_player(
        &mut ctx,
        session,
        true,
        inv.clone(),
        &[(target, 2), (BlockPos::new(0, 66, 0), 2)],
    );
    provider::run(&mut ctx, call(actor)).unwrap();
    let p1 = match &ctx.read().mining(actor).unwrap().state {
        MiningEntry::Active { progress, .. } => *progress,
        other => panic!("unexpected {other:?}"),
    };
    let mut a = ctx.read().actor(actor).unwrap().clone();
    a.motion = MotionState::new(MotionStateParts {
        position: a.motion.position(),
        velocity: a.motion.velocity(),
        on_ground: false,
    });
    ctx.stage(RuleEffect::Actor(a)).unwrap();
    ctx.preload_block(obs(BlockPos::new(0, 65, 0), 27));
    provider::run(&mut ctx, call(actor)).unwrap();
    let (p2, ticks2) = match &ctx.read().mining(actor).unwrap().state {
        MiningEntry::Active {
            progress, ticks, ..
        } => (*progress, *ticks),
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(ticks2, 2);
    let both = ((4.0_f32 * 0.2) / 5.0) / 1.5 / 30.0;
    assert_eq!(p2.to_bits(), (p1 + both).to_bits());

    let mut switched = inv;
    switched.selected = HotbarSlot::new(1).unwrap();
    ctx.preload_inventory(actor, switched);
    provider::run(&mut ctx, call(actor)).unwrap();
    assert!(matches!(
        ctx.read().mining(actor).unwrap().state,
        MiningEntry::Active { ticks: 1, .. }
    ));
}

#[test]
fn cooldown_counts_down_and_resets_on_release() {
    let target = BlockPos::new(0, 65, 1);
    let mut state = authority();
    let session = admit(&mut state, 41);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_STONE_PICKAXE, 1, 100);
    let actor = setup_player(&mut ctx, session, true, inv, &[(target, 2)]);
    for _ in 0..12 {
        provider::run(&mut ctx, call(actor)).unwrap();
    }
    assert!(matches!(
        ctx.read().mining(actor).map(|p| p.state.clone()),
        Some(MiningEntry::Cooldown { remaining: 5 })
    ));
    provider::run(&mut ctx, call(actor)).unwrap();
    assert!(matches!(
        ctx.read().mining(actor).map(|p| p.state.clone()),
        Some(MiningEntry::Cooldown { remaining: 4 })
    ));
    let mut rt = ctx.read().runtime(actor).unwrap().clone();
    rt.controls = Some(control(false));
    ctx.stage(RuleEffect::Runtime(rt)).unwrap();
    provider::run(&mut ctx, call(actor)).unwrap();
    assert_eq!(ctx.read().mining(actor), None);
}

#[test]
fn companion_still_places_grass_leaves_and_glass() {
    let target = BlockPos::new(1, 64, 0);
    for (block, item) in [(4, 3), (19, 22), (20, 23)] {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let id = CompanionId::try_from_bytes(uuid(9)).unwrap();
        let actor = ActorKey::Companion(id);
        ctx.stage(RuleEffect::Environment(env())).unwrap();
        ctx.stage(RuleEffect::Actor(
            ActorRecord::try_new(
                actor,
                ActorLifecycle::Active,
                Dimension::OVERWORLD,
                MotionState::new(MotionStateParts {
                    position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                    velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).unwrap(),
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
                ActorBody::Companion(CompanionBody {
                    id: storage::PlayerId::from_bytes(uuid(9)),
                    dimension: 0,
                    position: [0.5, 64.0, 0.5],
                    yaw: 0.0,
                    pitch: 0.0,
                    inventory: storage::Inventory::default(),
                }),
            )
            .unwrap(),
        ))
        .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = stack(item, 1, 0);
        ctx.preload_inventory(actor, inv);
        ctx.preload_block(obs(target, 0));
        let resolved = resolve_companion_place(id, target, block, &ctx.read()).unwrap();
        ctx.transaction().try_place(resolved).unwrap();
        assert_eq!(ctx.read().block(Dimension::OVERWORLD, target), Some(block));
    }
}

#[test]
fn companion_placement_rejects_body_overlap_and_non_plan_blocks() {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    let id = CompanionId::try_from_bytes(uuid(10)).unwrap();
    let actor = ActorKey::Companion(id);
    ctx.stage(RuleEffect::Environment(env())).unwrap();
    ctx.stage(RuleEffect::Actor(
        ActorRecord::try_new(
            actor,
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).unwrap(),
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
            ActorBody::Companion(CompanionBody {
                id: storage::PlayerId::from_bytes(uuid(10)),
                dimension: 0,
                position: [0.5, 64.0, 0.5],
                yaw: 0.0,
                pitch: 0.0,
                inventory: storage::Inventory::default(),
            }),
        )
        .unwrap(),
    ))
    .unwrap();
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(domain::items::ITEM_DIRT, 1, 0);
    inv.slots[1] = stack(domain::items::ITEM_DOOR, 1, 0);
    inv.slots[2] = stack(domain::items::ITEM_BED, 1, 0);
    inv.slots[3] = stack(domain::items::ITEM_SAPLING, 1, 0);
    ctx.preload_inventory(actor, inv);

    let feet_cell = BlockPos::new(0, 64, 0);
    let head_cell = BlockPos::new(0, 65, 0);
    let clear_cell = BlockPos::new(1, 64, 0);
    ctx.preload_block(obs(feet_cell, 0));
    ctx.preload_block(obs(head_cell, 0));
    ctx.preload_block(obs(clear_cell, 0));

    for overlapping in [feet_cell, head_cell] {
        assert_eq!(
            resolve_companion_place(id, overlapping, domain::blocks::DIRT, &ctx.read()),
            Err(RuleReject::Wire(RejectReason::Occupied))
        );
    }
    for non_plan in [
        domain::blocks::DOOR_LOWER_SOUTH_CLOSED,
        domain::blocks::BED_FOOT_SOUTH,
        domain::blocks::SAPLING,
    ] {
        assert_eq!(
            resolve_companion_place(id, clear_cell, non_plan, &ctx.read()),
            Err(RuleReject::Wire(RejectReason::InvalidBlock))
        );
    }
}

#[test]
fn deepslate_and_full_ore_tier_harvest_gating_and_multi_drop_yields() {
    use domain::blocks::{
        COBBLED_DEEPSLATE, COPPER_ORE, DEEPSLATE, DEEPSLATE_COAL_ORE, DEEPSLATE_COPPER_ORE,
        DEEPSLATE_DIAMOND_ORE, DEEPSLATE_GOLD_ORE, DEEPSLATE_IRON_ORE, DEEPSLATE_LAPIS_ORE,
        DEEPSLATE_REDSTONE_ORE, DIAMOND_ORE, GOLD_ORE, LAPIS_ORE, REDSTONE_ORE,
    };

    let target = BlockPos::new(0, 65, 1);
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let cases = [
        (DEEPSLATE, ItemStack::default(), None, 0u8..=0u8),
        (
            DEEPSLATE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_COBBLED_DEEPSLATE),
            1..=1,
        ),
        (
            COBBLED_DEEPSLATE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_COBBLED_DEEPSLATE),
            1..=1,
        ),
        (
            COPPER_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_RAW_COPPER),
            2..=5,
        ),
        (
            DEEPSLATE_COPPER_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_RAW_COPPER),
            2..=5,
        ),
        (
            LAPIS_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_LAPIS_LAZULI),
            4..=9,
        ),
        (
            DEEPSLATE_LAPIS_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_LAPIS_LAZULI),
            4..=9,
        ),
        (
            DEEPSLATE_COAL_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_COAL),
            1..=1,
        ),
        (
            DEEPSLATE_IRON_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            Some(ITEM_RAW_IRON),
            1..=1,
        ),
        (GOLD_ORE, stack(ITEM_STONE_PICKAXE, 1, 100), None, 0..=0),
        (REDSTONE_ORE, stack(ITEM_STONE_PICKAXE, 1, 100), None, 0..=0),
        (DIAMOND_ORE, stack(ITEM_STONE_PICKAXE, 1, 100), None, 0..=0),
        (
            DEEPSLATE_GOLD_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            None,
            0..=0,
        ),
        (
            DEEPSLATE_REDSTONE_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            None,
            0..=0,
        ),
        (
            DEEPSLATE_DIAMOND_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            None,
            0..=0,
        ),
        (
            GOLD_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_RAW_GOLD),
            1..=1,
        ),
        (
            DEEPSLATE_GOLD_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_RAW_GOLD),
            1..=1,
        ),
        (
            REDSTONE_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_REDSTONE),
            4..=5,
        ),
        (
            DEEPSLATE_REDSTONE_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_REDSTONE),
            4..=5,
        ),
        (
            DIAMOND_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_DIAMOND),
            1..=1,
        ),
        (
            DEEPSLATE_DIAMOND_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            Some(ITEM_DIAMOND),
            1..=1,
        ),
    ];

    for (idx, (block, held, expected_drop, count_range)) in cases.into_iter().enumerate() {
        let mut state = authority();
        let session = admit(&mut state, (idx as u8) + 60);
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = held.clone();
        let actor = setup_player(&mut ctx, session, true, inv, &[(target, block)]);
        for _ in 0..500 {
            provider::run(&mut ctx, call(actor)).unwrap();
            if ctx.read().block(Dimension::OVERWORLD, target) == Some(0) {
                break;
            }
        }
        assert_eq!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(0),
            "block {block} held {}",
            held.item
        );
        let read = ctx.read();
        let drops = read.drops(key);
        assert_eq!(
            drops.first().map(|d| d.stack.item),
            expected_drop,
            "drop item mismatch for block {block} held {}",
            held.item
        );
        if let Some(drop) = drops.first() {
            assert!(
                count_range.contains(&drop.stack.count),
                "drop count {} outside {count_range:?} for block {block}",
                drop.stack.count
            );
        }
    }

    for (block, held, expected_item, min_count, max_count) in [
        (
            COPPER_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            ITEM_RAW_COPPER,
            2u8,
            5u8,
        ),
        (
            DEEPSLATE_REDSTONE_ORE,
            stack(ITEM_IRON_PICKAXE, 1, 200),
            ITEM_REDSTONE,
            4,
            5,
        ),
        (
            DEEPSLATE_LAPIS_ORE,
            stack(ITEM_STONE_PICKAXE, 1, 100),
            ITEM_LAPIS_LAZULI,
            4,
            9,
        ),
    ] {
        let mut counts = std::collections::BTreeSet::new();
        for sample in 0..24u64 {
            let mut state = authority();
            let session = admit(&mut state, (sample as u8) + 120);
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            let mut inv = InventoryRecord::empty();
            inv.slots[0] = held.clone();
            let actor = setup_player(&mut ctx, session, true, inv, &[(target, block)]);
            let mut e = env();
            e.seed = 100 + sample as i64;
            e.next_tick = sample * 13 + 1;
            ctx.stage(RuleEffect::Environment(e)).unwrap();
            for _ in 0..200 {
                provider::run(&mut ctx, call(actor)).unwrap();
                if ctx.read().block(Dimension::OVERWORLD, target) == Some(0) {
                    break;
                }
            }
            let read = ctx.read();
            let drop = read.drops(key).first().expect("expected ore drop");
            assert_eq!(drop.stack.item, expected_item);
            assert!(
                (min_count..=max_count).contains(&drop.stack.count),
                "count {} outside {min_count}..={max_count} for block {block}",
                drop.stack.count
            );
            counts.insert(drop.stack.count);
        }
        assert!(
            counts.len() >= 2,
            "multi-drop ore {block} should vary across seeds/ticks, got {counts:?}"
        );
    }
}
