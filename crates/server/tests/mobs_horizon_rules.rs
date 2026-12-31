use domain::blocks::{
    AIR, BEDROCK, DIRT, GLASS, GRASS, LEAVES, LIGHT_BLOCK, STONE, TORCH_STANDING, WATER_SOURCE,
};
use domain::items::{
    ITEM_ARROW, ITEM_BONE, ITEM_BOW, ITEM_FEATHER, ITEM_LEATHER, ITEM_RAW_BEEF, ITEM_ROTTEN_FLESH,
    ITEM_WHEAT, ITEM_WHEAT_SEEDS,
};
use domain::{
    BlockPos, ChunkPos, Dimension, Event, FiniteVec3, HeldActions, HostileId, LookAngles,
    MotionState, MotionStateParts, Movement, PassiveId, PlayerControl, PlayerControlParts,
    SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockObservation,
    BlockWrite, ChunkKey, CombatRuntime, EnvironmentState, HostileAux, HostileMeleeBatch,
    HostileWanderGoal, InventoryRecord, PassiveAux, RuleCall, RuleEffect, RulePhase, RuleTunables,
    ServerLimits, SessionKey, SystemRule, TickBudget, TransportKind,
};
use server::core::state::{AuthorityState, TickContext};
use server::core::world::ReadyChunk;
use server::rules::player_survival::SurvivalDifficulty;
use server::rules::{hostile_actions, hostile_actors, hostile_outcomes, passives};
use storage::{
    Chunk, ContainerSnapshot, HostileMob, ItemStack, PassiveMob, PlayerId as StoredPlayerId,
    PlayerLocation, PlayerSave, StorageKind,
};

const SEED: i64 = 17;
const YEAR_TICKS: u64 = 288_000;
const NIGHTWALKER: u8 = 0;
const BONE_THROWER: u8 = 1;

const DIFF_NORMAL: u8 = SurvivalDifficulty::Normal.to_wire();
const DIFF_PEACEFUL: u8 = SurvivalDifficulty::Peaceful.to_wire();
const DIFF_HARD: u8 = SurvivalDifficulty::Hard.to_wire();
const DIFF_EASY: u8 = SurvivalDifficulty::Easy.to_wire();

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
        armor: std::array::from_fn(|_| ItemStack::default()),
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
            attack_ticker: 32,
            freeze_ticks: 0,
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
            attack_ticker: 32,
            freeze_ticks: 0,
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
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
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
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Hostile(aux),
        item_cooldowns: Default::default(),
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

    {
        let mut state = authority();
        let s1 = admit_session(&mut state, 1, "close-a");
        let s2 = admit_session(&mut state, 2, "close-b");
        let s3 = admit_session(&mut state, 3, "close-c");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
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

        observe(&mut ctx, BlockPos::new(2, 5, 2), STONE);
        let mut damage_ticks = Vec::new();
        let mut prev_health = 20.0;
        for step in 1..=170u64 {
            stage_env(&mut ctx, start + step, DIFF_NORMAL, Weather::Clear);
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

    let mut preempt_state = authority();
    let mut preempt_ctx = TickContext::harness(&mut preempt_state, TickBudget::full());
    stage_env(&mut preempt_ctx, 6000, DIFF_NORMAL, Weather::Clear);
    preload_flat_arena(&mut preempt_ctx, 6, 6, 39);
    for x in 103..=109 {
        for z in 97..=104 {
            let pos = BlockPos::new(x, 43, z);
            let observed = preempt_ctx
                .read()
                .observation(Dimension::OVERWORLD, pos)
                .expect("roof cell");
            preempt_ctx
                .transaction()
                .try_system(
                    SystemRule::Support,
                    vec![BlockWrite::try_new(observed, STONE).expect("roof write")],
                )
                .expect("place roof");
        }
    }
    preempt_ctx
        .stage(RuleEffect::Actor(hostile_actor(
            31,
            [100.5, 40.0, 100.5],
            BONE_THROWER,
            20.0,
            160,
            0,
        )))
        .expect("skeleton with sunlit stroll");
    let mut strolling_aux = HostileAux::restored(0, 160);
    strolling_aux.wander = Some(HostileWanderGoal::Stroll(BlockPos::new(92, 40, 100)));
    let mut rt = hostile_runtime(31, strolling_aux);
    rt.path = Some(server::contracts::PathState {
        generation: 1,
        target: BlockPos::new(92, 40, 100),
        revisions: vec![],
        waypoints: (92..=99).rev().map(|x| BlockPos::new(x, 40, 100)).collect(),
        cursor: 0,
        next_repath_tick: 6020,
        reached: true,
    });
    preempt_ctx
        .stage(RuleEffect::Runtime(rt))
        .expect("sunlit stroll runtime");

    let mut preempted_with_flee_sun = false;
    let mut preempted_into_shade = false;
    for t in 0..80u64 {
        stage_env(&mut preempt_ctx, 6000 + t, DIFF_NORMAL, Weather::Clear);
        hostile_actors::run(&mut preempt_ctx, call(RulePhase::HostileMotion))
            .expect("preempt flee sun step");
        if matches!(
            find_hostile_aux(&preempt_ctx, 31).wander,
            Some(HostileWanderGoal::FleeSun(_))
        ) {
            preempted_with_flee_sun = true;
        }
        let pos = find_hostile_body(&preempt_ctx, 31).position;
        if (103.0..=110.0).contains(&pos[0]) && (97.0..=105.0).contains(&pos[2]) {
            preempted_into_shade = true;
            break;
        }
    }
    assert!(
        preempted_with_flee_sun && preempted_into_shade,
        "burning BoneThrower must preempt sunlit stroll with FleeSun and reach shade, ended at {:?}",
        find_hostile_body(&preempt_ctx, 31).position
    );
}

#[test]
fn hostile_follow_range_and_melee_reach_boundaries() {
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

    assert_eq!(hard_shots[0], 20, "first shot fires after 20 draw ticks");
    assert_eq!(normal_shots[0], 20);
    assert_eq!(easy_shots[0], 20);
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
            if matches!(
                find_hostile_aux(&ctx, 61).wander,
                Some(HostileWanderGoal::Stroll(_))
            ) {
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
                find_hostile_aux(&ctx, 62).wander.is_none(),
                "no_action_ticks >= 100 suppresses new idle strolls"
            );
        }
    }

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
                let added: Vec<ItemStack> =
                    drops[prev_len..].iter().map(|d| d.stack.clone()).collect();
                prev_len = drops.len();
                per_kill.push(added);
            }
        }
        per_kill
    };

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

