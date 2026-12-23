//! Passive lifecycle replay: Horizon `5c0aadc` cow spawn admission, thick-snow
//! native displacement under wheat temptation, temptation boundaries, restore
//! admission, and atomic beef death settlement.

use domain::blocks::{AIR, GRASS, SNOW_LAYER_1, SNOW_LAYER_4};
const SNOW_LAYER_2: u16 = SNOW_LAYER_1 + 1;
const SNOW_LAYER_3: u16 = SNOW_LAYER_1 + 2;
use domain::items::{ITEM_RAW_BEEF, ITEM_WHEAT};
use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    PassiveId, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::*;
use server::core::world::ReadyChunk;
use server::rules::passives as provider;
use server::state::{AuthorityState, TickContext};
use storage::{
    Chunk, ContainerSnapshot, ItemStack, PassiveMob, PlayerLocation, PlayerSave, StorageKind,
};

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        0,
    )
    .expect("authority")
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn harness_context(authority: &mut AuthorityState) -> TickContext<'_> {
    TickContext::harness(authority, TickBudget::full())
}

fn environment(world_time: u64) -> EnvironmentState {
    EnvironmentState {
        seed: 0,
        next_tick: world_time,
        world_time,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn overworld_key(pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    BlockObservation::try_new(overworld_key(pos), 1, 1, pos, block).expect("block observation")
}

fn stage_room(context: &mut TickContext<'_>, x0: i32, x1: i32, z0: i32, z1: i32, top: i32) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in 1..=top {
                context.preload_block(observation(BlockPos::new(x, y, z), AIR));
            }
        }
    }
    for x in x0..=x1 {
        for z in z0..=z1 {
            context.preload_block(observation(BlockPos::new(x, 0, z), GRASS));
        }
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn player_actor(session: SessionKey, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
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
        })
        .expect("survival"),
        ActorBody::Player(PlayerSave {
            player_id: storage::PlayerId::from_bytes(uuid(1)),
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
            respawn_position: [0.0, 0.0, 0.0],
            respawn_dimension: 0,
            armor: [ItemStack::default(); 4],
        }),
    )
    .expect("player actor")
}

fn passive_key(id: u64) -> ActorKey {
    ActorKey::Passive(PassiveId::try_new(id).expect("passive id"))
}

fn passive_actor(
    id: u64,
    position: [f32; 3],
    yaw: f32,
    health: u8,
    lifecycle: ActorLifecycle,
) -> ActorRecord {
    ActorRecord::try_new(
        passive_key(id),
        lifecycle,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(yaw, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .expect("survival"),
        ActorBody::Passive(PassiveMob {
            id,
            dimension: 0,
            position,
            velocity: [0.0; 3],
            on_ground: true,
            yaw,
            health: f32::from(health),
        }),
    )
    .expect("passive actor")
}

fn passive_runtime(id: u64, aux: PassiveAux) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: passive_key(id),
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
        aux: ActorAux::Passive(aux),
    }
}

fn wheat_inventory(count: u8) -> InventoryRecord {
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = ItemStack {
        item: ITEM_WHEAT,
        count,
        durability: 0,
    };
    inventory
}

fn passive_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::PassiveStepDeaths,
        actor: None,
        command: None,
        internal: None,
    }
}

fn aux_of(context: &TickContext<'_>, id: u64) -> PassiveAux {
    let ActorAux::Passive(aux) = context
        .read()
        .runtime(passive_key(id))
        .expect("runtime")
        .aux
    else {
        panic!("passive aux");
    };
    aux
}

fn active_passive_ids(context: &TickContext<'_>) -> Vec<u64> {
    context
        .read()
        .actors()
        .iter()
        .filter(|actor| {
            matches!(actor.key, ActorKey::Passive(_)) && actor.lifecycle == ActorLifecycle::Active
        })
        .map(|actor| match actor.key {
            ActorKey::Passive(id) => id.get(),
            _ => unreachable!("filtered above"),
        })
        .collect()
}

fn horizontal_dist_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    dx * dx + dz * dz
}

