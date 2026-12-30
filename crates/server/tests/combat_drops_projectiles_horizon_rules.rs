use domain::items::{
    ITEM_ARROW, ITEM_BOW, ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET,
    ITEM_IRON_LEGGINGS, ITEM_IRON_SWORD, ITEM_NONE, ITEM_STONE, ITEM_WOODEN_SWORD,
};
use domain::{
    BlockPos, ChunkPos, CraftingSize, Dimension, Event, FiniteVec3, HeldActions, HostileId,
    LocomotionState, LookAngles, MotionState, MotionStateParts, Movement, PassiveId, PlayerControl,
    PlayerControlParts, PlayerPose, ProjectileId, ProjectileKind, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    BowProgress, ChunkKey, CombatRuntime, DropBatch, DropSource, EnvironmentState,
    HostileMeleeAttack, HostileMeleeBatch, InventoryRecord, ProjectileRecord, RuleCall, RuleEffect,
    RulePhase, RuleTunables, ServerLimits, SessionKey, StuckProjectile, TickBudget, TransportKind,
};
use server::core::state::{AuthorityState, TickContext};
use server::core::world::ReadyChunk;
use server::rules::{combat, drops, hostile_actors, hostile_outcomes, passives, projectiles};
use storage::{
    Chunk, ContainerSnapshot, HostileMob, ItemStack, PassiveMob, PlayerLocation, PlayerSave,
    StorageKind,
};

fn limits() -> ServerLimits {
    ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits")
}

fn authority() -> AuthorityState {
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    state.advance_tick(TickBudget::full()).expect("tick 1");
    state
}

fn session(state: &mut AuthorityState, tag: u8) -> SessionKey {
    let mut bytes = [0; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let login = LoginStart::new(id, "Horizon", 8).expect("login");
    let admitted =
        admit_login(LoginStart::decode_inbound(&login.encode().expect("encode")).expect("decode"))
            .expect("admit");
    state
        .admit(admitted, TransportKind::Memory)
        .expect("session")
}

fn world_state() -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset: 0,
        world_time_ticks: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .expect("world")
}

fn stage_env(ctx: &mut TickContext<'_>, difficulty: u8) {
    ctx.stage(RuleEffect::Environment(EnvironmentState {
        seed: 7,
        next_tick: 1,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty,
        tunables: RuleTunables::source_defaults(),
    }))
    .expect("env");
}

fn survival(health: u8, armor_points: u8) -> SurvivalState {
    SurvivalState::try_new(SurvivalStateParts {
        health,
        oxygen: 300,
        hunger: 20,
        saturation_zero: false,
        armor_points,
        attack_ticker: 32,
        freeze_ticks: 0,
    })
    .expect("survival")
}

fn make_player(key: SessionKey, tag: u8, position: [f32; 3], on_ground: bool) -> ActorRecord {
    let mut uuid = [0; 16];
    uuid[0] = tag;
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    ActorRecord::try_new(
        ActorKey::Player(key),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        survival(20, 0),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(uuid),
            revision: 1,
            display_name: "Horizon".into(),
            current: PlayerLocation {
                dimension: 0,
                position,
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
            respawn_position: [0.0; 3],
            respawn_dimension: 0,
            armor: std::array::from_fn(|_| ItemStack::default()),
        }),
    )
    .expect("player")
}

fn make_runtime(
    key: ActorKey,
    primary: bool,
    sprinting: bool,
    combat_rt: CombatRuntime,
) -> ActorRuntime {
    ActorRuntime {
        key,
        controls: Some(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: LookAngles::try_new(0.0, 0.0).expect("look"),
            actions: HeldActions {
                primary,
                eating: false,
                sprinting,
                sneaking: false,
            },
        })),
        locomotion: LocomotionState {
            sprinting,
            ..Default::default()
        },
        has_view: true,
        reset: false,
        combat: combat_rt,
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
        item_cooldowns: Default::default(),
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }
}

fn make_hostile(id: u64, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Hostile(HostileId::try_new(id).expect("hostile id")),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        survival(20, 0),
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
            kind: 0,
        }),
    )
    .expect("hostile")
}

