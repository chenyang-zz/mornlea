//! Horizon `5c0aadc` behavioral integration tests for hostile mobs:
//! natural monster spawning, despawn tiers, sunlight burn & fire cadence,
//! BoneThrower `FleeSun` and `BowAttack`, follow range, melee reach,
//! water `Float`, idle `Stroll`, combat `no_action_ticks` reset, and loot.

use domain::blocks::{AIR, BEDROCK, GLASS, GRASS, LEAVES, STONE, TORCH_STANDING, WATER_SOURCE};
use domain::items::{ITEM_ARROW, ITEM_BONE, ITEM_BOW, ITEM_ROTTEN_FLESH};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, HostileId, LookAngles, MotionState,
    MotionStateParts, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    BlockWrite, ChunkKey, EnvironmentState, HostileAux, HostileMeleeBatch, InventoryRecord,
    RuleCall, RuleEffect, RulePhase, RuleTunables, ServerLimits, SessionKey, SystemRule,
    TickBudget, TransportKind,
};
use server::core::state::{AuthorityState, TickContext};
use server::core::world::ReadyChunk;
use server::rules::{hostile_actions, hostile_actors, hostile_outcomes};
use storage::{
    Chunk, ContainerSnapshot, HostileMob, ItemStack, PlayerId as StoredPlayerId, PlayerLocation,
    PlayerSave, StorageKind,
};

const SEED: i64 = 17;
const YEAR_TICKS: u64 = 288_000;
const NIGHTWALKER: u8 = 0;
const BONE_THROWER: u8 = 1;

// Wire difficulty encoding from `rules/player_survival/policy.rs`.
const DIFF_NORMAL: u8 = 0;
const DIFF_PEACEFUL: u8 = 1;
const DIFF_HARD: u8 = 2;
const DIFF_EASY: u8 = 3;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        SEED,
    )
    .expect("authority")
}

fn uuid_bytes(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn admit_session(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let id = domain::PlayerId::try_from_bytes(uuid_bytes(tag)).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound =
        protocol::LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    state
        .admit(
            admit_login(inbound).expect("admitted"),
            TransportKind::Memory,
        )
        .expect("session")
}

fn equinox_offset(world_time: u64) -> u32 {
    ((YEAR_TICKS - world_time % YEAR_TICKS) % YEAR_TICKS) as u32
}

fn env_with(world_time: u64, difficulty: u8, weather: Weather) -> EnvironmentState {
    EnvironmentState {
        seed: SEED,
        next_tick: world_time,
        world_time,
        day_phase_offset: 0,
        season_offset: equinox_offset(world_time),
        weather,
        weather_remaining: 0,
        difficulty,
        tunables: RuleTunables::source_defaults(),
    }
}

fn stage_env(ctx: &mut TickContext<'_>, world_time: u64, difficulty: u8, weather: Weather) {
    ctx.stage(RuleEffect::Environment(env_with(
        world_time, difficulty, weather,
    )))
    .expect("stage env");
}

fn player_actor(session: SessionKey, tag: u8, position: [f32; 3]) -> ActorRecord {
    let body = PlayerSave {
        player_id: StoredPlayerId::from_bytes(uuid_bytes(tag)),
        revision: 1,
        display_name: "Tester".to_owned(),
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
        armor: [ItemStack::default(); 4],
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .expect("survival"),
        ActorBody::Player(body),
    )
    .expect("player")
}

fn hostile_actor(
    id: u64,
    position: [f32; 3],
    kind: u8,
    health: f32,
    fire_ticks: u16,
    no_action_ticks: u16,
) -> ActorRecord {
    let body = HostileMob {
        id,
        dimension: 0,
        position,
        velocity: [0.0; 3],
        on_ground: true,
        yaw: 0.0,
        health,
        attack_cooldown: 0,
        hurt_cooldown: 0,
        fire_ticks,
        has_target: false,
        player_id: StoredPlayerId::from_bytes([0; 16]),
        next_repath_ticks: 0,
        no_action_ticks,
        kind,
    };
    ActorRecord::try_new(
        ActorKey::Hostile(HostileId::try_new(id).expect("id")),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: health.ceil().clamp(0.0, 20.0) as u8,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .expect("survival"),
        ActorBody::Hostile(body),
    )
    .expect("hostile")
}

fn player_runtime(session: SessionKey) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: ActorKey::Player(session),
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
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
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
    }
}

fn hostile_runtime(id: u64, aux: HostileAux) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: ActorKey::Hostile(HostileId::try_new(id).expect("id")),
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 0,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Hostile(aux),
    }
}

fn empty_chunk() -> Chunk {
    Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: AIR,
                palette: vec![],
                packed: vec![],
            };
            24
        ],
        drops: vec![Default::default(); 32],
        furnaces: vec![Default::default(); 32],
        chests: vec![Default::default(); 16],
    }
}