fn normalize_yaw(yaw: f32) -> f32 {
    let mut normalized = (f64::from(yaw) + std::f64::consts::PI) % (2.0 * std::f64::consts::PI);
    if normalized < 0.0 {
        normalized += 2.0 * std::f64::consts::PI;
    }
    (normalized - std::f64::consts::PI) as f32
}

fn turn_yaw_toward(current: f32, want: f32, max_step: f32) -> f32 {
    let delta = normalize_yaw(want - current);
    if delta > max_step {
        return normalize_yaw(current + max_step);
    }
    if delta < -max_step {
        return normalize_yaw(current - max_step);
    }
    want
}

fn yaw_to_point(dx: f32, dz: f32) -> f32 {
    normalize_yaw((f64::from(-dx)).atan2(f64::from(-dz)) as f32)
}

fn empty_chunk_data() -> Chunk {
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

fn preload_grass_chunk(context: &mut TickContext<'_>, cx: i32, cz: i32, rev: u64) {
    let mut chunk = empty_chunk_data();
    for rx in 0..16 {
        for rz in 0..16 {
            set_cell(
                &mut chunk,
                BlockPos::new(cx * 16 + rx, 0, cz * 16 + rz),
                GRASS,
            );
        }
    }
    context.preload_ready_chunk(
        ReadyChunk::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(cx, cz),
            },
            1,
            rev,
            chunk,
        )
        .expect("grass chunk"),
    );
}

fn preload_empty(context: &mut TickContext<'_>, x: i32, z: i32) {
    context.preload_ready_chunk(
        ReadyChunk::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(x, z),
            },
            1,
            1,
            empty_chunk_data(),
        )
        .expect("ready chunk"),
    );
}

fn drop_stacks(context: &TickContext<'_>, key: ChunkKey) -> Vec<ItemStack> {
    context
        .read()
        .drops(key)
        .iter()
        .map(|record| record.stack)
        .collect()
}

fn fill_chunk(context: &mut TickContext<'_>, key: ChunkKey) {
    let tick = context.read().tick();
    for cell in 0..32 {
        let batch = DropBatch::try_new(
            DropSource::Death {
                actor: passive_key(1),
                tick,
            },
            key.dimension,
            FiniteVec3::try_new([
                (key.pos.x() * 16 + (cell % 8)) as f32 + 0.5,
                70.5,
                (key.pos.z() * 16 + (cell / 8)) as f32 + 0.5,
            ])
            .expect("cell center"),
            vec![ItemStack {
                item: 1,
                count: 1,
                durability: 0,
            }],
            5,
        )
        .expect("fill batch");
        context.stage(RuleEffect::Drops(batch)).expect("fill stage");
    }
    assert_eq!(drop_stacks(context, key).len(), 32, "the chunk must fill");
}

struct SnowScene {
    grounded: bool,
    stationary: bool,
    support: u16,
    initial_foot: u16,
}