fn hostile_runtime(key: ActorKey) -> ActorRuntime {
    let mut rt = make_runtime(key, false, false, CombatRuntime::default());
    rt.controls = None;
    rt.aux = ActorAux::Hostile(server::contracts::HostileAux::restored(0, 0));
    rt
}

fn preload_air_corridor(ctx: &mut TickContext<'_>, z_range: std::ops::RangeInclusive<i32>) {
    for z in z_range {
        for y in 1..=3 {
            let pos = BlockPos::new(0, y, z);
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, z.div_euclid(16)),
            };
            ctx.preload_block(BlockObservation::try_new(key, 1, 1, pos, 0).expect("air"));
        }
    }
}

fn empty_chunk() -> Chunk {
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![],
            };
            24
        ],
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

fn scope0() -> projectiles::ProjectileScope {
    projectiles::ProjectileScope {
        dimension: Dimension::OVERWORLD,
        center: ChunkPos::new(0, 0),
        radius: 2,
    }
}

#[test]
fn melee_item_swap_resets_charge_and_held_primary_waits_for_full_charge() {
    let mut state = authority();
    let attacker = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let target_key = ActorKey::Hostile(HostileId::try_new(10).expect("id"));
    ctx.stage(RuleEffect::Actor(make_player(
        attacker,
        1,
        [0.5, 1.0, 0.5],
        true,
    )))
    .expect("attacker");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_NONE),
    )))
    .expect("runtime");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_IRON_SWORD,
        count: 1,
        durability: 100,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    ctx.stage(RuleEffect::Actor(make_hostile(10, [0.5, 1.0, -1.0])))
        .expect("hostile");
    ctx.stage(RuleEffect::Runtime(hostile_runtime(target_key)))
        .expect("hostile rt");
    preload_air_corridor(&mut ctx, -3..=1);

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    let swapped = hostile_outcomes::advance(&mut ctx, &empty).expect("swapped swing");
    assert_eq!(swapped.report.applied, 1);
    let ActorBody::Hostile(body) = &ctx.read().actor(target_key).expect("target").body else {
        unreachable!()
    };
    let expected_unscaled =
        20.0 - combat::scaled_melee_damage(6.0, combat::attack_strength_scale(0, 0.5, 1.6));
    assert!((body.health - expected_unscaled).abs() < 1e-4);

    let held_during_cooldown = hostile_outcomes::advance(&mut ctx, &empty).expect("held cooldown");
    assert_eq!(held_during_cooldown.report.applied, 0);
}

#[test]
fn melee_critical_hit_and_sprint_knockback_match_horizon() {
    let mut state = authority();
    let attacker = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let target_key = ActorKey::Hostile(HostileId::try_new(10).expect("id"));
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_IRON_SWORD,
        count: 1,
        durability: 100,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    preload_air_corridor(&mut ctx, -3..=1);

    let mut falling_attacker = make_player(attacker, 1, [0.5, 1.1, 0.5], false);
    falling_attacker.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([0.5, 1.1, 0.5]).expect("pos"),
        velocity: FiniteVec3::try_new([0.0, -0.2, 0.0]).expect("vel"),
        on_ground: false,
    });
    ctx.stage(RuleEffect::Actor(falling_attacker))
        .expect("falling");
    let mut crit_rt = make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_IRON_SWORD),
    );
    crit_rt.fall_distance = 0.5;
    ctx.stage(RuleEffect::Runtime(crit_rt)).expect("crit rt");
    ctx.stage(RuleEffect::Actor(make_hostile(10, [0.5, 1.0, -1.0])))
        .expect("hostile");
    ctx.stage(RuleEffect::Runtime(hostile_runtime(target_key)))
        .expect("hostile rt");

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("crit swing")
            .report
            .applied,
        1
    );
    let ActorBody::Hostile(body) = &ctx.read().actor(target_key).expect("target").body else {
        unreachable!()
    };
    assert!((body.health - 11.0).abs() < 1e-4);

    let mut sprint_attacker = make_player(attacker, 1, [0.5, 1.0, 0.5], true);
    sprint_attacker.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([0.5, 1.0, 0.5]).expect("pos"),
        velocity: FiniteVec3::try_new([0.0, 0.0, -0.5]).expect("vel"),
        on_ground: true,
    });
    ctx.stage(RuleEffect::Actor(sprint_attacker))
        .expect("sprint");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        true,
        CombatRuntime::charged(ITEM_IRON_SWORD),
    )))
    .expect("sprint rt");
    ctx.stage(RuleEffect::Actor(make_hostile(10, [0.5, 1.0, -1.0])))
        .expect("reset hostile");
    ctx.stage(RuleEffect::Runtime(hostile_runtime(target_key)))
        .expect("reset hostile rt");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("sprint swing")
            .report
            .applied,
        1
    );
    let target_vel = ctx
        .read()
        .actor(target_key)
        .expect("target")
        .motion
        .velocity()
        .get();
    assert!((target_vel[2] - (-0.9)).abs() < 1e-4);
    assert!((target_vel[1] - 0.4).abs() < 1e-4);
    let attacker_vel = ctx
        .read()
        .actor(attacker_key)
        .expect("attacker")
        .motion
        .velocity()
        .get();
    assert!((attacker_vel[2] - (-0.3)).abs() < 1e-4);
    assert!(
        !ctx.read()
            .runtime(attacker_key)
            .expect("rt")
            .locomotion
            .sprinting
    );
}