fn set_cell(chunk: &mut Chunk, pos: BlockPos, block: u16) {
    let section = &mut chunk.sections[((pos.y() + 64) / 16) as usize];
    if section.kind == StorageKind::Single {
        let single = u64::from(section.single);
        let packed = single | single << 15 | single << 30 | single << 45;
        *section = ContainerSnapshot {
            kind: StorageKind::Direct,
            bits: 15,
            single: 0,
            palette: vec![],
            packed: vec![packed; 1024],
        };
    }
    let index = (((pos.y() + 64) % 16) * 256 + (pos.z() & 15) * 16 + (pos.x() & 15)) as usize;
    let shift = (index % 4) * 15;
    section.packed[index / 4] =
        (section.packed[index / 4] & !(0x7fff << shift)) | u64::from(block) << shift;
}

fn preload_surface_chunk(
    ctx: &mut TickContext<'_>,
    cx: i32,
    cz: i32,
    rev: u64,
    surface: u16,
    roof_y: Option<i32>,
) {
    let mut chunk = empty_chunk();
    for rx in 0..16 {
        for rz in 0..16 {
            let x = cx * 16 + rx;
            let z = cz * 16 + rz;
            set_cell(&mut chunk, BlockPos::new(x, 0, z), surface);
            if let Some(ry) = roof_y {
                set_cell(&mut chunk, BlockPos::new(x, ry, z), STONE);
            }
        }
    }
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(cx, cz),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, rev, chunk).expect("ready chunk"));
}

fn preload_flat_arena(ctx: &mut TickContext<'_>, center_cx: i32, center_cz: i32, floor_y: i32) {
    let mut rev = 10u64;
    for dx in -2..=2 {
        for dz in -2..=2 {
            let cx = center_cx + dx;
            let cz = center_cz + dz;
            let mut chunk = empty_chunk();
            for rx in 0..16 {
                for rz in 0..16 {
                    let x = cx * 16 + rx;
                    let z = cz * 16 + rz;
                    for y in (floor_y - 2)..=floor_y {
                        set_cell(&mut chunk, BlockPos::new(x, y, z), STONE);
                    }
                }
            }
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(cx, cz),
            };
            ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, rev, chunk).expect("arena chunk"));
            rev += 1;
        }
    }
}

fn observe(ctx: &mut TickContext<'_>, pos: BlockPos, block: u16) {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    ctx.preload_block(BlockObservation::try_new(key, 1, 1, pos, block).expect("obs"));
}

fn call(phase: RulePhase) -> RuleCall<'static> {
    RuleCall {
        phase,
        actor: None,
        command: None,
        internal: None,
    }
}

fn active_hostiles(ctx: &TickContext<'_>) -> Vec<HostileMob> {
    ctx.read()
        .actors()
        .iter()
        .filter(|actor| actor.lifecycle == ActorLifecycle::Active)
        .filter_map(|actor| match &actor.body {
            ActorBody::Hostile(body) => Some(body.clone()),
            _ => None,
        })
        .collect()
}

fn find_hostile<'a>(ctx: &'a TickContext<'_>, id: u64) -> &'a ActorRecord {
    ctx.read()
        .actors()
        .iter()
        .find(|actor| matches!(actor.key, ActorKey::Hostile(key) if key.get() == id))
        .expect("hostile")
}

fn find_hostile_body(ctx: &TickContext<'_>, id: u64) -> HostileMob {
    let ActorBody::Hostile(body) = &find_hostile(ctx, id).body else {
        panic!("hostile body");
    };
    body.clone()
}

fn find_hostile_aux(ctx: &TickContext<'_>, id: u64) -> HostileAux {
    let rt = ctx
        .read()
        .runtime(ActorKey::Hostile(HostileId::try_new(id).expect("id")))
        .expect("runtime");
    let ActorAux::Hostile(aux) = rt.aux else {
        panic!("hostile aux");
    };
    aux
}

#[test]
fn monster_spawning_darkness_weather_and_daylight_gates() {
    let probe_spawn = |base_time: u64, difficulty: u8, weather: Weather, roof_y: Option<i32>| {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "spawn");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        // Load 6 ready chunks along +x (distance 32..=128 blocks) so
        // spawnable_chunks >= 5 and cap >= 1.
        for (idx, cx) in (2..=7).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, roof_y);
        }
        for offset in 0..80u64 {
            stage_env(&mut ctx, base_time + offset, difficulty, weather);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("motion");
            let mobs = active_hostiles(&ctx);
            if !mobs.is_empty() {
                return Some(mobs[0].clone());
            }
        }
        None
    };

    assert!(
        probe_spawn(6000, DIFF_NORMAL, Weather::Clear, None).is_none(),
        "open-air bright daylight blocks monster spawning"
    );
    let cave_mob = probe_spawn(6000, DIFF_NORMAL, Weather::Clear, Some(5))
        .expect("dark roofed cave spawns monsters during bright daytime");
    assert_eq!(cave_mob.position[1], 1.0);

    assert!(
        probe_spawn(6000, DIFF_NORMAL, Weather::Thunder, None).is_some(),
        "daytime thunderstorm (sky_darken = 10) admits monster spawning"
    );
    assert!(
        probe_spawn(18_000, DIFF_NORMAL, Weather::Clear, None).is_some(),
        "nighttime admits monster spawning"
    );
    assert!(
        probe_spawn(18_000, DIFF_PEACEFUL, Weather::Clear, None).is_none(),
        "peaceful difficulty blocks monster spawning"
    );
}