/// Thick Snow (`SNOW_LAYER_3` and `SNOW_LAYER_4`) under the cow's foot consumes
/// the shared snow tuning inside the native motion pass while wheat temptation
/// drives the pursuit at Horizon's `1.25x` cow tempt speed.
fn assert_motion_snow_case(scene: SnowScene, foot: u16, want_z: f32, want_vz: f32) {
    let cow = 21u64;
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    stage_room(&mut context, 0, 5, -7, 5, 3);
    let foot_cell = BlockPos::new(2, 1, 2);
    let support_cell = BlockPos::new(2, 0, 2);
    if scene.support != GRASS {
        context.preload_block(observation(support_cell, scene.support));
    }
    if scene.initial_foot != AIR {
        context.preload_block(observation(foot_cell, scene.initial_foot));
    }
    if foot != scene.initial_foot {
        let observed = context
            .read()
            .observation(Dimension::OVERWORLD, foot_cell)
            .expect("ready foot observation");
        let write = BlockWrite::try_new(observed, foot).expect("foot block write");
        let outcome = context
            .transaction()
            .try_system(SystemRule::Support, vec![write])
            .expect("support system write");
        assert_eq!(outcome.changed.len(), 1);
    }
    let mut prepared = passive_actor(cow, [2.5, 1.0, 2.5], 0.0, 10, ActorLifecycle::Active);
    prepared.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([2.5, 1.0, 2.5]).expect("position"),
        velocity: FiniteVec3::try_new([0.0; 3]).expect("velocity"),
        on_ground: scene.grounded,
    });
    {
        let ActorBody::Passive(body) = &mut prepared.body else {
            panic!("passive body");
        };
        body.velocity = [0.0; 3];
        body.on_ground = scene.grounded;
    }
    context
        .stage(RuleEffect::Actor(prepared.clone()))
        .expect("cow");
    context
        .stage(RuleEffect::Runtime(passive_runtime(
            cow,
            PassiveAux::restored(),
        )))
        .expect("cow runtime");
    let holder = if scene.stationary {
        [2.5, 1.0, 1.5]
    } else {
        [2.5, 1.0, -5.5]
    };
    context
        .stage(RuleEffect::Actor(player_actor(session, holder)))
        .expect("player");
    context.preload_inventory(ActorKey::Player(session), wheat_inventory(5));
    let environment = context.read().environment().cloned();
    let player = context
        .read()
        .actors()
        .iter()
        .find(|actor| matches!(actor.key, ActorKey::Player(_)))
        .cloned()
        .expect("player record");
    let inventory = context.read().inventory(ActorKey::Player(session)).cloned();
    let foot_observed = context.read().observation(Dimension::OVERWORLD, foot_cell);
    let support_observed = context
        .read()
        .observation(Dimension::OVERWORLD, support_cell);
    let events = context.events().to_vec();

    provider::run(&mut context, passive_call()).expect("snow motion tick");

    let next = context.read().actor(passive_key(cow)).expect("cow").clone();
    let position = next.motion.position().get();
    let velocity = next.motion.velocity().get();
    assert_eq!(position[0], 2.5, "foot {foot}");
    assert_eq!(position[1], 1.0, "foot {foot}");
    assert_eq!(
        next.motion.on_ground(),
        scene.grounded && scene.support == GRASS
    );
    assert!(
        (position[2] - want_z).abs() < 1e-5,
        "foot {foot}: z {}",
        position[2]
    );
    assert!(
        (velocity[2] - want_vz).abs() < 1e-6,
        "foot {foot}: vz {}",
        velocity[2]
    );
    assert_eq!(next.look.yaw(), 0.0);
    assert_eq!(next.key, prepared.key);
    assert_eq!(next.lifecycle, ActorLifecycle::Active);
    assert_eq!(next.survival, prepared.survival);
    let ActorBody::Passive(body) = &next.body else {
        panic!("passive body");
    };
    let ActorBody::Passive(want) = &prepared.body else {
        panic!("passive body");
    };
    assert_eq!(body.id, want.id);
    assert_eq!(body.health, want.health);
    assert_eq!(body.position, position);
    assert_eq!(body.velocity, velocity);
    assert_eq!(body.on_ground, next.motion.on_ground());
    assert_eq!(body.yaw, 0.0);
    assert!(aux_of(&context, cow).tempting, "tempting engages on wheat");
    assert_eq!(
        context
            .read()
            .actors()
            .iter()
            .find(|actor| matches!(actor.key, ActorKey::Player(_)))
            .cloned(),
        Some(player),
        "the unrelated player record is unchanged"
    );
    assert_eq!(
        context.read().inventory(ActorKey::Player(session)).cloned(),
        inventory,
        "temptation consumes no wheat"
    );
    assert_eq!(context.read().environment(), environment.as_ref());
    assert_eq!(
        context.read().observation(Dimension::OVERWORLD, foot_cell),
        foot_observed,
        "the borrowed foot cell is unchanged"
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, support_cell),
        support_observed,
        "the support cell is unchanged"
    );
    assert_eq!(context.events(), events);
}

fn assert_motion_snow_native_displacement(foot: u16, want_z: f32, want_vz: f32) {
    assert_motion_snow_case(
        SnowScene {
            grounded: true,
            stationary: false,
            support: GRASS,
            initial_foot: AIR,
        },
        foot,
        want_z,
        want_vz,
    );
}

