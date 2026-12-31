use super::*;
use crate::core::contracts::{
    ActorRecord, ActorRuntime, EnvironmentState, HostileAux, HostileMeleeAttack, InventoryRecord,
    RuleTunables, ServerLimits, TickBudget,
};
use crate::core::state::AuthorityState;
use domain::{HostileId, LookAngles, Weather};
use storage::{HostileMob, Inventory, PlayerLocation, PlayerSave};

fn unit_authority() -> AuthorityState {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority");
    state.advance_tick(TickBudget::full()).expect("advance");
    state
}

fn unit_motion(position: [f32; 3]) -> MotionState {
    MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new(position).expect("position"),
        velocity: FiniteVec3::try_new([0.0; 3]).expect("velocity"),
        on_ground: true,
    })
}

fn unit_survival(health: u8) -> SurvivalState {
    SurvivalState::try_new(SurvivalStateParts {
        health,
        oxygen: 300,
        hunger: 20,
        saturation_zero: false,
        armor_points: 0,
        attack_ticker: 32,
        freeze_ticks: 0,
    })
    .expect("survival")
}

fn unit_hostile(id: u64, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Hostile(HostileId::try_new(id).expect("hostile id")),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        unit_motion(position),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        unit_survival(20),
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
            player_id: storage::PlayerId::from_bytes([0; 16]),
            next_repath_ticks: 0,
            no_action_ticks: 0,
            kind: WALKER_KIND,
        }),
    )
    .expect("hostile actor")
}

fn unit_player(key: SessionKey, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(key),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        unit_motion(position),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        unit_survival(20),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes([1; 16]),
            revision: 1,
            display_name: "Melee".into(),
            current: PlayerLocation {
                dimension: 0,
                position,
            },
            yaw: 0.0,
            pitch: 0.0,
            safe: None,
            inventory: Inventory::default(),
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: [ItemStack::EMPTY; 4],
        }),
    )
    .expect("player actor")
}

fn unit_runtime(key: ActorKey, aux: ActorAux) -> ActorRuntime {
    ActorRuntime {
        item_cooldowns: domain::ItemCooldowns::default(),
        drag: None,
        key,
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
        aux,
    }
}

fn unit_environment(ctx: &mut TickContext<'_>) {
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }))
    .expect("environment");
}

#[test]
fn reach_and_parallel_box() {
    assert_eq!(
        aabb_distance([0.5, 2.62, 0.5], [0.0, 0.0, -1.0], [0.5, 1.0, -2.8]),
        Some(3.0)
    );
    assert_eq!(
        aabb_distance([0.5, 2.62, 0.5], [0.0, 0.0, -1.0], [1.5, 1.0, -2.8]),
        None
    );
}

#[test]
fn entity_specific_hitboxes_match_mob_profiles() {
    use crate::rules::hostile_outcomes::freeze::aabb_distance_with_size;
    use crate::rules::mobs::{BONE_THROWER_PROFILE, COW_PROFILE, NIGHTWALKER_PROFILE};

    assert!(
        aabb_distance_with_size(
            [0.40, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -2.0],
            COW_PROFILE.width * 0.5,
            COW_PROFILE.height,
        )
        .is_some()
    );
    assert!(
        aabb_distance_with_size(
            [0.0, 1.6, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -2.0],
            COW_PROFILE.width * 0.5,
            COW_PROFILE.height,
        )
        .is_none()
    );

    assert!(
        aabb_distance_with_size(
            [0.0, 1.90, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -2.0],
            NIGHTWALKER_PROFILE.width * 0.5,
            NIGHTWALKER_PROFILE.height,
        )
        .is_some()
    );
    assert!(
        aabb_distance_with_size(
            [0.0, 1.97, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -2.0],
            BONE_THROWER_PROFILE.width * 0.5,
            BONE_THROWER_PROFILE.height,
        )
        .is_some()
    );
    assert!(
        aabb_distance_with_size(
            [0.0, 1.97, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -2.0],
            NIGHTWALKER_PROFILE.width * 0.5,
            NIGHTWALKER_PROFILE.height,
        )
        .is_none()
    );
}