#[test]
fn monster_spawning_rejects_torch_light_close_players_and_invalid_surfaces() {
    // 1. Torch light (`block_light > 0`) blocks an otherwise-spawning night tick.
    let mut found = None;
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "torch");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=7).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, None);
        }
        for offset in 0..80u64 {
            let tick = 18_000 + offset;
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("motion");
            if let Some(mob) = active_hostiles(&ctx).into_iter().next() {
                let x = mob.position[0].floor() as i32;
                let z = mob.position[2].floor() as i32;
                if ((x + 13) >> 4) <= 7 {
                    found = Some((tick, x, z));
                    break;
                }
                // Remove out-of-range test candidate so next tick retries cleanly.
                let mut dead = find_hostile(&ctx, mob.id).clone();
                dead.lifecycle = ActorLifecycle::Dead;
                ctx.stage(RuleEffect::Actor(dead)).expect("clear mob");
            }
        }
    }
    let (tick, x, z) = found.expect("spawning tick");
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "torch");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=7).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, None);
        }
        let observed = ctx
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(x + 10, 1, z))
            .expect("torch cell");
        ctx.transaction()
            .try_system(
                SystemRule::Support,
                vec![BlockWrite::try_new(observed, TORCH_STANDING).expect("write")],
            )
            .expect("place torch");
        hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("lit motion");
        assert!(
            active_hostiles(&ctx).is_empty(),
            "block_light > 0 near torch refuses monster spawn"
        );
    }

    // 2. Every column within < 24 blocks of a player is refused.
    {
        let mut state = authority();
        let s1 = admit_session(&mut state, 1, "close-a");
        let s2 = admit_session(&mut state, 2, "close-b");
        let s3 = admit_session(&mut state, 3, "close-c");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        // Five chunks at (0,0), (1,0), (-1,0), (0,1), (0,-1): three players
        // cover the entire 48x48 cross within < 24 blocks of every cell.
        ctx.stage(RuleEffect::Actor(player_actor(s1, 1, [8.5, 1.0, 8.5])))
            .expect("p1");
        ctx.stage(RuleEffect::Actor(player_actor(s2, 2, [-8.5, 1.0, 8.5])))
            .expect("p2");
        ctx.stage(RuleEffect::Actor(player_actor(s3, 3, [24.5, 1.0, 8.5])))
            .expect("p3");
        for (idx, (cx, cz)) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .enumerate()
        {
            preload_surface_chunk(&mut ctx, cx, cz, 20 + idx as u64, GRASS, None);
        }
        for offset in 0..80u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("close motion");
            assert!(
                active_hostiles(&ctx).is_empty(),
                "no monster may spawn within 24 blocks of any active player"
            );
        }
    }

    // 3. Invalid spawn surfaces (glass, leaves, bedrock, water) never admit spawns.
    for surface in [GLASS, LEAVES, BEDROCK, WATER_SOURCE] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "surface");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=7).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, surface, None);
        }
        for offset in 0..80u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("surface motion");
            assert!(
                active_hostiles(&ctx).is_empty(),
                "invalid surface block {surface} must refuse monster spawns"
            );
        }
    }
}

#[test]
fn monster_spawning_respects_chunk_scaled_category_cap() {
    // Horizon Overworld monster cap = 70 * spawnable_chunks / 289:
    // - 5 spawnable chunks -> cap = 1 (1 resident blocks a 2nd)
    // - 9 spawnable chunks -> cap = 2 (1 resident allows a 2nd, 2 blocks a 3rd)
    let try_spawn_with = |chunk_count: i32, existing: usize| -> bool {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "cap");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for idx in 0..chunk_count {
            let cx = 2 + (idx % 4);
            let cz = idx / 4;
            preload_surface_chunk(&mut ctx, cx, cz, 10 + idx as u64, GRASS, None);
        }
        for id in 1..=existing as u64 {
            ctx.stage(RuleEffect::Actor(hostile_actor(
                id,
                [1000.0 + id as f32, 40.0, 1000.0],
                NIGHTWALKER,
                20.0,
                0,
                0,
            )))
            .expect("resident");
        }
        for offset in 0..80u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("cap motion");
            if active_hostiles(&ctx).len() > existing {
                return true;
            }
        }
        false
    };

    assert!(try_spawn_with(5, 0), "5 chunks (cap 1) spawns from 0");
    assert!(!try_spawn_with(5, 1), "5 chunks (cap 1) blocks at 1");
    assert!(try_spawn_with(9, 1), "9 chunks (cap 2) spawns from 1");
    assert!(!try_spawn_with(9, 2), "9 chunks (cap 2) blocks at 2");
}