// Under Horizon Cow Tempt(1.25): eff = 0.20 * 1.25 = 0.25,
// disp = -0.1 * (0.25^2 / 0.098) * 0.98 * snow_scale = -0.0625 * snow_scale;
// post-drag vz = disp * 0.6 * 0.91 = disp * 0.546.
#[test]
fn motion_snow_thick_native_displacement() {
    for (foot, want_z, want_vz) in [
        (SNOW_LAYER_1, 2.437_5, -0.034_125),
        (SNOW_LAYER_2, 2.437_5, -0.034_125),
        (SNOW_LAYER_3, 2.456_25, -0.023_887_5),
        (SNOW_LAYER_4, 2.456_25, -0.023_887_5),
        (AIR, 2.437_5, -0.034_125),
    ] {
        assert_motion_snow_native_displacement(foot, want_z, want_vz);
    }
    for foot in [AIR, SNOW_LAYER_3, SNOW_LAYER_4] {
        assert_motion_snow_case(
            SnowScene {
                grounded: false,
                stationary: false,
                support: GRASS,
                initial_foot: AIR,
            },
            foot,
            2.480_4,
            -0.017_836,
        );
        assert_motion_snow_case(
            SnowScene {
                grounded: true,
                stationary: true,
                support: GRASS,
                initial_foot: AIR,
            },
            foot,
            2.5,
            0.0,
        );
    }
    for support in [AIR, SNOW_LAYER_3, SNOW_LAYER_4] {
        assert_motion_snow_case(
            SnowScene {
                grounded: true,
                stationary: false,
                support,
                initial_foot: AIR,
            },
            AIR,
            2.437_5,
            -0.034_125,
        );
    }
    assert_motion_snow_case(
        SnowScene {
            grounded: true,
            stationary: false,
            support: GRASS,
            initial_foot: SNOW_LAYER_3,
        },
        AIR,
        2.437_5,
        -0.034_125,
    );
    assert_motion_snow_case(
        SnowScene {
            grounded: true,
            stationary: false,
            support: GRASS,
            initial_foot: AIR,
        },
        SNOW_LAYER_4,
        2.456_25,
        -0.023_887_5,
    );
}

#[test]
fn motion_snow_isolated_87() {
    assert_motion_snow_native_displacement(SNOW_LAYER_3, 2.456_25, -0.023_887_5);
}

#[test]
fn motion_snow_isolated_88() {
    assert_motion_snow_native_displacement(SNOW_LAYER_4, 2.456_25, -0.023_887_5);
}