#[test]
fn actor_ceiling_one_refuses_two_actors() {
    let mut state = unit_authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    unit_environment(&mut ctx);
    let attacker = HostileId::try_new(7).expect("hostile id");
    let victim = SessionKey::from_raw(9).expect("session");
    ctx.stage(RuleEffect::Actor(unit_hostile(7, [0.5, 1.0, 0.5])))
        .expect("hostile");
    ctx.stage(RuleEffect::Runtime(unit_runtime(
        ActorKey::Hostile(attacker),
        ActorAux::Hostile(HostileAux::restored(0, 0)),
    )))
    .expect("hostile runtime");
    ctx.stage(RuleEffect::Actor(unit_player(victim, [1.5, 1.0, 0.5])))
        .expect("player");
    ctx.stage(RuleEffect::Runtime(unit_runtime(
        ActorKey::Player(victim),
        ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    )))
    .expect("player runtime");
    ctx.preload_inventory(ActorKey::Player(victim), InventoryRecord::empty());
    let batch = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    let before_attack = ctx
        .read()
        .actor(ActorKey::Hostile(attacker))
        .expect("hostile")
        .clone();
    let before_runtime = ctx
        .read()
        .runtime(ActorKey::Player(victim))
        .expect("runtime")
        .clone();
    let Err(error) = freeze_with_limits(&ctx, &batch, 1, MAX_INTENTS) else {
        panic!("actor ceiling must refuse");
    };
    assert_eq!(
        error,
        ServerError::Capacity {
            resource: Resource::RuleEffects,
            limit: 1,
            observed: 2,
        }
    );
    assert_eq!(
        ctx.read()
            .actor(ActorKey::Hostile(attacker))
            .expect("hostile"),
        &before_attack
    );
    assert_eq!(
        ctx.read()
            .runtime(ActorKey::Player(victim))
            .expect("runtime"),
        &before_runtime
    );
    assert!(ctx.events().is_empty());
    assert!(!ctx.mining_suppressed(ActorKey::Player(victim)));
}

#[test]
fn bone_thrower_rolls_and_batch_follow_horizon_ranges() {
    let mut saw_empty = false;
    let mut saw_bones = [false; 3];
    let mut saw_arrows = [false; 3];
    let mut bow_hits = 0usize;
    const SAMPLES: u64 = 2000;
    for id in 1..=SAMPLES {
        let (bones, arrows, bow) = bone_thrower_rolls(42, 4000, id);
        assert!(bones <= 2);
        assert!(arrows <= 2);
        saw_bones[usize::from(bones)] = true;
        saw_arrows[usize::from(arrows)] = true;
        if bow {
            bow_hits += 1;
        }
        let batch = hostile_loot_batch(1, 42, 4000, id, false);
        assert_eq!(batch, hostile_loot_batch(1, 42, 4000, id, true));
        if bones == 0 && arrows == 0 && !bow {
            saw_empty = true;
            assert!(batch.is_empty());
        } else {
            let mut expected = Vec::new();
            if bones > 0 {
                expected.push(ItemStack {
                    components: None,
                    item: ITEM_BONE,
                    count: bones,
                    durability: 0,
                });
            }
            if arrows > 0 {
                expected.push(ItemStack {
                    components: None,
                    item: ITEM_ARROW,
                    count: arrows,
                    durability: 0,
                });
            }
            if bow {
                expected.push(ItemStack {
                    components: None,
                    item: ITEM_BOW,
                    count: 1,
                    durability: domain::durability_max(ITEM_BOW).expect("bow durability"),
                });
            }
            assert_eq!(batch, expected);
        }
    }
    assert!(saw_empty);
    assert!(saw_bones.into_iter().all(|v| v));
    assert!(saw_arrows.into_iter().all(|v| v));
    assert!((120..=220).contains(&bow_hits), "bow hits {bow_hits}");
}

#[test]
fn nightwalker_batch_drops_zero_to_two_rotten_flesh() {
    let mut saw = [false; 3];
    for id in 1..=200u64 {
        let count = nightwalker_rotten_flesh_count(7, 4000, id);
        assert!(count <= 2);
        saw[usize::from(count)] = true;
        let batch = hostile_loot_batch(0, 7, 4000, id, false);
        assert_eq!(batch, hostile_loot_batch(7, 7, 4000, id, false));
        if count == 0 {
            assert!(batch.is_empty());
        } else {
            assert_eq!(
                batch,
                vec![ItemStack {
                    components: None,
                    item: ITEM_ROTTEN_FLESH,
                    count,
                    durability: 0,
                }]
            );
        }
    }
    assert!(saw.into_iter().all(|v| v));
}

#[test]
fn nightwalker_player_kill_rarely_drops_potato_or_carrot() {
    let mut potatoes = 0usize;
    let mut carrots = 0usize;
    const SAMPLES: u64 = 2000;
    for id in 1..=SAMPLES {
        let non_player = hostile_loot_batch(0, 7, 4000, id, false);
        assert!(
            non_player
                .iter()
                .all(|stack| stack.item != ITEM_POTATO && stack.item != ITEM_CARROT)
        );
        let player_kill = hostile_loot_batch(0, 7, 4000, id, true);
        assert_eq!(player_kill, hostile_loot_batch(0, 7, 4000, id, true));
        match nightwalker_rare_crop(7, 4000, id) {
            Some(ITEM_POTATO) => {
                potatoes += 1;
                assert!(player_kill.contains(&ItemStack {
                    components: None,
                    item: ITEM_POTATO,
                    count: 1,
                    durability: 0,
                }));
            }
            Some(ITEM_CARROT) => {
                carrots += 1;
                assert!(player_kill.contains(&ItemStack {
                    components: None,
                    item: ITEM_CARROT,
                    count: 1,
                    durability: 0,
                }));
            }
            other => assert!(other.is_none()),
        }
    }
    let total = potatoes + carrots;
    assert!(potatoes > 0 && carrots > 0);
    assert!((25..=80).contains(&total), "rare crop hits {total}");
}

