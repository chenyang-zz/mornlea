use super::mining_writes::mining_write;
use super::*;
use crate::contracts::{ServerLimits, SessionKey, TickBudget};
use crate::state::{AuthorityState, TickContext};
use domain::blocks::WHITE_WOOL;
use domain::items::{
    ITEM_BROKEN_IRON_SHOVEL, ITEM_BROKEN_SHEARS, ITEM_BROKEN_STONE_SHOVEL, ITEM_IRON_SHOVEL,
    ITEM_STONE_SHOVEL, ITEM_WHITE_WOOL,
};
use domain::{HeldActions, LookAngles, Movement, PlayerControlParts};

#[test]
fn held_mining_contract_missing_basis_and_release() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let context = TickContext::harness(&mut authority, TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let mut parts = PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    };
    let control = PlayerControl::new(parts);
    assert!(matches!(
        resolve_mine_checked(actor, &control, &context.read()),
        Err(MiningResolveFailure::Trusted(RuleReject::StaleObservation))
    ));
    assert!(matches!(
        resolve_mine(actor, &control, &context.read()),
        Err(RuleReject::StaleObservation)
    ));
    parts.actions.primary = false;
    assert!(matches!(
        resolve_mine_checked(actor, &PlayerControl::new(parts), &context.read()),
        Ok(None)
    ));
    assert!(context.events().is_empty());
}

#[test]
fn held_mining_contract_derived_write_keeps_wire_error_trusted() {
    let pos = BlockPos::new(0, 65, 0);
    let observed =
        BlockObservation::try_new(chunk_key(Dimension::OVERWORLD, pos), 1, 1, pos, 2).unwrap();
    assert_eq!(
        mining_write(observed, u16::MAX),
        Err(MiningResolveFailure::Trusted(RuleReject::Wire(
            RejectReason::InvalidBlock
        )))
    );
    assert_eq!(
        mining_write(observed, AIR),
        Ok(BlockWrite::try_new(observed, AIR).unwrap())
    );
}

fn mining_case(
    target_block: u16,
    held_item: u16,
    held_durability: u16,
) -> (Option<Vec<ItemStack>>, ItemStack) {
    mining_case_with_seed(7, target_block, held_item, held_durability)
}

fn resolve_mining_case(
    seed: i64,
    mode: domain::mining::MiningMode,
    target_block: u16,
    held_item: u16,
    held_durability: u16,
) -> (Result<Option<ResolvedMining>, RuleReject>, ItemStack) {
    use crate::core::contracts::{
        ActorBody, ActorRecord, EnvironmentState, RuleEffect, RuleTunables, TransportKind,
    };
    use domain::{MotionState, MotionStateParts, SurvivalState, SurvivalStateParts, Weather};
    use protocol::{LoginStart, admit_login};
    use storage::{PlayerLocation, PlayerSave};

    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        seed,
    )
    .unwrap();
    let mut bytes = [0u8; 16];
    bytes[0] = 1;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let player_id = domain::PlayerId::try_from_bytes(bytes).unwrap();
    let login = LoginStart::new(player_id, "Miner", 8).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = authority
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    let actor = ActorKey::Player(session);
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    context.set_mining_mode(session, mode);
    context
        .stage(RuleEffect::Environment(EnvironmentState {
            seed,
            next_tick: 0,
            world_time: 0,
            day_phase_offset: 0,
            season_offset: 0,
            weather: Weather::Clear,
            weather_remaining: 0,
            difficulty: 0,
            tunables: RuleTunables::source_defaults(),
        }))
        .unwrap();
    let pitch = (-0.5575_f32).atan2(2.0_f32);
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(bytes),
        revision: 1,
        display_name: "Miner".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 64.0, 0.5],
        },
        yaw: std::f32::consts::PI,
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
        armor: [ItemStack::EMPTY; 4],
    };
    let record = ActorRecord::try_new(
        actor,
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(std::f32::consts::PI, pitch).unwrap(),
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
        ActorBody::Player(save),
    )
    .unwrap();
    context.stage(RuleEffect::Actor(record)).unwrap();
    let mut inventory = InventoryRecord::empty();
    if held_item != ITEM_NONE {
        inventory.slots[0] = ItemStack {
            components: None,
            item: held_item,
            count: 1,
            durability: held_durability,
        };
    }
    let before_tool = inventory.slots[0].clone();
    context.preload_inventory(actor, inventory);
    let target = BlockPos::new(0, 65, 2);
    for (pos, block) in [
        (BlockPos::new(0, 65, 0), AIR),
        (BlockPos::new(0, 65, 1), AIR),
        (target, target_block),
    ] {
        context.preload_block(
            BlockObservation::try_new(chunk_key(Dimension::OVERWORLD, pos), 1, 1, pos, block)
                .unwrap(),
        );
    }
    let control = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(std::f32::consts::PI, pitch).unwrap(),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    (resolve_mine(actor, &control, &context.read()), before_tool)
}

fn mining_case_with_seed(
    seed: i64,
    target_block: u16,
    held_item: u16,
    held_durability: u16,
) -> (Option<Vec<ItemStack>>, ItemStack) {
    let (result, before_tool) = resolve_mining_case(
        seed,
        domain::mining::MiningMode::Survival,
        target_block,
        held_item,
        held_durability,
    );
    let resolved = result.expect("resolved mine").expect("completed mine");
    assert_eq!(resolved.txn.writes.len(), 1);
    assert_eq!(resolved.txn.writes[0].observed.pos, BlockPos::new(0, 65, 2));
    assert_eq!(resolved.txn.writes[0].replacement, AIR);
    let drops = resolved.txn.drops.map(|batch| batch.stacks);
    let after_tool = resolved
        .txn
        .inventory
        .map_or(before_tool, |patch| patch.after.slots[0].clone());
    (drops, after_tool)
}