#[test]
fn melee_difficulty_scaling_and_invulnerability_override() {
    for (wire_difficulty, expected_health) in [(1, 20.0f32), (3, 17.5), (0, 17.0), (2, 15.5)] {
        let mut state = authority();
        let victim = session(&mut state, 1);
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, wire_difficulty);
        let victim_key = ActorKey::Player(victim);
        let hostile_id = HostileId::try_new(7).expect("id");
        let hostile_key = ActorKey::Hostile(hostile_id);
        ctx.stage(RuleEffect::Actor(make_hostile(7, [0.5, 1.0, 0.5])))
            .expect("hostile");
        ctx.stage(RuleEffect::Runtime(hostile_runtime(hostile_key)))
            .expect("hostile rt");
        ctx.stage(RuleEffect::Actor(make_player(
            victim,
            1,
            [1.5, 1.0, 0.5],
            true,
        )))
        .expect("victim");
        ctx.stage(RuleEffect::Runtime(make_runtime(
            victim_key,
            false,
            false,
            CombatRuntime::default(),
        )))
        .expect("victim rt");
        ctx.preload_inventory(victim_key, InventoryRecord::empty());
        let batch = HostileMeleeBatch::try_new(
            ctx.read().tick(),
            &[HostileMeleeAttack::new(hostile_id, victim)],
        )
        .expect("batch");
        hostile_outcomes::advance(&mut ctx, &batch).expect("advance");
        let ActorBody::Player(body) = &ctx.read().actor(victim_key).expect("victim").body else {
            unreachable!()
        };
        assert!(
            (body.health - expected_health).abs() < 1e-4,
            "difficulty {wire_difficulty}: expected {expected_health}, got {}",
            body.health
        );
    }

    let mut state = authority();
    let attacker = session(&mut state, 1);
    let victim = session(&mut state, 2);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let victim_key = ActorKey::Player(victim);
    ctx.stage(RuleEffect::Actor(make_player(
        attacker,
        1,
        [0.5, 1.0, 0.5],
        true,
    )))
    .expect("attacker");
    ctx.stage(RuleEffect::Actor(make_player(
        victim,
        2,
        [0.5, 1.0, -1.0],
        true,
    )))
    .expect("victim");
    let mut victim_rt = make_runtime(victim_key, false, false, CombatRuntime::default());
    victim_rt.hurt_cooldown = 16;
    victim_rt.combat.last_hurt = 4.0;
    ctx.stage(RuleEffect::Runtime(victim_rt))
        .expect("victim rt");
    ctx.preload_inventory(victim_key, InventoryRecord::empty());
    preload_air_corridor(&mut ctx, -3..=1);

    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_WOODEN_SWORD,
        count: 1,
        durability: 30,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_WOODEN_SWORD),
    )))
    .expect("attacker rt");
    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("blocked")
            .report
            .applied,
        0
    );

    inv.slots[0] = ItemStack {
        item: ITEM_IRON_SWORD,
        count: 1,
        durability: 30,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_IRON_SWORD),
    )))
    .expect("attacker rt 2");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("diff")
            .report
            .applied,
        1
    );
    let victim_after = ctx.read().actor(victim_key).expect("victim");
    let ActorBody::Player(body) = &victim_after.body else {
        unreachable!()
    };
    assert!((body.health - 18.0).abs() < 1e-4);
    assert_eq!(victim_after.motion.velocity().get(), [0.0; 3]);
    assert_eq!(
        ctx.read().runtime(victim_key).expect("rt").hurt_cooldown,
        14
    );
}