#[test]
fn hostile_despawn_peaceful_distance_tiers_and_no_player_residency() {
    // 1. Peaceful clears existing hostiles immediately with no loot.
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_PEACEFUL, Weather::Clear);
        preload_surface_chunk(&mut ctx, 0, 0, 1, GRASS, None);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            1,
            [4.5, 1.0, 4.5],
            NIGHTWALKER,
            20.0,
            0,
            0,
        )))
        .expect("walker");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            2,
            [6.5, 1.0, 4.5],
            BONE_THROWER,
            20.0,
            0,
            0,
        )))
        .expect("skeleton");
        hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("peaceful clear");
        assert_eq!(find_hostile(&ctx, 1).lifecycle, ActorLifecycle::Dead);
        assert_eq!(find_hostile(&ctx, 2).lifecycle, ActorLifecycle::Dead);
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        assert!(ctx.read().drops(key).is_empty(), "peaceful drops no loot");
        assert!(ctx.events().is_empty());
    }

    // 2. > 128 blocks instant despawn (no loot).
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "far");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            10,
            [129.0, 1.0, 0.5],
            NIGHTWALKER,
            20.0,
            0,
            0,
        )))
        .expect("far mob");
        hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant)).expect("far despawn");
        assert_eq!(find_hostile(&ctx, 10).lifecycle, ActorLifecycle::Dead);
        assert!(ctx.events().is_empty());
    }

    // 3. < 32 blocks resets no_action_ticks to 0 and keeps mob alive.
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "near");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            11,
            [31.5, 1.0, 0.5],
            NIGHTWALKER,
            20.0,
            0,
            650,
        )))
        .expect("near mob");
        hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant)).expect("near keep");
        assert_eq!(find_hostile(&ctx, 11).lifecycle, ActorLifecycle::Active);
        assert_eq!(find_hostile_body(&ctx, 11).no_action_ticks, 0);
    }

    // 4. 32..=128 blocks increments no_action_ticks and despawns on 1/800 past 600.
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "mid");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            12,
            [64.5, 1.0, 0.5],
            NIGHTWALKER,
            20.0,
            0,
            598,
        )))
        .expect("mid mob");
        for offset in 0..3u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant)).expect("mid step");
            assert_eq!(
                find_hostile(&ctx, 12).lifecycle,
                ActorLifecycle::Active,
                "<= 600 no_action_ticks never despawns"
            );
        }
        assert_eq!(find_hostile_body(&ctx, 12).no_action_ticks, 601);

        let mut despawned = false;
        for offset in 3..4000u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant))
                .expect("mid despawn probe");
            if find_hostile(&ctx, 12).lifecycle == ActorLifecycle::Dead {
                despawned = true;
                break;
            }
        }
        assert!(
            despawned,
            "32..=128 mob past 600 ticks despawns on 1/800 roll"
        );
        assert!(ctx.events().is_empty());
    }

    // 5. No player in dimension keeps hostile resident and increments no_action_ticks.
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            13,
            [10.5, 1.0, 10.5],
            NIGHTWALKER,
            20.0,
            0,
            700,
        )))
        .expect("solo mob");
        for offset in 0..5u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant)).expect("solo step");
            assert_eq!(find_hostile(&ctx, 13).lifecycle, ActorLifecycle::Active);
        }
        assert_eq!(find_hostile_body(&ctx, 13).no_action_ticks, 705);
    }
}