#[test]
fn tempt_10_stop_2_5_and_no_grazing() {
    let cow = 21u64;
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    stage_room(&mut context, 0, 14, 0, 5, 3);
    context
        .stage(RuleEffect::Actor(passive_actor(
            cow,
            [2.5, 1.0, 2.5],
            0.0,
            10,
            ActorLifecycle::Active,
        )))
        .expect("cow");
    context
        .stage(RuleEffect::Runtime(passive_runtime(
            cow,
            PassiveAux::restored(),
        )))
        .expect("cow runtime");
    // Wheat held at exactly 10.0 blocks (Horizon Tempt radius).
    context
        .stage(RuleEffect::Actor(player_actor(session, [12.5, 1.0, 2.5])))
        .expect("player");
    context.preload_inventory(ActorKey::Player(session), wheat_inventory(5));
    let call = passive_call();
    provider::run(&mut context, call).expect("tempt advance");
    let view = context.read();
    let cow_record = view.actor(passive_key(cow)).expect("cow");
    let after = horizontal_dist_sq(cow_record.motion.position().get(), [12.5, 1.0, 2.5]);
    assert!(after < 100.0, "wheat at exactly 10 blocks closes distance");
    for step in 2..=25u64 {
        context
            .stage(RuleEffect::Environment(environment(step)))
            .expect("env");
        provider::run(&mut context, call).expect("pursuit advance");
    }
    let view = context.read();
    let cow_record = view.actor(passive_key(cow)).expect("cow");
    let settled = horizontal_dist_sq(cow_record.motion.position().get(), [12.5, 1.0, 2.5]);
    assert!(
        settled < 100.0 - 20.0,
        "sustained pursuit closes significant distance"
    );
    assert_eq!(
        view.inventory(ActorKey::Player(session))
            .expect("inventory")
            .slots[0]
            .count,
        5,
        "temptation consumes no wheat"
    );
    assert_eq!(active_passive_ids(&context), vec![cow]);

    // Inside 2.5 blocks (strict `< 2.5`): displacement freezes while bounded turn converges.
    context
        .stage(RuleEffect::Actor(passive_actor(
            cow,
            [2.5, 1.0, 2.5],
            0.0,
            10,
            ActorLifecycle::Active,
        )))
        .expect("cow reset");
    context
        .stage(RuleEffect::Runtime(passive_runtime(
            cow,
            PassiveAux::restored(),
        )))
        .expect("cow runtime reset");
    context
        .stage(RuleEffect::Actor(player_actor(session, [4.5, 1.0, 2.5])))
        .expect("holder moved inside 2.5");
    let want = yaw_to_point(2.0, 0.0);
    provider::run(&mut context, call).expect("stop advance");
    let view = context.read();
    let cow_record = view.actor(passive_key(cow)).expect("cow");
    assert_eq!(
        cow_record.motion.position().get(),
        [2.5, 1.0, 2.5],
        "inside 2.5 blocks freezes displacement at zero approach velocity"
    );
    let turned = turn_yaw_toward(0.0, want, 0.2);
    assert_ne!(turned, 0.0, "the stopped cow still turns toward the holder");
    assert_eq!(cow_record.look.yaw(), turned, "the turn is bounded by 0.2");
    for step in 26..=33u64 {
        context
            .stage(RuleEffect::Environment(environment(step)))
            .expect("env");
        provider::run(&mut context, call).expect("turn advance");
    }
    let view = context.read();
    let cow_record = view.actor(passive_key(cow)).expect("cow");
    assert_eq!(
        cow_record.look.yaw(),
        want,
        "the bounded turn converges exactly on the holder"
    );
    assert_eq!(
        cow_record.motion.position().get(),
        [2.5, 1.0, 2.5],
        "convergence never displaces the stopped cow"
    );
    assert_eq!(
        view.observation(Dimension::OVERWORLD, BlockPos::new(2, 0, 2))
            .expect("floor")
            .block,
        GRASS,
        "cow never grazes grass into dirt"
    );
}

#[test]
fn resident_32_33_and_restore_transient() {
    // 1. Clean world spawns at least one cow on a 400-tick boundary, fresh skip holds pose.
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Actor(player_actor(session, [0.5, 1.0, 0.5])))
        .expect("anchor");
    for (idx, cx) in (2..=6).enumerate() {
        preload_grass_chunk(&mut context, cx, 0, 10 + idx as u64);
    }
    let call = passive_call();
    context
        .stage(RuleEffect::Environment(environment(400)))
        .expect("environment");
    let report = provider::run(&mut context, call).expect("spawn advance");
    let spawned_ids = active_passive_ids(&context);
    assert!(
        !spawned_ids.is_empty(),
        "400-tick cadence spawns on sunlit grass chunks"
    );
    for id in &spawned_ids {
        let spawned = context.read().actor(passive_key(*id)).expect("spawned");
        assert_eq!(spawned.survival.health(), 10);
        let ActorBody::Passive(body) = &spawned.body else {
            panic!("passive body");
        };
        assert_eq!(body.health, 10.0);
        assert!(
            !aux_of(&context, *id).fresh,
            "fresh skip flag clears on spawn tick"
        );
    }
    assert_eq!(report.rejected, 0);

    // 2. Global cap 32 refuses a 33rd resident while a dead record stays dead.
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(400)))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(session, [0.5, 1.0, 0.5])))
        .expect("anchor");
    for (idx, cx) in (2..=6).enumerate() {
        preload_grass_chunk(&mut context, cx, 0, 10 + idx as u64);
    }
    for id in 1..=32u64 {
        let position = [1000.0 + id as f32, 1.0, 0.5];
        context
            .stage(RuleEffect::Actor(passive_actor(
                id,
                position,
                0.0,
                10,
                ActorLifecycle::Active,
            )))
            .expect("resident");
        context
            .stage(RuleEffect::Runtime(passive_runtime(
                id,
                PassiveAux::restored(),
            )))
            .expect("resident runtime");
    }
    context
        .stage(RuleEffect::Actor(passive_actor(
            40,
            [2000.5, 1.0, 0.5],
            0.0,
            0,
            ActorLifecycle::Dead,
        )))
        .expect("dead record");
    let dead_before = context.read().actor(passive_key(40)).cloned();
    let report = provider::run(&mut context, call).expect("capped advance");
    assert_eq!(
        active_passive_ids(&context),
        (1..=32).collect::<Vec<u64>>(),
        "the 33rd resident is refused at the global cap"
    );
    assert_eq!(
        context.read().actor(passive_key(40)),
        dead_before.as_ref(),
        "a dead record is not resurrected, moved or re-settled"
    );
    assert_eq!(report.examined, 32);
    assert_eq!(report.rejected, 0);

    // 3. Runtime-less restored resident is admitted with zeroed PassiveAux defaults.
    let restored = 31u64;
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    stage_room(&mut context, 1, 4, 1, 4, 2);
    context
        .stage(RuleEffect::Actor(passive_actor(
            restored,
            [2.5, 1.0, 2.5],
            0.0,
            10,
            ActorLifecycle::Active,
        )))
        .expect("restored body");
    let report = provider::run(&mut context, call).expect("restore advance");
    let aux = aux_of(&context, restored);
    assert_eq!(aux.last_hurt_tick, None);
    assert_eq!(aux.panic_target, None);
    assert_eq!(aux.tempt_calm_down, 0);
    assert!(!aux.tempting);
    assert!(!aux.fresh);
    assert_eq!(
        context
            .read()
            .actor(passive_key(restored))
            .expect("cow")
            .lifecycle,
        ActorLifecycle::Active
    );
    assert_eq!(report.examined, 1);
    assert_eq!(report.rejected, 0);
}