#[test]
fn armor_nonlinear_absorption_wear_and_break() {
    let mut state = authority();
    let attacker = session(&mut state, 1);
    let victim = session(&mut state, 2);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let victim_key = ActorKey::Player(victim);
    let mut falling = make_player(attacker, 1, [0.5, 1.1, 0.5], false);
    falling.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([0.5, 1.1, 0.5]).expect("pos"),
        velocity: FiniteVec3::try_new([0.0, -0.2, 0.0]).expect("vel"),
        on_ground: false,
    });
    ctx.stage(RuleEffect::Actor(falling)).expect("attacker");
    let mut atk_rt = make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_IRON_SWORD),
    );
    atk_rt.fall_distance = 0.5;
    ctx.stage(RuleEffect::Runtime(atk_rt)).expect("attacker rt");
    let mut atk_inv = InventoryRecord::empty();
    atk_inv.slots[0] = ItemStack {
        item: ITEM_IRON_SWORD,
        count: 1,
        durability: 100,
        components: None,
    };
    ctx.preload_inventory(attacker_key, atk_inv);

    ctx.stage(RuleEffect::Actor(make_player(
        victim,
        2,
        [0.5, 1.0, -1.0],
        true,
    )))
    .expect("victim");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        victim_key,
        false,
        false,
        CombatRuntime::default(),
    )))
    .expect("victim rt");
    let mut victim_inv = InventoryRecord::empty();
    for (slot, item) in [
        ITEM_IRON_HELMET,
        ITEM_IRON_CHESTPLATE,
        ITEM_IRON_LEGGINGS,
        ITEM_IRON_BOOTS,
    ]
    .into_iter()
    .enumerate()
    {
        victim_inv.armor[slot] = ItemStack {
            item,
            count: 1,
            durability: if slot == 0 { 2 } else { 5 },
            components: None,
        };
    }
    ctx.preload_inventory(victim_key, victim_inv);
    preload_air_corridor(&mut ctx, -3..=1);

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    let outcome = hostile_outcomes::advance(&mut ctx, &empty).expect("crit vs armor");
    assert_eq!(outcome.report.applied, 1);
    let expected_effective = combat::after_armor(9.0, 15.0, 0.0);
    let ActorBody::Player(body) = &ctx.read().actor(victim_key).expect("victim").body else {
        unreachable!()
    };
    assert!((body.health - (20.0 - expected_effective)).abs() < 1e-4);
    let armor = &ctx.read().inventory(victim_key).expect("inv").armor;
    assert_eq!(armor[0], ItemStack::default());
    assert_eq!(armor[1].durability, 3);
    assert_eq!(armor[2].durability, 3);
    assert_eq!(armor[3].durability, 3);
}