#[test]
fn undead_sunburn_ignition_fire_cadence_shade_and_wet_extinguish() {
    // 1. Bright daylight ignition sets fire_ticks = 160 without immediate damage,
    // then under a solid roof existing fire deals 1 damage every 20 ticks until 0.
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 6000, DIFF_NORMAL, Weather::Clear);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            20,
            [2.5, 1.0, 2.5],
            NIGHTWALKER,
            20.0,
            0,
            0,
        )))
        .expect("undead");
        for y in 1..320 {
            observe(&mut ctx, BlockPos::new(2, y, 2), AIR);
        }
        observe(&mut ctx, BlockPos::new(2, 0, 2), GRASS);

        let mut ignited_tick = None;
        for t in 0..400u64 {
            stage_env(&mut ctx, 6000 + t, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant))
                .expect("ignite step");
            let body = find_hostile_body(&ctx, 20);
            if body.fire_ticks == 160 {
                assert_eq!(body.health, 20.0, "ignition tick preserves health");
                ignited_tick = Some(6000 + t);
                break;
            }
        }
        let start = ignited_tick.expect("sunlight ignites exposed undead");

        // Move under a solid stone roof: stops re-ignition while existing 160 ticks
        // deal 8 fire hits (at fire_ticks = 160, 140, ..., 20) and then stop.
        observe(&mut ctx, BlockPos::new(2, 5, 2), STONE);
        let mut damage_ticks = Vec::new();
        let mut prev_health = 20.0;
        for step in 1..=170u64 {
            stage_env(&mut ctx, start + step, DIFF_NORMAL, Weather::Clear);
            // Run Combat phase each tick so hurt_cooldown decays across 20-tick cadence.
            let empty_batch = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("empty");
            hostile_outcomes::advance(&mut ctx, &empty_batch).expect("combat decay");
            hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant))
                .expect("shaded burn");
            let body = find_hostile_body(&ctx, 20);
            if body.health < prev_health {
                assert_eq!(prev_health - body.health, 1.0);
                damage_ticks.push(step);
                prev_health = body.health;
            }
        }
        assert_eq!(
            damage_ticks,
            vec![1, 21, 41, 61, 81, 101, 121, 141],
            "fire deals 1 damage every 20 ticks until fire_ticks reaches 0"
        );
        let final_body = find_hostile_body(&ctx, 20);
        assert_eq!(final_body.fire_ticks, 0);
        assert_eq!(final_body.health, 12.0);
    }

    // 2. Water and exposed rain both extinguish burning undead immediately.
    for (label, water, weather) in [
        ("water", true, Weather::Clear),
        ("rain", false, Weather::Rain),
    ] {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 6000, DIFF_NORMAL, weather);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            21,
            [2.5, 1.0, 2.5],
            BONE_THROWER,
            20.0,
            160,
            0,
        )))
        .expect("burning mob");
        observe(&mut ctx, BlockPos::new(2, 0, 2), GRASS);
        observe(
            &mut ctx,
            BlockPos::new(2, 1, 2),
            if water { WATER_SOURCE } else { AIR },
        );
        for y in 2..320 {
            observe(&mut ctx, BlockPos::new(2, y, 2), AIR);
        }
        hostile_actors::run(&mut ctx, call(RulePhase::HostileBurnDistant)).expect("wet extinguish");
        let body = find_hostile_body(&ctx, 21);
        assert_eq!(body.fire_ticks, 0, "{label} extinguishes fire immediately");
        assert_eq!(
            body.health, 20.0,
            "{label} prevents fire damage on extinguish"
        );
    }
}

#[test]
fn bone_thrower_flees_sun_toward_shade_when_burning_without_target() {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 6000, DIFF_NORMAL, Weather::Clear);
    preload_flat_arena(&mut ctx, 6, 6, 39);
    // Build a stone roof at y = 43 over x in 103..=109, z in 97..=104 so shade
    // sits within FleeSun's ±10 horizontal search radius.
    for x in 103..=109 {
        for z in 97..=104 {
            let pos = BlockPos::new(x, 43, z);
            let observed = ctx
                .read()
                .observation(Dimension::OVERWORLD, pos)
                .expect("roof cell");
            ctx.transaction()
                .try_system(
                    SystemRule::Support,
                    vec![BlockWrite::try_new(observed, STONE).expect("roof write")],
                )
                .expect("place roof");
        }
    }
    ctx.stage(RuleEffect::Actor(hostile_actor(
        30,
        [100.5, 40.0, 100.5],
        BONE_THROWER,
        20.0,
        160,
        0,
    )))
    .expect("skeleton");

    let mut reached_shade = false;
    for t in 0..80u64 {
        stage_env(&mut ctx, 6000 + t, DIFF_NORMAL, Weather::Clear);
        hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("flee sun step");
        let pos = find_hostile_body(&ctx, 30).position;
        if (103.0..=110.0).contains(&pos[0]) && (97.0..=105.0).contains(&pos[2]) {
            reached_shade = true;
            break;
        }
    }
    assert!(
        reached_shade,
        "burning BoneThrower without target must path into nearby shade, ended at {:?}",
        find_hostile_body(&ctx, 30).position
    );
}

