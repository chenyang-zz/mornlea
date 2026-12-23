use super::*;
use crate::core::contracts::{
    ActorRecord, ActorRuntime, EnvironmentState, HostileMeleeAttack, InventoryRecord, RuleTunables,
    ServerLimits, TickBudget,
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
            armor: [ItemStack::default(); 4],
        }),
    )
    .expect("player actor")
}

fn unit_runtime(key: ActorKey, aux: ActorAux) -> ActorRuntime {
    ActorRuntime {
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

/// Lowered actor ceiling refuses before any snapshot work: two staged
/// actors against a ceiling of one report the selected ceiling and leave
/// cooldowns, inventory, events and suppression untouched.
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
        ActorAux::Hostile {
            no_action_ticks: 0,
            fire_ticks: 0,
            shoot_cooldown: 0,
            fresh: false,
        },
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

/// Deterministic hurler rolls stay pinned to the Go known answers: the
/// same (`seed`, `world_time`, `id`) replays bone count and bow hit
/// bit-for-bit, so a refused drop never re-rolls the kill.
#[test]
fn hurler_rolls_match_go_known_answers() {
    assert_eq!(hurler_rolls(0, 4000, 21), (2, true));
    assert_eq!(hurler_rolls(42, 4000, 0xdead_beef_cafe_babe), (0, false));
    assert_eq!(hurler_rolls(-7, 987_654_321, 7777), (0, false));
}

/// A hurler whose two rolls both miss stages no loot at all: the death
/// still completes, only the drop rehearsal is skipped.
#[test]
fn hurler_batch_empty_when_both_rolls_miss() {
    assert!(hostile_loot_batch(1, 42, 4000, 0xdead_beef_cafe_babe).is_empty());
}

/// A hitting hurler carries bones plus a full-durability bow: a zero
/// durability bow is not a legal slot value, so the drop mints the
/// registry maximum.
#[test]
fn hurler_batch_carries_full_durability_bow() {
    assert_eq!(
        hostile_loot_batch(1, 0, 4000, 21),
        vec![
            ItemStack {
                item: 64,
                count: 2,
                durability: 0,
            },
            ItemStack {
                item: 62,
                count: 1,
                durability: 384,
            },
        ]
    );
}

/// Walkers always drop one rotten flesh, and any unrecognized kind keeps
/// the walker batch exactly like the source fallback.
#[test]
fn walker_batch_is_single_flesh() {
    let flesh = vec![ItemStack {
        item: 45,
        count: 1,
        durability: 0,
    }];
    assert_eq!(hostile_loot_batch(0, 0, 4000, 21), flesh);
    assert_eq!(hostile_loot_batch(7, 0, 4000, 21), flesh);
}

/// Ring keys order by Chebyshev ring first, then column: the first-fit
/// walk meets the death chunk before its neighbors and scans one ring
/// completely before reaching further.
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

/// Clamping pins an out-of-chunk death block to the nearest column of
/// the candidate chunk and leaves an inside column untouched.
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

/// The rehearsal origin is the clamped block center, so the drop store
/// floors it back onto the intended chunk cell.
#[test]
fn death_origin_targets_clamped_center() {
    use domain::{BlockPos, ChunkPos};
    assert_eq!(
        death_origin(BlockPos::new(100, 70, -200), ChunkPos::new(0, 0)),
        Some(FiniteVec3::try_new([15.5, 70.5, 0.5]).expect("small center"))
    );
}

/// The death block floors the pose inside the int32 span and refuses an
/// out-of-range pose instead of saturating silently.
#[test]
fn death_block_floors_pose_and_refuses_overflow() {
    use domain::BlockPos;
    assert_eq!(death_block([0.5, 1.0, 0.5]), Some(BlockPos::new(0, 1, 0)));
    assert_eq!(death_block([1e20, 1.0, 0.0]), None);
}

/// Lowered intent ceiling refuses a valid attack before any commit: the
/// single hostile intent against a zero ceiling reports the selected
/// ceiling and leaves cooldowns, inventory, events and suppression
/// untouched.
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
        ActorAux::Hostile {
            no_action_ticks: 0,
            fire_ticks: 0,
            shoot_cooldown: 0,
            fresh: false,
        },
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