#[test]
fn bow_water_drag_stuck_unstick_pickup_and_iframe_deflect() {
    let mut state = authority();
    let shooter = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let shooter_key = ActorKey::Player(shooter);
    ctx.stage(RuleEffect::Actor(make_player(
        shooter,
        1,
        [0.5, 10.0, 0.5],
        true,
    )))
    .expect("shooter");
    let mut rt = make_runtime(shooter_key, false, false, CombatRuntime::default());
    rt.bow = Some(BowProgress {
        slot: domain::HotbarSlot::new(0).expect("slot"),
        ticks: 20,
    });
    ctx.stage(RuleEffect::Runtime(rt)).expect("rt");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_BOW,
        count: 1,
        durability: 384,
        components: None,
    };
    inv.slots[1] = ItemStack {
        item: ITEM_ARROW,
        count: 1,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(shooter_key, inv);

    projectiles::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::BowDraw,
            actor: Some(shooter_key),
            command: None,
            internal: None,
        },
    )
    .expect("release");
    assert_eq!(
        ctx.read().inventory(shooter_key).expect("inv").slots[0].durability,
        383
    );
    let fired = ctx.snapshot_state(world_state()).projectiles;
    assert_eq!(fired.len(), 1);
    assert!(fired[0].critical);
    assert_eq!(fired[0].velocity.get(), [0.0, 0.0, -3.0]);

    let water_pos = BlockPos::new(0, 11, -3);
    ctx.preload_block(
        BlockObservation::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, -1),
            },
            1,
            1,
            water_pos,
            27,
        )
        .expect("water"),
    );
    projectiles::advance(&mut ctx, &[scope0()]).expect("water step");
    let in_water = &ctx.read().projectiles()[0];
    assert!((in_water.velocity.get()[2] - (-3.0 * 0.6)).abs() < 1e-4);
    assert!((in_water.velocity.get()[1] - (-0.05)).abs() < 1e-4);

    let mut state2 = authority();
    let owner = session(&mut state2, 1);
    let mut ctx2 = TickContext::harness(&mut state2, TickBudget::full());
    stage_env(&mut ctx2, 0);
    let owner_key = ActorKey::Player(owner);
    let wall_pos = BlockPos::new(2, 2, 0);
    let chunk0 = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    ctx2.preload_block(
        BlockObservation::try_new(chunk0, 1, 1, BlockPos::new(0, 2, 0), 0).expect("air"),
    );
    ctx2.preload_block(
        BlockObservation::try_new(chunk0, 1, 1, BlockPos::new(1, 2, 0), 0).expect("air"),
    );
    ctx2.preload_block(BlockObservation::try_new(chunk0, 1, 1, wall_pos, 2).expect("stone"));
    let arrow = ProjectileRecord {
        id: ProjectileId::try_new(11).expect("id"),
        owner: owner_key,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.5, 2.5, 0.5]).expect("pos"),
        velocity: FiniteVec3::try_new([2.5, 0.0, 0.0]).expect("vel"),
        kind: ProjectileKind::Arrow,
        base_damage: 2.0,
        critical: true,
        stuck: None,
        age: 0,
    };
    projectiles::spawn(&mut ctx2, arrow).expect("spawn");
    projectiles::advance(&mut ctx2, &[scope0()]).expect("stick");
    let stuck = &ctx2.read().projectiles()[0];
    assert!(!stuck.critical);
    assert_eq!(
        stuck.stuck.as_deref(),
        Some(&StuckProjectile {
            block: 2,
            cell: wall_pos,
            ticks: 0,
        })
    );
    assert_eq!(stuck.velocity.get(), [0.0; 3]);

    ctx2.preload_block(BlockObservation::try_new(chunk0, 1, 2, wall_pos, 0).expect("mined"));
    projectiles::advance(&mut ctx2, &[scope0()]).expect("unstick");
    assert!(ctx2.read().projectiles()[0].stuck.is_none());

    let mut stuck_near = ctx2.read().projectiles()[0].clone();
    stuck_near.stuck = Some(Box::new(StuckProjectile {
        block: 0,
        cell: wall_pos,
        ticks: 0,
    }));
    let before_proj = ctx2.read().projectiles()[0].clone();
    ctx2.stage(RuleEffect::Projectile {
        before: Some(before_proj),
        after: Some(stuck_near),
    })
    .expect("restick");
    ctx2.stage(RuleEffect::Actor(make_player(
        owner,
        1,
        [1.5, 1.5, 0.5],
        true,
    )))
    .expect("collector");
    ctx2.stage(RuleEffect::Runtime(make_runtime(
        owner_key,
        false,
        false,
        CombatRuntime::default(),
    )))
    .expect("collector rt");
    ctx2.preload_inventory(owner_key, InventoryRecord::empty());
    projectiles::advance(&mut ctx2, &[scope0()]).expect("pickup");
    assert!(ctx2.read().projectiles().is_empty());
    assert_eq!(
        ctx2.read().inventory(owner_key).expect("inv").slots[0],
        ItemStack {
            item: ITEM_ARROW,
            count: 1,
            durability: 0,
            components: None,
        }
    );

    drop(ctx2);
    let victim = session(&mut state2, 2);
    let victim_key = ActorKey::Player(victim);
    let mut ctx3 = TickContext::harness(&mut state2, TickBudget::full());
    stage_env(&mut ctx3, 0);
    ctx3.stage(RuleEffect::Actor(make_player(
        victim,
        2,
        [2.0, 1.0, 0.5],
        true,
    )))
    .expect("victim");
    let mut immune_rt = make_runtime(victim_key, false, false, CombatRuntime::default());
    immune_rt.hurt_cooldown = 18;
    immune_rt.combat.last_hurt = 8.0;
    ctx3.stage(RuleEffect::Runtime(immune_rt))
        .expect("immune rt");
    ctx3.preload_inventory(victim_key, InventoryRecord::empty());
    let incoming = ProjectileRecord {
        id: ProjectileId::try_new(12).expect("id"),
        owner: owner_key,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.5, 1.8, 0.5]).expect("pos"),
        velocity: FiniteVec3::try_new([2.5, 0.0, 0.0]).expect("vel"),
        kind: ProjectileKind::Arrow,
        base_damage: 2.0,
        critical: false,
        stuck: None,
        age: 0,
    };
    projectiles::spawn(&mut ctx3, incoming).expect("spawn incoming");
    projectiles::advance(&mut ctx3, &[scope0()]).expect("deflect");
    assert_eq!(ctx3.read().projectiles().len(), 1);
    assert_eq!(
        ctx3.read().projectiles()[0].velocity.get(),
        [-0.25, 0.0, 0.0]
    );
    assert!(
        ctx3.events()
            .iter()
            .all(|e| !matches!(e.event(), Event::CombatHit(_)))
    );
}