#[test]
fn hostile_follow_range_and_melee_reach_boundaries() {
    // 1. Follow range: Nightwalker 35.0 blocks vs BoneThrower 16.0 blocks.
    for (kind, inside_dist, outside_dist) in [
        (NIGHTWALKER, 34.0_f32, 36.0_f32),
        (BONE_THROWER, 15.5, 17.0),
    ] {
        for (dist, expect_target) in [(inside_dist, true), (outside_dist, false)] {
            let mut state = authority();
            let session = admit_session(&mut state, 1, "range");
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
            preload_flat_arena(&mut ctx, 6, 6, 39);
            ctx.stage(RuleEffect::Actor(player_actor(
                session,
                1,
                [100.5 + dist, 40.0, 100.5],
            )))
            .expect("player");
            ctx.stage(RuleEffect::Actor(hostile_actor(
                40,
                [100.5, 40.0, 100.5],
                kind,
                20.0,
                0,
                0,
            )))
            .expect("hostile");
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("range tick");
            assert_eq!(
                find_hostile_body(&ctx, 40).has_target,
                expect_target,
                "kind={kind} dist={dist}"
            );
        }
    }

    // 2. Melee reach boundaries (`within_melee_range` horizontal & vertical).
    for (label, player_pos, expect_hit) in [
        ("horiz_inside_1.4", [101.9, 40.0, 100.5], true),
        ("horiz_outside_1.5", [102.0, 40.0, 100.5], false),
        ("vert_inside_1.9", [101.0, 41.9, 100.5], true),
        ("vert_outside_2.2", [101.0, 42.2, 100.5], false),
    ] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "melee");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, player_pos)))
            .expect("player");
        ctx.stage(RuleEffect::Runtime(player_runtime(session)))
            .expect("player rt");
        ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
        ctx.stage(RuleEffect::Actor(hostile_actor(
            41,
            [100.5, 40.0, 100.5],
            NIGHTWALKER,
            20.0,
            0,
            0,
        )))
        .expect("walker");
        ctx.stage(RuleEffect::Runtime(hostile_runtime(
            41,
            HostileAux::restored(0, 0),
        )))
        .expect("walker rt");
        let plan = hostile_actions::plan(&ctx).expect("plan");
        let batch = plan.melee_batch().clone();
        let _ = hostile_actions::apply(&mut ctx, plan).expect("apply");
        assert_eq!(
            batch.entries().len(),
            usize::from(expect_hit),
            "{label} plan"
        );
        hostile_outcomes::advance(&mut ctx, &batch).expect("combat");
        let player = ctx.read().actor(ActorKey::Player(session)).expect("player");
        let ActorBody::Player(pbody) = &player.body else {
            unreachable!();
        };
        assert_eq!(pbody.health < 20.0, expect_hit, "{label} damage");
    }
}

#[test]
fn bone_thrower_bow_draw_difficulty_interval_spread_and_strafing() {
    // 1. 20-tick draw + difficulty cooldown (Hard 20 vs Normal/Easy 40) + spread ordering.
    let run_bow_cadence = |difficulty: u8| -> (Vec<u64>, f32) {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "bow");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, difficulty, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [110.5, 40.0, 100.5],
        )))
        .expect("player");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            50,
            [100.5, 40.0, 100.5],
            BONE_THROWER,
            20.0,
            0,
            0,
        )))
        .expect("skeleton");

        let mut fire_ticks = Vec::new();
        let mut seen_proj = 0usize;
        for tick in 0..200u64 {
            stage_env(&mut ctx, 18_000 + tick, difficulty, Weather::Clear);
            let plan = hostile_actions::plan(&ctx).expect("bow plan");
            let _ = hostile_actions::apply(&mut ctx, plan).expect("bow apply");
            let projs = ctx.read().projectiles();
            if projs.len() > seen_proj {
                seen_proj = projs.len();
                fire_ticks.push(tick);
            }
        }
        // Sample lateral spread across 16 distinct BoneThrower IDs ready to fire.
        let mut max_lateral_dev = 0.0_f32;
        for id in 500..516u64 {
            let mut s = authority();
            let sess = admit_session(&mut s, 1, "spread");
            let mut c = TickContext::harness(&mut s, TickBudget::full());
            stage_env(&mut c, 18_000, difficulty, Weather::Clear);
            preload_flat_arena(&mut c, 6, 6, 39);
            c.stage(RuleEffect::Actor(player_actor(
                sess,
                1,
                [110.5, 40.0, 100.5],
            )))
            .expect("player");
            c.stage(RuleEffect::Actor(hostile_actor(
                id,
                [100.5, 40.0, 100.5],
                BONE_THROWER,
                20.0,
                0,
                0,
            )))
            .expect("skeleton");
            let mut aux = HostileAux::restored(0, 0);
            aux.bow_draw_ticks = 20;
            aux.see_time = 20;
            c.stage(RuleEffect::Runtime(hostile_runtime(id, aux)))
                .expect("rt");
            let plan = hostile_actions::plan(&c).expect("spread plan");
            let _ = hostile_actions::apply(&mut c, plan).expect("spread apply");
            let vel = c.read().projectiles()[0].velocity.get();
            max_lateral_dev = max_lateral_dev.max(vel[2].abs());
        }
        (fire_ticks, max_lateral_dev)
    };

    let (hard_shots, hard_spread) = run_bow_cadence(DIFF_HARD);
    let (normal_shots, normal_spread) = run_bow_cadence(DIFF_NORMAL);
    let (easy_shots, easy_spread) = run_bow_cadence(DIFF_EASY);

    // First shot requires 20 ticks of drawing (`ticks 0..=19` -> fires at tick 20).
    assert_eq!(hard_shots[0], 20, "first shot fires after 20 draw ticks");
    assert_eq!(normal_shots[0], 20);
    assert_eq!(easy_shots[0], 20);
    // Subsequent shot intervals: Hard = 20 cooldown + 20 draw = 40 ticks;
    // Normal / Easy = 40 cooldown + 20 draw = 60 ticks.
    assert_eq!(hard_shots[1] - hard_shots[0], 40, "Hard interval is 20+20");
    assert_eq!(
        normal_shots[1] - normal_shots[0],
        60,
        "Normal interval is 40+20"
    );
    assert_eq!(easy_shots[1] - easy_shots[0], 60, "Easy interval is 40+20");
    assert!(
        hard_spread < normal_spread && normal_spread < easy_spread,
        "spread must scale with difficulty: hard={hard_spread}, normal={normal_spread}, easy={easy_spread}"
    );

    // 2. Strafing once see_time >= 20: backs up when < 7.5 blocks, advances when > 12.99.
    for (label, player_x, expect_retreat) in [
        ("close_retreats", 103.5_f32, true),
        ("far_advances", 114.5_f32, false),
    ] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "strafe");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [player_x, 40.0, 100.5],
        )))
        .expect("player");
        ctx.stage(RuleEffect::Actor(hostile_actor(
            51,
            [100.5, 40.0, 100.5],
            BONE_THROWER,
            20.0,
            0,
            0,
        )))
        .expect("skeleton");
        let mut aux = HostileAux::restored(0, 0);
        aux.see_time = 20;
        ctx.stage(RuleEffect::Runtime(hostile_runtime(51, aux)))
            .expect("rt");
        hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("strafe step");
        let moved = find_hostile_body(&ctx, 51).position;
        assert!(
            ctx.read()
                .runtime(ActorKey::Hostile(HostileId::try_new(51).unwrap()))
                .unwrap()
                .path
                .is_none(),
            "{label}: strafing clears path"
        );
        if expect_retreat {
            assert!(
                moved[0] < 100.5,
                "{label}: expected retreat along -x, got {moved:?}"
            );
        } else {
            assert!(
                moved[0] > 100.5,
                "{label}: expected advance along +x, got {moved:?}"
            );
        }
        assert!(
            (moved[2] - 100.5).abs() > 1e-4,
            "{label}: expected lateral strafe component, got {moved:?}"
        );
    }
}