fn passive_actor(id: u64, position: [f32; 3], health: f32) -> ActorRecord {
    passive_actor_with_kind(id, position, health, 0)
}

fn chicken_actor(id: u64, position: [f32; 3], health: f32) -> ActorRecord {
    passive_actor_with_kind(id, position, health, 1)
}

fn passive_actor_with_kind(id: u64, position: [f32; 3], health: f32, kind: u8) -> ActorRecord {
    let body = PassiveMob {
        id,
        dimension: 0,
        position,
        velocity: [0.0; 3],
        on_ground: true,
        yaw: 0.0,
        health,
        kind,
    };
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
        SurvivalState::try_new(SurvivalStateParts {
            health: domain::survival::health_to_wire(health),
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Passive(body),
    )
    .expect("passive")
}

fn passive_runtime(id: u64, aux: PassiveAux) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: ActorKey::Passive(PassiveId::try_new(id).expect("passive id")),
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
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Passive(aux),
        item_cooldowns: Default::default(),
    }
}

fn active_passives(ctx: &TickContext<'_>) -> Vec<PassiveMob> {
    ctx.read()
        .actors()
        .iter()
        .filter(|actor| actor.lifecycle == ActorLifecycle::Active)
        .filter_map(|actor| match &actor.body {
            ActorBody::Passive(body) => Some(body.clone()),
            _ => None,
        })
        .collect()
}

fn find_passive<'a>(ctx: &'a TickContext<'_>, id: u64) -> &'a ActorRecord {
    ctx.read()
        .actors()
        .iter()
        .find(|actor| matches!(actor.key, ActorKey::Passive(key) if key.get() == id))
        .expect("passive")
}

fn find_passive_body(ctx: &TickContext<'_>, id: u64) -> PassiveMob {
    let ActorBody::Passive(body) = &find_passive(ctx, id).body else {
        panic!("passive body");
    };
    body.clone()
}

fn find_passive_aux(ctx: &TickContext<'_>, id: u64) -> PassiveAux {
    let rt = ctx
        .read()
        .runtime(ActorKey::Passive(PassiveId::try_new(id).expect("id")))
        .expect("runtime");
    let ActorAux::Passive(aux) = rt.aux else {
        panic!("passive aux");
    };
    aux
}

fn wheat_inventory() -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_WHEAT,
        count: 8,
        durability: 0,
        components: None,
    };
    inv
}

fn wheat_seeds_inventory() -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        item: ITEM_WHEAT_SEEDS,
        count: 8,
        durability: 0,
        components: None,
    };
    inv
}

fn preload_lit_indoor_grass_chunk(
    ctx: &mut TickContext<'_>,
    cx: i32,
    cz: i32,
    rev: u64,
    lit: bool,
) {
    let mut chunk = empty_chunk();
    for rx in 0..16 {
        for rz in 0..16 {
            let x = cx * 16 + rx;
            let z = cz * 16 + rz;
            set_cell(&mut chunk, BlockPos::new(x, 0, z), GRASS);
            set_cell(&mut chunk, BlockPos::new(x, 5, z), STONE);
            if lit && rx % 4 == 2 && rz % 4 == 2 {
                set_cell(&mut chunk, BlockPos::new(x, 4, z), LIGHT_BLOCK);
            }
        }
    }
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(cx, cz),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, rev, chunk).expect("indoor grass chunk"));
}