fn dying_cow(context: &mut TickContext<'_>, id: u64, position: [f32; 3]) {
    context
        .stage(RuleEffect::Actor(passive_actor(
            id,
            position,
            0.0,
            0,
            ActorLifecycle::Active,
        )))
        .expect("dying cow");
    context
        .stage(RuleEffect::Runtime(passive_runtime(
            id,
            PassiveAux::fresh(),
        )))
        .expect("dying runtime");
}

#[test]
fn passive_death_stages_beef_and_dead_atomically() {
    let id = 31u64;
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    preload_empty(&mut context, 0, 0);
    dying_cow(&mut context, id, [0.5, 1.0, 0.5]);
    let report = provider::run(&mut context, passive_call()).expect("death advance");
    let view = context.read();
    let record = view.actor(passive_key(id)).expect("dead cow");
    assert_eq!(record.lifecycle, ActorLifecycle::Dead);
    assert_eq!(record.survival.health(), 0);
    let stacks = drop_stacks(
        &context,
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
    );
    assert_eq!(stacks.len(), 1);
    assert_eq!(stacks[0].item, ITEM_RAW_BEEF);
    assert!((1..=3).contains(&stacks[0].count));
    assert_eq!(stacks[0].durability, 0);
    assert_eq!(report.rejected, 0);
    assert!(context.events().is_empty());
}

#[test]
fn passive_all_chunks_full_omits_loot_but_completes_death() {
    let id = 31u64;
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    let home = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    preload_empty(&mut context, 0, 0);
    fill_chunk(&mut context, home);
    dying_cow(&mut context, id, [0.5, 1.0, 0.5]);
    let report = provider::run(&mut context, passive_call()).expect("death advance");
    assert_eq!(
        context
            .read()
            .actor(passive_key(id))
            .expect("dead cow")
            .lifecycle,
        ActorLifecycle::Dead
    );
    assert_eq!(drop_stacks(&context, home).len(), 32);
    assert_eq!(report.rejected, 0);
}

#[test]
fn passive_below_min_death_stays_lootless() {
    let id = 31u64;
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(1)))
        .expect("environment");
    preload_empty(&mut context, 0, 0);
    dying_cow(&mut context, id, [0.5, -100.0, 0.5]);
    provider::run(&mut context, passive_call()).expect("death advance");
    assert_eq!(
        context
            .read()
            .actor(passive_key(id))
            .expect("dead cow")
            .lifecycle,
        ActorLifecycle::Dead
    );
    assert!(
        drop_stacks(
            &context,
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, 0),
            }
        )
        .is_empty()
    );
}