#[test]
fn drop_pickup_aabb_respects_standing_and_crouching_height() {
    let chunk0 = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let drop_y = 3.5f32;
    let standing_top_margin = PlayerPose::Standing.height() + combat::PICKUP_INFLATE_Y;
    let crouching_top_margin = PlayerPose::Crouching.height() + combat::PICKUP_INFLATE_Y;
    let player_y = drop_y - (standing_top_margin + crouching_top_margin) * 0.5;
    for (pose, picked) in [(PlayerPose::Crouching, false), (PlayerPose::Standing, true)] {
        let mut state = authority();
        let player = session(&mut state, 1);
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 0);
        ctx.preload_ready_chunk(ReadyChunk::try_new(chunk0, 1, 1, empty_chunk()).expect("chunk"));
        let key = ActorKey::Player(player);
        ctx.stage(RuleEffect::Actor(make_player(
            player,
            1,
            [0.5, player_y, 0.5],
            true,
        )))
        .expect("player");
        let mut rt = make_runtime(key, false, false, CombatRuntime::default());
        rt.locomotion.pose = pose;
        ctx.stage(RuleEffect::Runtime(rt)).expect("rt");
        ctx.preload_inventory(key, InventoryRecord::empty());
        ctx.stage(RuleEffect::Drops(
            DropBatch::try_new(
                DropSource::Panel {
                    session: player,
                    sequence: 1,
                },
                Dimension::OVERWORLD,
                FiniteVec3::try_new([0.5, drop_y, 0.5]).expect("origin"),
                vec![ItemStack {
                    item: ITEM_STONE,
                    count: 1,
                    durability: 0,
                    components: None,
                }],
                0,
            )
            .expect("batch"),
        ))
        .expect("drop");
        let report = drops::advance(&mut ctx, &[chunk0]).expect("advance");
        assert_eq!(report.applied, usize::from(picked), "pose {pose:?}");
    }
}

#[test]
fn drop_merge_refreshes_age() {
    let chunk0 = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut state = authority();
    let player = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let mut chunk_data = empty_chunk();
    chunk_data.drops[0] = storage::DropSlot {
        generation: 1,
        active: true,
        stack: ItemStack {
            item: ITEM_STONE,
            count: 3,
            durability: 0,
            components: None,
        },
        block_index: domain::chunk_block_index(BlockPos::new(0, 1, 0)),
        age_ticks: 4000,
        pickup_delay_ticks: 0,
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(chunk0, 1, 1, chunk_data).expect("chunk"));
    ctx.stage(RuleEffect::Drops(
        DropBatch::try_new(
            DropSource::Panel {
                session: player,
                sequence: 2,
            },
            Dimension::OVERWORLD,
            FiniteVec3::try_new([0.5, 1.5, 0.5]).expect("origin"),
            vec![ItemStack {
                item: ITEM_STONE,
                count: 2,
                durability: 0,
                components: None,
            }],
            10,
        )
        .expect("merge batch"),
    ))
    .expect("merge");
    let merged = ctx.read().drops(chunk0)[0].clone();
    assert_eq!(merged.stack.count, 5);
    assert_eq!(merged.age, 0);
    assert_eq!(merged.pickup_delay, 10);
}