#[test]
fn cow_spawning_cadence_overworld_brightness_distance_pack_and_cap() {
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "cadence");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=6).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, None);
        }
        for tick in 1..400u64 {
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("non-cadence");
            assert!(
                active_passives(&ctx).is_empty(),
                "non-multiple of 400 must not spawn (tick {tick})"
            );
        }
        stage_env(&mut ctx, 400, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("cadence tick");
        let animals = active_passives(&ctx);
        assert!(!animals.is_empty(), "world_time % 400 == 0 spawns passives");
        for animal in &animals {
            let expected_health = match animal.kind {
                0 => 10.0,
                1 => 4.0,
                other => panic!("unexpected passive kind {other}"),
            };
            assert_eq!(animal.health, expected_health);
            assert_eq!(animal.position[1], 1.0);
            let dx = animal.position[0] - 0.5;
            let dz = animal.position[2] - 0.5;
            let dist_sq = dx * dx + dz * dz;
            assert!(
                (24.0 * 24.0..=128.0 * 128.0).contains(&dist_sq),
                "spawn distance must be in 24..=128, got dist_sq={dist_sq}"
            );
        }
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "depths");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let mut player = player_actor(session, 1, [0.5, 1.0, 0.5]);
        player.dimension = Dimension::DEPTHS;
        if let ActorBody::Player(body) = &mut player.body {
            body.current.dimension = 1;
        }
        ctx.stage(RuleEffect::Actor(player)).expect("depths player");
        for (idx, cx) in (2..=6).enumerate() {
            let mut chunk = empty_chunk();
            for rx in 0..16 {
                for rz in 0..16 {
                    set_cell(&mut chunk, BlockPos::new(cx * 16 + rx, 0, rz), GRASS);
                }
            }
            let key = ChunkKey {
                dimension: Dimension::DEPTHS,
                pos: ChunkPos::new(cx, 0),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 10 + idx as u64, chunk).expect("depths chunk"),
            );
        }
        for mult in 1..=10u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("depths spawn");
            assert!(active_passives(&ctx).is_empty(), "Depths never spawns cows");
        }
    }

    for surface in [DIRT, STONE, GLASS] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "surface");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=6).enumerate() {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, surface, None);
        }
        for mult in 1..=8u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("surface");
            assert!(
                active_passives(&ctx).is_empty(),
                "non-grass surface {surface} refuses cow spawns"
            );
        }
    }
    for (label, lit, expect_spawn) in [("dark_room", false, false), ("lit_room", true, true)] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, label);
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        let mut rev = 10u64;
        for cx in 2..=6 {
            for cz in -2..=2 {
                preload_lit_indoor_grass_chunk(&mut ctx, cx, cz, rev, lit);
                rev += 1;
            }
        }
        for cx in 1..=7 {
            for cz in -3..=3 {
                if (2..=6).contains(&cx) && (-2..=2).contains(&cz) {
                    continue;
                }
                preload_surface_chunk(&mut ctx, cx, cz, rev, STONE, Some(5));
                rev += 1;
            }
        }
        let mut spawned = false;
        for mult in 1..=20u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect(label);
            if !active_passives(&ctx).is_empty() {
                spawned = true;
                break;
            }
        }
        assert_eq!(spawned, expect_spawn, "indoor grass {label}");
    }

    {
        let mut state = authority();
        let s1 = admit_session(&mut state, 1, "c1");
        let s2 = admit_session(&mut state, 2, "c2");
        let s3 = admit_session(&mut state, 3, "c3");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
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
        for mult in 1..=20u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("close");
            assert!(
                active_passives(&ctx).is_empty(),
                "no cow may spawn within 24 blocks of any active player"
            );
        }
    }

    {
        let mut max_single_tick_pack = 0usize;
        for seed_offset in 0..16u64 {
            let mut state = authority();
            let session = admit_session(&mut state, 1, "pack");
            let mut ctx = TickContext::harness(&mut state, TickBudget::full());
            ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
                .expect("player");
            let mut rev = 10u64;
            for cx in -5..=5 {
                for cz in -5..=5 {
                    preload_surface_chunk(&mut ctx, cx, cz, rev, GRASS, None);
                    rev += 1;
                }
            }
            let tick = (seed_offset + 1) * 400;
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("pack spawn");
            let count = active_passives(&ctx).len();
            assert!(count <= 4, "pack must never exceed cap 4, got {count}");
            max_single_tick_pack = max_single_tick_pack.max(count);
        }
        assert!(
            (2..=4).contains(&max_single_tick_pack),
            "expected multi-cow pack spawn in 2..=4, got max {max_single_tick_pack}"
        );
        let mut state = authority();
        let session = admit_session(&mut state, 1, "cap2");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        let mut rev = 10u64;
        for cx in -4..=3 {
            for cz in -4..=3 {
                preload_surface_chunk(&mut ctx, cx, cz, rev, GRASS, None);
                rev += 1;
            }
        }
        for mult in 1..=20u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("cap2");
            assert!(
                active_passives(&ctx).len() <= 2,
                "64 spawnable chunks must cap cows at 2"
            );
        }
        assert_eq!(active_passives(&ctx).len(), 2);
    }
}

#[test]
fn cow_never_grazes_never_home_rolls_back_and_never_far_despawns() {
    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "far-cow");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for cx in 12..=14 {
            for cz in -1..=1 {
                preload_surface_chunk(&mut ctx, cx, cz, (cx * 10 + cz + 50) as u64, GRASS, None);
            }
        }
        ctx.stage(RuleEffect::Actor(passive_actor(
            70,
            [208.5, 1.0, 8.5],
            10.0,
        )))
        .expect("far cow");
        ctx.stage(RuleEffect::Runtime(passive_runtime(
            70,
            PassiveAux::restored(),
        )))
        .expect("far cow rt");
        for tick in 1..=1050u64 {
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("far step");
        }
        assert_eq!(
            find_passive(&ctx, 70).lifecycle,
            ActorLifecycle::Active,
            "cow > 128 blocks away must never despawn"
        );
        for x in 192..240 {
            for z in -16..32 {
                assert_eq!(
                    ctx.read()
                        .block(Dimension::OVERWORLD, BlockPos::new(x, 0, z)),
                    Some(GRASS),
                    "cow must never graze grass at ({x}, 0, {z}) into dirt"
                );
            }
        }
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "herder");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        for cx in 0..=4 {
            preload_surface_chunk(&mut ctx, cx, 0, 10 + cx as u64, GRASS, None);
        }
        ctx.stage(RuleEffect::Actor(passive_actor(71, [4.5, 1.0, 8.5], 10.0)))
            .expect("herd cow");
        ctx.stage(RuleEffect::Runtime(passive_runtime(
            71,
            PassiveAux::restored(),
        )))
        .expect("herd cow rt");
        ctx.preload_inventory(ActorKey::Player(session), wheat_inventory());

        for tick in 1..=450u64 {
            let cow_pos = find_passive_body(&ctx, 71).position;
            let lure_x = (cow_pos[0] + 6.0).min(72.5);
            ctx.stage(RuleEffect::Actor(player_actor(
                session,
                1,
                [lure_x, 1.0, 8.5],
            )))
            .expect("lure player");
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("herd step");
        }
        let final_pos = find_passive_body(&ctx, 71).position;
        assert!(
            final_pos[0] > 48.0,
            "cow must follow wheat across 3+ chunks with no home rollback, ended at {final_pos:?}"
        );
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "pub-cow");
        {
            let mut ctx = TickContext::restage(&mut state, TickBudget::full());
            stage_env(&mut ctx, 1, DIFF_NORMAL, Weather::Clear);
            preload_surface_chunk(&mut ctx, 0, 0, 1, GRASS, None);
            ctx.stage(RuleEffect::Actor(player_actor(session, 1, [2.5, 1.0, 2.5])))
                .expect("player");
            ctx.stage(RuleEffect::Runtime(player_runtime(session)))
                .expect("player rt");
            ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
            ctx.stage(RuleEffect::Actor(passive_actor(72, [8.5, 1.0, 8.5], 10.0)))
                .expect("cow");
            ctx.stage(RuleEffect::Runtime(passive_runtime(
                72,
                PassiveAux::restored(),
            )))
            .expect("cow rt");
            let residents = ctx.resident_snapshot();
            drop(ctx);
            state.commit_residents(residents);
        }
        let _spawn_pub = state.advance_tick(TickBudget::full()).expect("spawn tick");
        let state_pub = state.advance_tick(TickBudget::full()).expect("state tick");
        let mut saw_state = false;
        for routed in &state_pub.events {
            if let Event::PassiveState(batch) = routed.event() {
                for record in batch.states() {
                    if record.id().get() == 72 {
                        saw_state = true;
                    }
                }
            }
        }
        assert!(saw_state, "observer must receive PassiveState for cow");
    }
}