#[test]
fn hostile_water_float_idle_stroll_and_combat_no_action_reset() {
    // 1. Water Float: submerged hostile applies upward buoyancy jump rolls.
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        let mut mob = hostile_actor(60, [2.5, 42.0, 2.5], NIGHTWALKER, 20.0, 0, 0);
        mob.motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([2.5, 42.0, 2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: false,
        });
        if let ActorBody::Hostile(body) = &mut mob.body {
            body.on_ground = false;
        }
        ctx.stage(RuleEffect::Actor(mob)).expect("swimmer");
        for x in 0..=5 {
            for z in 0..=5 {
                for y in 36..=46 {
                    observe(
                        &mut ctx,
                        BlockPos::new(x, y, z),
                        if y <= 45 { WATER_SOURCE } else { AIR },
                    );
                }
            }
        }
        let mut rose_at_least_once = false;
        for t in 0..20u64 {
            stage_env(&mut ctx, 18_000 + t, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("float step");
            if find_hostile_body(&ctx, 60).velocity[1] > 0.0 {
                rose_at_least_once = true;
                break;
            }
        }
        assert!(
            rose_at_least_once,
            "submerged hostile must float upward via Float goal"
        );
    }

    // 2. Idle Stroll: unengaged hostile with no_action_ticks < 100 strolls onto dry
    // ground (never water); with no_action_ticks >= 100 it never initiates a stroll.
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            61,
            [100.5, 40.0, 100.5],
            NIGHTWALKER,
            20.0,
            0,
            0,
        )))
        .expect("stroller");
        let mut strolled = false;
        for t in 0..600u64 {
            stage_env(&mut ctx, 18_000 + t, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("stroll step");
            if find_hostile_aux(&ctx, 61).stroll_target.is_some() {
                strolled = true;
                break;
            }
        }
        assert!(
            strolled,
            "idle hostile with no_action_ticks < 100 starts a stroll"
        );

        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(hostile_actor(
            62,
            [100.5, 40.0, 100.5],
            NIGHTWALKER,
            20.0,
            0,
            100,
        )))
        .expect("idle_high");
        for t in 0..400u64 {
            stage_env(&mut ctx, 18_000 + t, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("high-idle step");
            assert!(
                find_hostile_aux(&ctx, 62).stroll_target.is_none(),
                "no_action_ticks >= 100 suppresses new idle strolls"
            );
        }
    }

    // 3. Dealing melee damage resets hostile no_action_ticks to 0.
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "combat-reset");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [101.5, 40.0, 100.5],
        )))
        .expect("player");
        ctx.stage(RuleEffect::Runtime(player_runtime(session)))
            .expect("player rt");
        ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
        ctx.stage(RuleEffect::Actor(hostile_actor(
            63,
            [100.5, 40.0, 100.5],
            NIGHTWALKER,
            20.0,
            0,
            500,
        )))
        .expect("attacker");
        ctx.stage(RuleEffect::Runtime(hostile_runtime(
            63,
            HostileAux::restored(500, 0),
        )))
        .expect("attacker rt");
        let plan = hostile_actions::plan(&ctx).expect("plan");
        let batch = plan.melee_batch().clone();
        let _ = hostile_actions::apply(&mut ctx, plan).expect("apply");
        assert_eq!(batch.entries().len(), 1);
        hostile_outcomes::advance(&mut ctx, &batch).expect("combat");
        assert_eq!(find_hostile_body(&ctx, 63).no_action_ticks, 0);
        assert_eq!(find_hostile_aux(&ctx, 63).no_action_ticks, 0);
    }
}