#[test]
fn player_death_conserves_crafting_overflow_when_chunk_has_space() {
    let mut state = authority();
    let victim = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let chunk0 = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(chunk0, 1, 1, empty_chunk()).expect("chunk"));
    let key = ActorKey::Player(victim);
    let mut doomed = make_player(victim, 1, [0.5, 1.0, 0.5], true);
    doomed.survival = survival(0, 0);
    let ActorBody::Player(body) = &mut doomed.body else {
        unreachable!()
    };
    body.health = 0.0;
    ctx.stage(RuleEffect::Actor(doomed)).expect("doomed");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        key,
        false,
        false,
        CombatRuntime::charged(ITEM_IRON_SWORD),
    )))
    .expect("rt");
    let mut inv = InventoryRecord::empty();
    inv.slots = std::array::from_fn(|_| ItemStack {
        item: ITEM_STONE,
        count: 64,
        durability: 0,
        components: None,
    });
    inv.crafting_size = CraftingSize::Workbench;
    inv.crafting[0] = ItemStack {
        item: ITEM_STONE,
        count: 1,
        durability: 0,
        components: None,
    };
    ctx.preload_inventory(key, inv);

    let report = hostile_outcomes::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::HostilePlayerDeaths,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("death");
    assert_eq!(
        (report.examined, report.applied, report.rejected),
        (1, 1, 0)
    );
    let kept_total: u32 = ctx
        .read()
        .inventory(key)
        .expect("inv")
        .slots
        .iter()
        .map(|s| u32::from(s.count))
        .sum();
    let dropped_total: u32 = ctx
        .read()
        .drops(chunk0)
        .iter()
        .map(|d| u32::from(d.stack.count))
        .sum();
    assert_eq!(kept_total + dropped_total, 36 * 64 + 1);
    assert_eq!(
        ctx.read().actor(key).expect("settled").lifecycle,
        ActorLifecycle::Respawning
    );
    assert_eq!(
        ctx.read().runtime(key).expect("rt").combat,
        CombatRuntime::default()
    );
}

fn make_passive(id: u64, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Passive(PassiveId::try_new(id).expect("passive id")),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        survival(10, 0),
        ActorBody::Passive(PassiveMob {
            id,
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: 10.0,
            kind: 0,
        }),
    )
    .expect("passive")
}

fn passive_runtime(key: ActorKey) -> ActorRuntime {
    let mut rt = make_runtime(key, false, false, CombatRuntime::default());
    rt.controls = None;
    rt.aux = ActorAux::Passive(server::contracts::PassiveAux::restored());
    rt
}

fn preload_flat_floor(ctx: &mut TickContext<'_>, min_x: i32, max_x: i32, min_z: i32, max_z: i32) {
    for x in min_x..=max_x {
        for z in min_z..=max_z {
            let chunk = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(x.div_euclid(16), z.div_euclid(16)),
            };
            ctx.preload_block(
                BlockObservation::try_new(chunk, 1, 1, BlockPos::new(x, 0, z), 2).expect("floor"),
            );
            for y in 1..=3 {
                ctx.preload_block(
                    BlockObservation::try_new(chunk, 1, 1, BlockPos::new(x, y, z), 0).expect("air"),
                );
            }
        }
    }
}