#[test]
fn cow_panic_runs_at_2x_speed_interrupts_tempt_and_settles_after_window() {
    let mut state = authority();
    let attacker = admit_session(&mut state, 1, "slapper");
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    stage_env(&mut ctx, 100, DIFF_NORMAL, Weather::Clear);
    preload_flat_arena(&mut ctx, 6, 6, 39);

    let attacker_key = ActorKey::Player(attacker);
    let mut attacker_actor = player_actor(attacker, 1, [100.5, 40.0, 102.0]);
    attacker_actor.look = LookAngles::try_new(0.0, -0.45).expect("look");
    ctx.stage(RuleEffect::Actor(attacker_actor))
        .expect("attacker");
    let mut attacker_rt = player_runtime(attacker);
    attacker_rt.controls = Some(PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, -0.45).expect("look"),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    }));
    attacker_rt.combat = CombatRuntime::charged(0);
    ctx.stage(RuleEffect::Runtime(attacker_rt))
        .expect("attacker rt");
    ctx.preload_inventory(attacker_key, InventoryRecord::empty());

    ctx.stage(RuleEffect::Actor(passive_actor(
        80,
        [100.5, 40.0, 100.5],
        10.0,
    )))
    .expect("cow");
    let mut pre_aux = PassiveAux::restored();
    pre_aux.tempting = true;
    pre_aux.no_action_ticks = 50;
    ctx.stage(RuleEffect::Runtime(passive_runtime(80, pre_aux)))
        .expect("cow rt");

    let empty = HostileMeleeBatch::try_new(ctx.read().tick(), &[]).expect("empty");
    let combat = hostile_outcomes::advance(&mut ctx, &empty).expect("hit cow");
    assert_eq!(combat.report.applied, 1);

    let post_hit_aux = find_passive_aux(&ctx, 80);
    assert_eq!(post_hit_aux.last_hurt_tick, Some(100));
    assert_eq!(post_hit_aux.panic_target, None);
    assert_eq!(post_hit_aux.no_action_ticks, 0);

    let mut grounded = find_passive(&ctx, 80).clone();
    grounded.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([100.5, 40.0, 100.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: true,
    });
    if let ActorBody::Passive(body) = &mut grounded.body {
        body.position = [100.5, 40.0, 100.5];
        body.velocity = [0.0; 3];
        body.on_ground = true;
    }
    ctx.stage(RuleEffect::Actor(grounded)).expect("reset vel");

    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("panic tick 0");
    let aux_after = find_passive_aux(&ctx, 80);
    assert!(
        aux_after.panic_target.is_some(),
        "cow must pick a panic target within 40-tick hurt window"
    );
    assert!(
        !aux_after.tempting && aux_after.tempt_calm_down == 100,
        "entering Panic must cancel Tempt and arm 100-tick calm_down"
    );
    let p1 = find_passive_body(&ctx, 80).position;
    let first_step_dist = ((p1[0] - 100.5).powi(2) + (p1[2] - 100.5).powi(2)).sqrt();
    assert!(
        first_step_dist > 0.14,
        "Panic(2.0x) step must be ~0.16 blocks (> Tempt 0.0625), got {first_step_dist}"
    );

    for tick in 101..=220u64 {
        stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("panic run");
    }
    let settled_aux = find_passive_aux(&ctx, 80);
    assert_eq!(
        settled_aux.panic_target, None,
        "cow must settle after arriving once the 40-tick panic window expires"
    );
}