#[test]
fn snow_and_wool_mining_drops_and_tool_breakage_follow_registry() {
    use domain::blocks::SNOW_LAYER_1;

    let drop_cases = [
        (SNOW_BLOCK, ITEM_NONE, 0, None, ItemStack::default()),
        (
            SNOW_BLOCK,
            ITEM_STONE_SHOVEL,
            131,
            Some(vec![ItemStack {
                components: None,
                item: ITEM_SNOW_BLOCK,
                count: 1,
                durability: 0,
            }]),
            ItemStack {
                components: None,
                item: ITEM_STONE_SHOVEL,
                count: 1,
                durability: 130,
            },
        ),
        (
            SNOW_BLOCK,
            ITEM_IRON_SHOVEL,
            250,
            Some(vec![ItemStack {
                components: None,
                item: ITEM_SNOW_BLOCK,
                count: 1,
                durability: 0,
            }]),
            ItemStack {
                components: None,
                item: ITEM_IRON_SHOVEL,
                count: 1,
                durability: 249,
            },
        ),
        (SNOW_LAYER_1, ITEM_NONE, 0, None, ItemStack::default()),
        (
            SNOW_LAYER_1,
            ITEM_STONE_SHOVEL,
            131,
            None,
            ItemStack {
                components: None,
                item: ITEM_STONE_SHOVEL,
                count: 1,
                durability: 130,
            },
        ),
        (
            WHITE_WOOL,
            ITEM_SHEARS,
            238,
            Some(vec![ItemStack {
                components: None,
                item: ITEM_WHITE_WOOL,
                count: 1,
                durability: 0,
            }]),
            ItemStack {
                components: None,
                item: ITEM_SHEARS,
                count: 1,
                durability: 237,
            },
        ),
    ];
    for (block, held, dur, expected_drops, expected_after) in drop_cases {
        let (drops, after) = mining_case(block, held, dur);
        assert_eq!(drops, expected_drops, "drops for block {block} held {held}");
        assert_eq!(
            after, expected_after,
            "tool after block {block} held {held}"
        );
    }

    let break_cases = [
        (SNOW_BLOCK, ITEM_STONE_SHOVEL, ITEM_BROKEN_STONE_SHOVEL),
        (SNOW_BLOCK, ITEM_IRON_SHOVEL, ITEM_BROKEN_IRON_SHOVEL),
        (WHITE_WOOL, ITEM_SHEARS, ITEM_BROKEN_SHEARS),
    ];
    for (block, tool, broken) in break_cases {
        let (_, after) = mining_case(block, tool, 1);
        assert_eq!(
            after,
            ItemStack {
                components: None,
                item: broken,
                count: 1,
                durability: 0,
            },
            "breakage for tool {tool} on block {block}"
        );
    }
}

#[test]
fn gravel_mining_drops_flint_at_ten_percent_and_gravel_otherwise() {
    let mut flint_count = 0usize;
    let mut gravel_count = 0usize;
    let total = 200usize;
    for seed in 0..total as i64 {
        let (drops, _) = mining_case_with_seed(seed, GRAVEL, ITEM_NONE, 0);
        let drops = drops.expect("gravel always drops one item");
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].count, 1);
        assert_eq!(drops[0].durability, 0);
        match drops[0].item {
            ITEM_FLINT => flint_count += 1,
            ITEM_GRAVEL => gravel_count += 1,
            other => panic!("unexpected gravel drop item {other}"),
        }
    }
    assert_eq!(flint_count + gravel_count, total);
    assert!(
        (8..=36).contains(&flint_count),
        "expected ~10% flint drops over {total} trials (~20), got {flint_count}"
    );
    assert_eq!(block_drop(GRAVEL).standard_item(), Some(ITEM_GRAVEL));
}

#[test]
fn creative_sword_veto_and_bedrock_break_contract() {
    use domain::blocks::{BEDROCK, STONE};
    use domain::items::{
        ITEM_BROKEN_WOODEN_SWORD, ITEM_DIAMOND_SWORD, ITEM_GOLDEN_SWORD, ITEM_IRON_PICKAXE,
        ITEM_IRON_SWORD, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
    };
    use domain::mining::MiningMode;

    for sword in [
        ITEM_WOODEN_SWORD,
        ITEM_STONE_SWORD,
        ITEM_IRON_SWORD,
        ITEM_GOLDEN_SWORD,
        ITEM_DIAMOND_SWORD,
    ] {
        assert_eq!(
            resolve_mining_case(7, MiningMode::Creative, STONE, sword, 10).0,
            Ok(None)
        );
        assert_eq!(
            resolve_mining_case(7, MiningMode::Creative, BEDROCK, sword, 10).0,
            Ok(None)
        );
    }

    assert_eq!(
        resolve_mining_case(7, MiningMode::Survival, BEDROCK, ITEM_IRON_PICKAXE, 250).0,
        Err(RuleReject::Wire(RejectReason::ProtectedBlock))
    );

    for (held, dur) in [
        (ITEM_NONE, 0),
        (ITEM_IRON_PICKAXE, 250),
        (ITEM_BROKEN_WOODEN_SWORD, 0),
    ] {
        let resolved = resolve_mining_case(7, MiningMode::Creative, BEDROCK, held, dur)
            .0
            .expect("creative bedrock resolve")
            .expect("creative bedrock break");
        assert_eq!(resolved.txn.writes.len(), 1);
        assert_eq!(resolved.txn.writes[0].observed.block, BEDROCK);
        assert_eq!(resolved.txn.writes[0].replacement, AIR);
        assert!(resolved.txn.drops.is_none());
        assert!(resolved.txn.inventory.is_none());
    }
}