#[test]
fn hostile_loot_matches_horizon_zombie_and_skeleton_tables() {
    // Settle kills in chunks of 10 per ReadyChunk (each chunk holds 32 drop slots,
    // and each Skeleton drops at most 3 stacks), keeping fixture setup lean.
    let settle_batch = |kind: u8, ids: std::ops::RangeInclusive<u64>| -> Vec<Vec<ItemStack>> {
        let mut per_kill = Vec::new();
        let all_ids: Vec<u64> = ids.collect();
        for group in all_ids.chunks(10) {
            let mut state = authority();
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            stage_env(&mut ctx, 18_000, DIFF_NORMAL, Weather::Clear);
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, 0),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, empty_chunk()).expect("loot chunk"),
            );
            let mut prev_len = 0usize;
            for &id in group {
                ctx.stage(RuleEffect::Actor(hostile_actor(
                    id,
                    [4.5, 1.0, 4.5],
                    kind,
                    0.0,
                    0,
                    0,
                )))
                .expect("dying hostile");
                hostile_outcomes::run(&mut ctx, call(RulePhase::HostilePlayerDeaths))
                    .expect("death settlement");
                let view = ctx.read();
                let drops = view.drops(key);
                let added: Vec<ItemStack> = drops[prev_len..].iter().map(|d| d.stack).collect();
                prev_len = drops.len();
                per_kill.push(added);
            }
        }
        per_kill
    };

    // Nightwalker (Zombie): 0..=2 rotten flesh only.
    let mut flesh_seen = [false; 3];
    for stacks in settle_batch(NIGHTWALKER, 1..=200) {
        let mut flesh = 0u8;
        for stack in stacks {
            assert_eq!(stack.item, ITEM_ROTTEN_FLESH);
            assert_eq!(stack.durability, 0);
            flesh += stack.count;
        }
        assert!(flesh <= 2, "Nightwalker dropped {flesh} rotten flesh");
        flesh_seen[usize::from(flesh)] = true;
    }
    assert_eq!(
        flesh_seen,
        [true, true, true],
        "0, 1, and 2 flesh counts observed"
    );

    // BoneThrower (Skeleton): 0..=2 bone, 0..=2 arrow, ~8.5% intact bow.
    let bow_max = domain::durability_max(ITEM_BOW).expect("bow max durability");
    let mut bone_seen = [false; 3];
    let mut arrow_seen = [false; 3];
    let mut bow_drops = 0usize;
    for stacks in settle_batch(BONE_THROWER, 1..=300) {
        let mut bones = 0u8;
        let mut arrows = 0u8;
        let mut bows = 0u8;
        for stack in stacks {
            match stack.item {
                ITEM_BONE => {
                    assert_eq!(stack.durability, 0);
                    bones += stack.count;
                }
                ITEM_ARROW => {
                    assert_eq!(stack.durability, 0);
                    arrows += stack.count;
                }
                ITEM_BOW => {
                    assert_eq!(stack.count, 1);
                    assert_eq!(stack.durability, bow_max);
                    bows += 1;
                }
                other => panic!("unexpected BoneThrower loot item {other}"),
            }
        }
        assert!(bones <= 2);
        assert!(arrows <= 2);
        assert!(bows <= 1);
        bone_seen[usize::from(bones)] = true;
        arrow_seen[usize::from(arrows)] = true;
        bow_drops += usize::from(bows);
    }
    assert_eq!(
        bone_seen,
        [true, true, true],
        "0, 1, and 2 bone counts observed"
    );
    assert_eq!(
        arrow_seen,
        [true, true, true],
        "0, 1, and 2 arrow counts observed"
    );
    assert!(
        (10..=50).contains(&bow_drops),
        "expected ~8.5% bow drop rate across 300 kills (~25), got {bow_drops}"
    );
}