#[test]
fn cow_tempt_wheat_10_block_3d_stop_2_5_and_100_tick_calm_down() {
    let mut state = authority();
    let session = admit_session(&mut state, 1, "farmer");
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    preload_flat_arena(&mut ctx, 6, 6, 39);
    ctx.preload_inventory(ActorKey::Player(session), wheat_inventory());

    ctx.stage(RuleEffect::Actor(passive_actor(
        81,
        [100.5, 40.0, 100.5],
        10.0,
    )))
    .expect("cow");
    ctx.stage(RuleEffect::Runtime(passive_runtime(
        81,
        PassiveAux::restored(),
    )))
    .expect("cow rt");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [111.0, 40.0, 100.5],
    )))
    .expect("far wheat");
    stage_env(&mut ctx, 1, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("outside 10");
    assert!(!find_passive_aux(&ctx, 81).tempting);

    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [110.0, 40.0, 100.5],
    )))
    .expect("within 10 wheat");
    stage_env(&mut ctx, 2, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("inside 10");
    assert!(find_passive_aux(&ctx, 81).tempting);
    assert!(
        find_passive_body(&ctx, 81).position[0] > 100.5,
        "wheat at 9.5 blocks attracts cow"
    );

    ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
    stage_env(&mut ctx, 3, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("clear wheat");
    let after_clear = find_passive_aux(&ctx, 81);
    assert!(!after_clear.tempting);
    assert_eq!(after_clear.tempt_calm_down, 100);

    ctx.preload_inventory(ActorKey::Player(session), wheat_inventory());
    for step in 1..=100u64 {
        let cow_pos = find_passive_body(&ctx, 81).position;
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [cow_pos[0] + 5.0, 40.0, cow_pos[2]],
        )))
        .expect("follow during calm_down");
        stage_env(&mut ctx, 3 + step, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("calm down");
        let aux = find_passive_aux(&ctx, 81);
        assert!(
            !aux.tempting,
            "must not re-tempt during calm_down tick {step}"
        );
        assert_eq!(aux.tempt_calm_down, (100 - step) as u16);
    }
    let cow_pos = find_passive_body(&ctx, 81).position;
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [cow_pos[0] + 5.0, 40.0, cow_pos[2]],
    )))
    .expect("wheat ready");
    stage_env(&mut ctx, 104, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("re-tempt");
    assert!(
        find_passive_aux(&ctx, 81).tempting,
        "tempting resumes once 100-tick calm_down expires"
    );
}

#[test]
fn cow_water_float_stroll_avoiding_water_and_look_at_player() {
    {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let mut cow = passive_actor(90, [2.5, 42.0, 2.5], 10.0);
        cow.motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([2.5, 42.0, 2.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: false,
        });
        if let ActorBody::Passive(body) = &mut cow.body {
            body.on_ground = false;
        }
        ctx.stage(RuleEffect::Actor(cow)).expect("swimmer");
        ctx.stage(RuleEffect::Runtime(passive_runtime(
            90,
            PassiveAux::restored(),
        )))
        .expect("swimmer rt");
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
        let mut rose = false;
        for tick in 1..=20u64 {
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("float step");
            if find_passive_body(&ctx, 90).velocity[1] > 0.0 {
                rose = true;
                break;
            }
        }
        assert!(rose, "submerged cow must float upward via Float goal");
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "watcher");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        preload_flat_arena(&mut ctx, 6, 6, 39);
        for x in 102..=112 {
            for z in 90..=112 {
                let pos = BlockPos::new(x, 40, z);
                let obs = ctx.read().observation(Dimension::OVERWORLD, pos).unwrap();
                ctx.transaction()
                    .try_system(
                        SystemRule::Support,
                        vec![BlockWrite::try_new(obs, WATER_SOURCE).unwrap()],
                    )
                    .expect("flood");
            }
        }
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [90.5, 40.0, 100.5],
        )))
        .expect("watcher");
        ctx.stage(RuleEffect::Actor(passive_actor(
            91,
            [100.5, 40.0, 100.5],
            10.0,
        )))
        .expect("stroller");
        ctx.stage(RuleEffect::Runtime(passive_runtime(
            91,
            PassiveAux::restored(),
        )))
        .expect("stroller rt");
        let mut strolled_target = None;
        for tick in 1..=600u64 {
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("stroll");
            if let Some(target) = find_passive_aux(&ctx, 91).stroll_target {
                strolled_target = Some(target);
                break;
            }
        }
        let target = strolled_target.expect("active cow must start a dry stroll");
        assert_ne!(
            ctx.read().block(Dimension::OVERWORLD, target),
            Some(WATER_SOURCE),
            "Stroll::avoiding_water must never pick a water cell"
        );

        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(passive_actor(
            92,
            [100.5, 40.0, 100.5],
            10.0,
        )))
        .expect("idle-high");
        let mut high_aux = PassiveAux::restored();
        high_aux.no_action_ticks = 100;
        ctx.stage(RuleEffect::Runtime(passive_runtime(92, high_aux)))
            .expect("idle-high rt");
        for tick in 1..=400u64 {
            stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("high-idle");
            assert!(
                find_passive_aux(&ctx, 92).stroll_target.is_none(),
                "no_action_ticks >= 100 suppresses new strolls"
            );
        }
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "looker");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        preload_flat_arena(&mut ctx, 6, 6, 39);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [105.5, 40.0, 100.5],
        )))
        .expect("player within 6");
        ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
        ctx.stage(RuleEffect::Actor(passive_actor(
            93,
            [100.5, 40.0, 100.5],
            10.0,
        )))
        .expect("cow");
        ctx.stage(RuleEffect::Runtime(passive_runtime(
            93,
            PassiveAux::restored(),
        )))
        .expect("cow rt");
        let start_yaw = find_passive_body(&ctx, 93).yaw;
        stage_env(&mut ctx, 1, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("look tick");
        let body = find_passive_body(&ctx, 93);
        assert_ne!(
            body.yaw, start_yaw,
            "cow must turn toward player within 6.0"
        );
        assert_eq!(
            body.position,
            [100.5, 40.0, 100.5],
            "LookAtPlayer must not move the cow"
        );
    }
}