#[test]
fn ring_key_orders_by_ring_then_column() {
    use domain::ChunkPos;
    let center = ChunkPos::new(0, 0);
    let mut positions = [
        ChunkPos::new(2, 0),
        ChunkPos::new(1, 1),
        ChunkPos::new(0, 0),
        ChunkPos::new(0, 1),
        ChunkPos::new(1, 0),
    ];
    positions.sort_by_key(|pos| ring_order_key(center, *pos));
    assert_eq!(
        positions,
        [
            ChunkPos::new(0, 0),
            ChunkPos::new(0, 1),
            ChunkPos::new(1, 0),
            ChunkPos::new(1, 1),
            ChunkPos::new(2, 0),
        ]
    );
    assert_eq!(
        ring_order_key(ChunkPos::new(-1, -1), ChunkPos::new(1, 2)),
        (3, 1, 2)
    );
}

#[test]
fn clamp_pins_to_nearest_column() {
    use domain::{BlockPos, ChunkPos};
    assert_eq!(
        clamp_block_to_chunk(BlockPos::new(100, 70, -200), ChunkPos::new(0, 0)),
        BlockPos::new(15, 70, 0)
    );
    assert_eq!(
        clamp_block_to_chunk(BlockPos::new(5, 70, 7), ChunkPos::new(0, 0)),
        BlockPos::new(5, 70, 7)
    );
    assert_eq!(
        clamp_block_to_chunk(BlockPos::new(0, 70, 0), ChunkPos::new(-1, -1)),
        BlockPos::new(-1, 70, -1)
    );
}

#[test]
fn death_origin_targets_clamped_center() {
    use domain::{BlockPos, ChunkPos};
    assert_eq!(
        death_origin(BlockPos::new(100, 70, -200), ChunkPos::new(0, 0)),
        Some(FiniteVec3::try_new([15.5, 70.5, 0.5]).expect("small center"))
    );
}

#[test]
fn death_block_floors_pose_and_refuses_overflow() {
    use domain::BlockPos;
    assert_eq!(death_block([0.5, 1.0, 0.5]), Some(BlockPos::new(0, 1, 0)));
    assert_eq!(death_block([1e20, 1.0, 0.0]), None);
}

#[test]
fn intent_ceiling_zero_refuses_one_attack() {
    let mut state = unit_authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    unit_environment(&mut ctx);
    let attacker = HostileId::try_new(7).expect("hostile id");
    let victim = SessionKey::from_raw(9).expect("session");
    ctx.stage(RuleEffect::Actor(unit_hostile(7, [0.5, 1.0, 0.5])))
        .expect("hostile");
    ctx.stage(RuleEffect::Runtime(unit_runtime(
        ActorKey::Hostile(attacker),
        ActorAux::Hostile(HostileAux::restored(0, 0)),
    )))
    .expect("hostile runtime");
    ctx.stage(RuleEffect::Actor(unit_player(victim, [1.5, 1.0, 0.5])))
        .expect("player");
    ctx.stage(RuleEffect::Runtime(unit_runtime(
        ActorKey::Player(victim),
        ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    )))
    .expect("player runtime");
    ctx.preload_inventory(ActorKey::Player(victim), InventoryRecord::empty());
    let batch = HostileMeleeBatch::try_new(
        ctx.read().tick(),
        &[HostileMeleeAttack::new(attacker, victim)],
    )
    .expect("batch");
    let Err(error) = freeze_with_limits(&ctx, &batch, MAX_ACTORS, 0) else {
        panic!("intent ceiling must refuse");
    };
    assert_eq!(
        error,
        ServerError::Capacity {
            resource: Resource::RuleEffects,
            limit: 0,
            observed: 1,
        }
    );
    let ActorBody::Hostile(body) = &ctx
        .read()
        .actor(ActorKey::Hostile(attacker))
        .expect("hostile")
        .body
    else {
        unreachable!()
    };
    assert_eq!((body.attack_cooldown, body.hurt_cooldown), (0, 0));
    let runtime = ctx
        .read()
        .runtime(ActorKey::Player(victim))
        .expect("runtime");
    assert_eq!(
        (runtime.combat.attack_ticker, runtime.hurt_cooldown),
        (0, 0)
    );
    assert_eq!(
        ctx.read()
            .actor(ActorKey::Player(victim))
            .expect("player")
            .survival
            .health(),
        20
    );
    assert!(ctx.events().is_empty());
    assert!(!ctx.mining_suppressed(ActorKey::Player(victim)));
}