#[test]
fn hostile_invulnerability_history_survives_motion_and_burn_distant() {
    let mut state = authority();
    let attacker = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let hostile_key = ActorKey::Hostile(HostileId::try_new(10).expect("id"));
    ctx.stage(RuleEffect::Actor(make_player(
        attacker,
        1,
        [0.5, 1.0, 0.5],
        true,
    )))
    .expect("attacker");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_WOODEN_SWORD),
    )))
    .expect("attacker rt");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_WOODEN_SWORD,
        count: 1,
        durability: 30,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    ctx.stage(RuleEffect::Actor(make_hostile(10, [0.5, 1.0, -1.0])))
        .expect("hostile");
    ctx.stage(RuleEffect::Runtime(hostile_runtime(hostile_key)))
        .expect("hostile rt");
    preload_flat_floor(&mut ctx, -2, 2, -4, 2);

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("first hit")
            .report
            .applied,
        1
    );
    assert_eq!(
        ctx.read()
            .runtime(hostile_key)
            .expect("rt")
            .combat
            .last_hurt,
        4.0
    );

    hostile_actors::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::HostileMotion,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("hostile motion");
    hostile_actors::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::HostileBurnDistant,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("hostile burn distant");
    assert_eq!(
        ctx.read()
            .runtime(hostile_key)
            .expect("rt after lifecycle")
            .combat
            .last_hurt,
        4.0
    );

    let moved_hostile = ctx
        .read()
        .actor(hostile_key)
        .expect("moved hostile")
        .motion
        .position()
        .get();
    ctx.stage(RuleEffect::Actor(make_player(
        attacker,
        1,
        [moved_hostile[0], moved_hostile[1], moved_hostile[2] + 1.5],
        true,
    )))
    .expect("reposition attacker");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_WOODEN_SWORD),
    )))
    .expect("recharged attacker");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("second hit during i-frames")
            .report
            .applied,
        0
    );
    let ActorBody::Hostile(body) = &ctx.read().actor(hostile_key).expect("hostile").body else {
        unreachable!()
    };
    assert!((body.health - 16.0).abs() < 1e-4);
}

#[test]
fn passive_invulnerability_survives_fleeing_movement() {
    let mut state = authority();
    let attacker = session(&mut state, 1);
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 0);
    let attacker_key = ActorKey::Player(attacker);
    let cow_key = ActorKey::Passive(PassiveId::try_new(20).expect("id"));
    let mut attacker_actor = make_player(attacker, 1, [0.5, 1.0, 0.5], true);
    attacker_actor.look = LookAngles::try_new(0.0, -0.45).expect("look");
    ctx.stage(RuleEffect::Actor(attacker_actor))
        .expect("attacker");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_WOODEN_SWORD),
    )))
    .expect("attacker rt");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_WOODEN_SWORD,
        count: 1,
        durability: 30,
        components: None,
    };
    ctx.preload_inventory(attacker_key, inv.clone());
    ctx.stage(RuleEffect::Actor(make_passive(20, [0.5, 1.0, -1.0])))
        .expect("cow");
    ctx.stage(RuleEffect::Runtime(passive_runtime(cow_key)))
        .expect("cow rt");
    preload_flat_floor(&mut ctx, -3, 3, -5, 2);

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("batch");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("first hit")
            .report
            .applied,
        1
    );
    let rt_after_hit = ctx.read().runtime(cow_key).expect("cow rt").clone();
    assert_eq!(rt_after_hit.hurt_cooldown, 20);
    assert_eq!(rt_after_hit.combat.last_hurt, 4.0);

    passives::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PassiveStepDeaths,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("passive step");
    let rt_after_step = ctx
        .read()
        .runtime(cow_key)
        .expect("cow rt after step")
        .clone();
    assert_eq!(rt_after_step.hurt_cooldown, 20);
    assert_eq!(rt_after_step.combat.last_hurt, 4.0);

    let moved_cow = ctx
        .read()
        .actor(cow_key)
        .expect("moved cow")
        .motion
        .position()
        .get();
    let mut repositioned = make_player(
        attacker,
        1,
        [moved_cow[0], moved_cow[1], moved_cow[2] + 1.5],
        true,
    );
    repositioned.look = LookAngles::try_new(0.0, -0.45).expect("look");
    ctx.stage(RuleEffect::Actor(repositioned))
        .expect("reposition attacker");
    ctx.stage(RuleEffect::Runtime(make_runtime(
        attacker_key,
        true,
        false,
        CombatRuntime::charged(ITEM_WOODEN_SWORD),
    )))
    .expect("recharged attacker");
    assert_eq!(
        hostile_outcomes::advance(&mut ctx, &empty)
            .expect("second hit during i-frames")
            .report
            .applied,
        0
    );
    let ActorBody::Passive(body) = &ctx.read().actor(cow_key).expect("cow").body else {
        unreachable!()
    };
    assert!((body.health - 6.0).abs() < 1e-4);
}