#[test]
fn cow_loot_drops_deterministic_one_to_three_raw_beef() {
    let mut seen_beef = [false; 4];
    let mut seen_leather = [false; 3];
    for group_start in (1..=120u64).step_by(12) {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 1_000 + group_start, DIFF_NORMAL, Weather::Clear);
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, empty_chunk()).expect("loot chunk"));
        let mut prev_len = 0usize;
        for (idx, id) in (group_start..group_start + 12).enumerate() {
            let x = (idx % 6) as f32 * 2.0 + 0.5;
            let z = (idx / 6) as f32 * 2.0 + 0.5;
            ctx.stage(RuleEffect::Actor(passive_actor(id, [x, 1.0, z], 0.0)))
                .expect("dying cow");
            ctx.stage(RuleEffect::Runtime(passive_runtime(
                id,
                PassiveAux::fresh(),
            )))
            .expect("dying cow rt");
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("cow death");
            let view = ctx.read();
            let drops = view.drops(key);
            let added = drops.len() - prev_len;
            assert!(
                (1..=2).contains(&added),
                "each cow drops beef and optional leather, got {added} stacks"
            );
            let beef = &drops[prev_len].stack;
            assert_eq!(beef.item, ITEM_RAW_BEEF);
            assert_eq!(beef.durability, 0);
            assert!(
                (1..=3).contains(&beef.count),
                "cow raw beef count must be in 1..=3, got {}",
                beef.count
            );
            seen_beef[usize::from(beef.count)] = true;
            let leather_count = if added == 2 {
                let leather = &drops[prev_len + 1].stack;
                assert_eq!(leather.item, ITEM_LEATHER);
                assert_eq!(leather.durability, 0);
                assert!(
                    (1..=2).contains(&leather.count),
                    "cow leather count must be in 1..=2, got {}",
                    leather.count
                );
                leather.count
            } else {
                0
            };
            seen_leather[usize::from(leather_count)] = true;
            prev_len = drops.len();
        }
    }
    assert_eq!(
        seen_beef,
        [false, true, true, true],
        "counts 1, 2, and 3 raw beef must all occur"
    );
    assert_eq!(
        seen_leather,
        [true, true, true],
        "counts 0, 1, and 2 leather must all occur"
    );
}

#[test]
fn chicken_spawns_alongside_cows_with_4_health_and_one_block_clearance() {
    let mut saw_cow = false;
    let mut saw_chicken = false;
    for mult in 1..=24u64 {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "farm");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        let mut rev = 10u64;
        for cx in -5..=5 {
            for cz in -5..=5 {
                preload_surface_chunk(&mut ctx, cx, cz, rev, GRASS, None);
                rev += 1;
            }
        }
        stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("pack spawn");
        let pack = active_passives(&ctx);
        if pack.is_empty() {
            continue;
        }
        let kind = pack[0].kind;
        for member in &pack {
            assert_eq!(member.kind, kind, "one pack shares one passive kind");
            match member.kind {
                0 => {
                    assert_eq!(member.health, 10.0);
                    saw_cow = true;
                }
                1 => {
                    assert_eq!(member.health, 4.0);
                    saw_chicken = true;
                }
                other => panic!("unexpected passive kind {other}"),
            }
        }
        if saw_cow && saw_chicken {
            break;
        }
    }
    assert!(saw_cow, "expected cow pack spawn across seeds");
    assert!(saw_chicken, "expected chicken pack spawn across seeds");
}

#[test]
fn chicken_tempts_on_wheat_seeds_and_ignores_wheat() {
    let mut state = authority();
    let session = admit_session(&mut state, 1, "poultry");
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    preload_flat_arena(&mut ctx, 6, 6, 39);

    ctx.stage(RuleEffect::Actor(chicken_actor(
        95,
        [100.5, 40.0, 100.5],
        4.0,
    )))
    .expect("chicken");
    ctx.stage(RuleEffect::Runtime(passive_runtime(
        95,
        PassiveAux::restored(),
    )))
    .expect("chicken rt");
    ctx.stage(RuleEffect::Actor(passive_actor(
        96,
        [100.5, 40.0, 102.5],
        10.0,
    )))
    .expect("cow");
    ctx.stage(RuleEffect::Runtime(passive_runtime(
        96,
        PassiveAux::restored(),
    )))
    .expect("cow rt");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [108.5, 40.0, 100.5],
    )))
    .expect("farmer");

    ctx.preload_inventory(ActorKey::Player(session), wheat_inventory());
    stage_env(&mut ctx, 1, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("wheat step");
    assert!(
        !find_passive_aux(&ctx, 95).tempting,
        "chicken ignores wheat"
    );
    assert!(find_passive_aux(&ctx, 96).tempting, "cow tempts on wheat");

    ctx.preload_inventory(ActorKey::Player(session), wheat_seeds_inventory());
    stage_env(&mut ctx, 2, DIFF_NORMAL, Weather::Clear);
    passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("seeds step");
    assert!(
        find_passive_aux(&ctx, 95).tempting,
        "chicken tempts on wheat seeds"
    );
    assert!(
        find_passive_body(&ctx, 95).position[0] > 100.5,
        "chicken approaches player holding wheat seeds"
    );
    assert!(
        !find_passive_aux(&ctx, 96).tempting,
        "cow ignores wheat seeds"
    );
}

#[test]
fn chicken_slow_falls_with_damped_velocity_and_zero_fall_damage() {
    let mut state = authority();
    let mut ctx = TickContext::harness(&mut state, TickBudget::full());
    preload_flat_arena(&mut ctx, 6, 6, 39);

    let mut chicken = chicken_actor(97, [100.5, 52.0, 100.5], 4.0);
    chicken.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([100.5, 52.0, 100.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: false,
    });
    if let ActorBody::Passive(body) = &mut chicken.body {
        body.on_ground = false;
    }
    let mut cow = passive_actor(98, [102.5, 52.0, 100.5], 10.0);
    cow.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([102.5, 52.0, 100.5]).unwrap(),
        velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
        on_ground: false,
    });
    if let ActorBody::Passive(body) = &mut cow.body {
        body.on_ground = false;
    }
    ctx.stage(RuleEffect::Actor(chicken)).expect("chicken");
    ctx.stage(RuleEffect::Runtime(passive_runtime(
        97,
        PassiveAux::restored(),
    )))
    .expect("chicken rt");
    ctx.stage(RuleEffect::Actor(cow)).expect("cow");
    ctx.stage(RuleEffect::Runtime(passive_runtime(
        98,
        PassiveAux::restored(),
    )))
    .expect("cow rt");

    for tick in 1..=8u64 {
        stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("fall step");
    }
    let chicken_mid = find_passive_body(&ctx, 97);
    let cow_mid = find_passive_body(&ctx, 98);
    assert!(
        chicken_mid.position[1] > cow_mid.position[1] + 1.0,
        "chicken must descend slower than cow: chicken_y={}, cow_y={}",
        chicken_mid.position[1],
        cow_mid.position[1]
    );
    assert!(
        chicken_mid.velocity[1] < 0.0 && chicken_mid.velocity[1] > cow_mid.velocity[1],
        "chicken downward velocity must be damped by 0.6x: chicken_vy={}, cow_vy={}",
        chicken_mid.velocity[1],
        cow_mid.velocity[1]
    );

    for tick in 9..=220u64 {
        stage_env(&mut ctx, tick, DIFF_NORMAL, Weather::Clear);
        passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("land step");
    }
    let landed = find_passive(&ctx, 97);
    assert!(landed.motion.on_ground(), "chicken lands on arena floor");
    assert_eq!(
        landed.survival.health(),
        4,
        "chicken takes zero fall damage after a 12-block drop"
    );
    assert_eq!(find_passive_body(&ctx, 97).health, 4.0);
}

#[test]
fn chicken_loot_drops_deterministic_zero_to_two_feathers() {
    let mut seen = [false; 3];
    for group_start in (1..=120u64).step_by(20) {
        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        stage_env(&mut ctx, 2_000 + group_start, DIFF_NORMAL, Weather::Clear);
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, empty_chunk()).expect("loot chunk"));
        let mut prev_len = 0usize;
        for (idx, id) in (group_start..group_start + 20).enumerate() {
            let x = (idx % 8) as f32 * 2.0 + 0.5;
            let z = (idx / 8) as f32 * 2.0 + 0.5;
            ctx.stage(RuleEffect::Actor(chicken_actor(id, [x, 1.0, z], 0.0)))
                .expect("dying chicken");
            ctx.stage(RuleEffect::Runtime(passive_runtime(
                id,
                PassiveAux::fresh(),
            )))
            .expect("dying chicken rt");
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("chicken death");
            assert_eq!(find_passive(&ctx, id).lifecycle, ActorLifecycle::Dead);
            let view = ctx.read();
            let drops = view.drops(key);
            if drops.len() == prev_len {
                seen[0] = true;
            } else {
                assert_eq!(drops.len(), prev_len + 1);
                let stack = &drops[prev_len].stack;
                prev_len = drops.len();
                assert_eq!(stack.item, ITEM_FEATHER);
                assert_eq!(stack.durability, 0);
                assert!(
                    (1..=2).contains(&stack.count),
                    "chicken feather stack must be 1..=2, got {}",
                    stack.count
                );
                seen[usize::from(stack.count)] = true;
            }
        }
    }
    assert_eq!(
        seen,
        [true, true, true],
        "counts 0, 1, and 2 feathers must all occur"
    );
}

fn preload_biome_surface_chunk(
    ctx: &mut TickContext<'_>,
    cx: i32,
    cz: i32,
    rev: u64,
    surface: u16,
    biome: domain::BiomeId,
) {
    let mut chunk = empty_chunk();
    chunk.biomes = storage::uniform_biome_sections(biome.get());
    for rx in 0..16 {
        for rz in 0..16 {
            set_cell(
                &mut chunk,
                BlockPos::new(cx * 16 + rx, 0, cz * 16 + rz),
                surface,
            );
        }
    }
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(cx, cz),
    };
    ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, rev, chunk).expect("biome chunk"));
}

#[test]
fn hostile_spawning_follows_persisted_biome_weights() {
    const CREEPER: u8 = 2;
    let sample_counts = |biome: domain::BiomeId| -> (usize, usize, usize) {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "hostile-biome");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=7).enumerate() {
            preload_biome_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, biome);
        }
        let (mut walkers, mut throwers, mut creepers) = (0usize, 0usize, 0usize);
        for offset in 0..400u64 {
            stage_env(&mut ctx, 18_000 + offset, DIFF_NORMAL, Weather::Clear);
            hostile_actors::run(&mut ctx, call(RulePhase::HostileMotion)).expect("hostile spawn");
            for mob in active_hostiles(&ctx) {
                match mob.kind {
                    NIGHTWALKER => walkers += 1,
                    BONE_THROWER => throwers += 1,
                    CREEPER => creepers += 1,
                    other => panic!("unexpected hostile kind {other}"),
                }
                let mut dead = find_hostile(&ctx, mob.id).clone();
                dead.lifecycle = ActorLifecycle::Dead;
                ctx.stage(RuleEffect::Actor(dead)).expect("retire mob");
            }
        }
        (walkers, throwers, creepers)
    };

    let (desert_walkers, desert_throwers, desert_creepers) = sample_counts(domain::BiomeId::DESERT);
    let (snowy_walkers, snowy_throwers, snowy_creepers) =
        sample_counts(domain::BiomeId::SNOWY_PLAINS);
    let desert_total = desert_walkers + desert_throwers + desert_creepers;
    let snowy_total = snowy_walkers + snowy_throwers + snowy_creepers;
    assert!(
        desert_total >= 80,
        "expected >= 80 desert spawns, got {desert_total}"
    );
    assert!(
        snowy_total >= 80,
        "expected >= 80 snowy spawns, got {snowy_total}"
    );
    assert!(
        desert_walkers > desert_throwers && desert_throwers > 0 && desert_creepers > 0,
        "desert 50/25/25 weights should favor nightwalkers and spawn creepers: walkers={desert_walkers} throwers={desert_throwers} creepers={desert_creepers}"
    );
    assert!(
        snowy_throwers > snowy_walkers && snowy_walkers > 0 && snowy_creepers > 0,
        "snowy plains 25/50/25 weights should favor bone throwers and spawn creepers: walkers={snowy_walkers} throwers={snowy_throwers} creepers={snowy_creepers}"
    );
    assert!(
        desert_walkers * snowy_total > snowy_walkers * desert_total,
        "desert walker share ({desert_walkers}/{desert_total}) must exceed snowy plains ({snowy_walkers}/{snowy_total})"
    );
}

#[test]
fn passive_spawning_enforces_biome_species_pack_bounds_and_boundaries() {
    for empty_biome in [
        domain::BiomeId::DESERT,
        domain::BiomeId::OCEAN,
        domain::BiomeId::BEACH,
    ] {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "empty-biome");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=6).enumerate() {
            preload_biome_surface_chunk(&mut ctx, cx, 0, 10 + idx as u64, GRASS, empty_biome);
        }
        for mult in 1..=40u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("empty biome spawn");
            assert!(
                active_passives(&ctx).is_empty(),
                "{empty_biome:?} must never spawn passive mobs even on sunlit grass"
            );
        }
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "snowy-biome");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=6).enumerate() {
            preload_biome_surface_chunk(
                &mut ctx,
                cx,
                0,
                10 + idx as u64,
                GRASS,
                domain::BiomeId::SNOWY_PLAINS,
            );
        }
        let mut packs = 0usize;
        for mult in 1..=40u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("snowy spawn");
            let spawned = active_passives(&ctx);
            if !spawned.is_empty() {
                packs += 1;
                assert!(
                    (1..=2).contains(&spawned.len()),
                    "snowy plains cow pack must stay in 1..=2, got {}",
                    spawned.len()
                );
                for animal in spawned {
                    assert_eq!(animal.kind, 0, "snowy plains spawns only cows");
                    let mut dead = find_passive(&ctx, animal.id).clone();
                    dead.lifecycle = ActorLifecycle::Dead;
                    ctx.stage(RuleEffect::Actor(dead)).expect("retire passive");
                }
            }
        }
        assert!(packs >= 10, "expected >= 10 snowy packs, got {packs}");
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "plains-biome");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        for (idx, cx) in (2..=6).enumerate() {
            preload_biome_surface_chunk(
                &mut ctx,
                cx,
                0,
                10 + idx as u64,
                GRASS,
                domain::BiomeId::PLAINS,
            );
        }
        let (mut cows, mut chickens) = (0usize, 0usize);
        for mult in 1..=40u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("plains spawn");
            for animal in active_passives(&ctx) {
                match animal.kind {
                    0 => cows += 1,
                    1 => chickens += 1,
                    other => panic!("unexpected passive kind {other}"),
                }
                let mut dead = find_passive(&ctx, animal.id).clone();
                dead.lifecycle = ActorLifecycle::Dead;
                ctx.stage(RuleEffect::Actor(dead)).expect("retire passive");
            }
        }
        assert!(
            cows > 0 && chickens > 0,
            "plains spawns both cows ({cows}) and chickens ({chickens})"
        );
    }

    {
        let mut state = authority();
        let session = admit_session(&mut state, 1, "boundary-biome");
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        ctx.stage(RuleEffect::Actor(player_actor(session, 1, [0.5, 1.0, 0.5])))
            .expect("player");
        preload_biome_surface_chunk(&mut ctx, 2, 0, 10, GRASS, domain::BiomeId::PLAINS);
        for (idx, (cx, cz)) in [(3, 0), (2, -1), (2, 1), (3, -1), (3, 1)]
            .into_iter()
            .enumerate()
        {
            preload_biome_surface_chunk(
                &mut ctx,
                cx,
                cz,
                20 + idx as u64,
                GRASS,
                domain::BiomeId::DESERT,
            );
        }
        let mut plains_spawned = 0usize;
        for mult in 1..=60u64 {
            stage_env(&mut ctx, mult * 400, DIFF_NORMAL, Weather::Clear);
            passives::run(&mut ctx, call(RulePhase::PassiveStepDeaths)).expect("boundary spawn");
            for animal in active_passives(&ctx) {
                let bx = animal.position[0].floor() as i32;
                let bz = animal.position[2].floor() as i32;
                assert!(
                    (32..48).contains(&bx) && (0..16).contains(&bz),
                    "pack member spilled into desert chunk at ({bx}, {bz})"
                );
                plains_spawned += 1;
                let mut dead = find_passive(&ctx, animal.id).clone();
                dead.lifecycle = ActorLifecycle::Dead;
                ctx.stage(RuleEffect::Actor(dead)).expect("retire passive");
            }
        }
        assert!(
            plains_spawned > 0,
            "plains anchor chunk should spawn passives"
        );
    }
}
