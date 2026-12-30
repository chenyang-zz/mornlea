use domain::{
    BlockPos, ChunkPos, Dimension, DropId, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    Season, SurvivalState, SurvivalStateParts, Weather, WorldState, WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, BlockWrite, ChunkKey, DropRecord,
    EnvironmentState, FixtureState, PhaseReport, RuleCall, RuleEffect, RulePhase, RuleTunables,
    ServerLimits, SessionKey, SleepState, SystemRule, TickBudget, TransportKind, WorkState,
};
use server::core::world::ReadyChunk;
use server::rules::crops as provider;
use server::state::{AuthorityState, TickContext};
use storage::{Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind};

const AIR: u16 = 0;
const DIRT: u16 = 3;
const FARMLAND_DRY: u16 = 35;
const FARMLAND_WET: u16 = 36;
const WHEAT_MATURE: u16 = 44;

const DROPS_PER_CHUNK: usize = 32;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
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

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn player_body(position: [f32; 3]) -> PlayerSave {
    PlayerSave {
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
        armor: std::array::from_fn(|_| ItemStack::default()),
    }
}

fn player_actor(session: SessionKey, position: [f32; 3], on_ground: bool) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
            on_ground,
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
        ActorBody::Player(player_body(position)),
    )
    .expect("player actor")
}

fn world() -> WorldState {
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

fn environment() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn ready_chunk(cells: &[(BlockPos, u16)]) -> ReadyChunk {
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
    ReadyChunk::try_new(
        chunk_key(cells[0].0),
        1,
        1,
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
        },
    )
    .expect("ready chunk")
}

fn landing_context<'a>(
    authority: &'a mut AuthorityState,
    sessions: &[SessionKey],
    position: [f32; 3],
    with_environment: bool,
) -> TickContext<'a> {
    let initial = FixtureState {
        runtime: Vec::new(),
        actors: sessions
            .iter()
            .map(|session| {
                player_actor(
                    *session,
                    [position[0], position[1] + 3.0, position[2]],
                    false,
                )
            })
            .collect(),
        chunks: Vec::new(),
        inventories: Vec::new(),
        containers: Vec::new(),
        work: WorkState::default(),
        sleep: SleepState {
            beds: Vec::new(),
            day_phase_offset: 0,
            pending_offset: None,
        },
        projectiles: Vec::new(),
        drops: Vec::new(),
        world: world(),
    };
    let mut context = TickContext::from_fixture(authority, &initial, TickBudget::full());
    for session in sessions {
        context
            .stage(RuleEffect::Actor(player_actor(*session, position, true)))
            .expect("landed actor");
    }
    if with_environment {
        context
            .stage(RuleEffect::Environment(environment()))
            .expect("environment");
    }
    context
}

fn chunk_key(pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn occupied_drop(pos: BlockPos, slot: u8) -> DropRecord {
    DropRecord {
        id: DropId::try_new(0, ChunkPos::new(0, 0), slot, 1).expect("drop id"),
        position: FiniteVec3::try_new([0.5, pos.y() as f32 + 0.5, 2.5]).expect("drop position"),
        stack: ItemStack {
            item: 5,
            count: 64,
            durability: 0,
            components: None,
        },
        pickup_delay: 0,
        age: 0,
    }
}

#[test]
fn dual_landing_once() {
    let mut authority = authority();
    let first = authority
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let second = authority
        .admit(admitted(2, "Ben"), TransportKind::Memory)
        .expect("session");
    let third = authority
        .admit(admitted(3, "Cy"), TransportKind::Memory)
        .expect("session");
    let foot = BlockPos::new(0, 0, 0);
    let crop = BlockPos::new(0, 1, 0);
    let bare = BlockPos::new(5, 0, 0);
    let mut context = landing_context(
        &mut authority,
        &[first, second, third],
        [0.5, 1.0, 0.5],
        true,
    );
    context
        .stage(RuleEffect::Actor(player_actor(
            third,
            [5.5, 1.0, 0.5],
            true,
        )))
        .expect("third actor");
    context.preload_ready_chunk(ready_chunk(&[
        (foot, FARMLAND_WET),
        (crop, WHEAT_MATURE),
        (bare, FARMLAND_DRY),
    ]));

    let mut schedule = provider::FootprintSchedule::new();
    let batch = provider::run(
        &mut context,
        RuleCall {
            phase: RulePhase::Trample,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("batch entry");
    assert_eq!(
        batch,
        PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        }
    );
    let refused = provider::run(
        &mut context,
        RuleCall {
            phase: RulePhase::Interaction,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("foreign shape refusal");
    assert_eq!(
        refused,
        PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0
        }
    );

    let report = provider::settle_tramples(&mut schedule, &mut context).expect("settle");
    assert_eq!(
        report,
        PhaseReport {
            examined: 3,
            applied: 2,
            carried: 0,
            rejected: 0
        }
    );
    assert_eq!(context.read().block(Dimension::OVERWORLD, foot), Some(DIRT));
    assert_eq!(context.read().block(Dimension::OVERWORLD, crop), Some(AIR));
    assert_eq!(context.read().block(Dimension::OVERWORLD, bare), Some(DIRT));
    assert_eq!(context.read().drops(chunk_key(foot)).len(), 2);
    let output: Vec<_> = context
        .read()
        .drops(chunk_key(foot))
        .iter()
        .map(|drop| (drop.stack.item, drop.stack.count))
        .collect();
    assert_eq!(output, vec![(35, 1), (34, 1)]);
    let snapshot = context.snapshot_state(world());
    assert_eq!(
        snapshot
            .chunks
            .iter()
            .find(|(key, _, _, _)| *key == chunk_key(foot))
            .unwrap()
            .2,
        2
    );
    let mut reloaded_authority = self::authority();
    let reloaded =
        TickContext::from_fixture(&mut reloaded_authority, &snapshot, TickBudget::full());
    assert_eq!(reloaded.read().block(Dimension::OVERWORLD, crop), Some(AIR));
    assert_eq!(reloaded.read().drops(chunk_key(crop)).len(), 2);
    assert_eq!(schedule.trample_pending(), 0);
}

#[test]
fn capacity_and_second_write_fault() {
    let mut authority = authority();
    let session = authority
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let foot = BlockPos::new(0, 0, 0);
    let crop = BlockPos::new(0, 1, 0);
    let mut context = landing_context(&mut authority, &[session], [0.5, 1.0, 0.5], true);
    context.preload_ready_chunk(ready_chunk(&[(foot, FARMLAND_DRY), (crop, WHEAT_MATURE)]));
    for slot in 0..(DROPS_PER_CHUNK - 1) as u8 {
        context.preload_drop(occupied_drop(foot, slot));
    }
    let mut schedule = provider::FootprintSchedule::new();
    let report = provider::settle_tramples(&mut schedule, &mut context).expect("settle");
    assert_eq!(
        report,
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 0
        }
    );
    assert_eq!(
        context.read().block(Dimension::OVERWORLD, foot),
        Some(FARMLAND_DRY)
    );
    assert_eq!(
        context.read().block(Dimension::OVERWORLD, crop),
        Some(WHEAT_MATURE)
    );
    assert_eq!(
        context.read().drops(chunk_key(foot)).len(),
        DROPS_PER_CHUNK - 1
    );

    let mut fault_authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority");
    let mut fault = TickContext::harness(&mut fault_authority, TickBudget::full());
    fault
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    fault.preload_ready_chunk(ready_chunk(&[(foot, FARMLAND_DRY), (crop, WHEAT_MATURE)]));
    let ground = fault
        .read()
        .observation(Dimension::OVERWORLD, foot)
        .expect("ground");
    let stale_crop = fault
        .read()
        .observation(Dimension::OVERWORLD, crop)
        .expect("crop");
    for block in [0, WHEAT_MATURE] {
        let current = fault
            .read()
            .observation(Dimension::OVERWORLD, crop)
            .expect("crop");
        let bump = BlockWrite::try_new(current, block).expect("revision advance");
        fault
            .transaction()
            .try_system(SystemRule::Support, vec![bump])
            .expect("unrelated write");
    }
    let outcome = provider::commit_trample(&mut fault, ground, Some(stale_crop));
    assert_eq!(outcome, provider::TrampleCommit::GroundOnly);
    assert_eq!(fault.read().block(Dimension::OVERWORLD, foot), Some(DIRT));
    assert_eq!(
        fault.read().block(Dimension::OVERWORLD, crop),
        Some(WHEAT_MATURE)
    );
    assert_eq!(fault.read().drops(chunk_key(foot)).len(), 0);
}

#[test]
fn environmental_crop_outputs_and_missing_environment() {
    for (block, expected) in [
        (37, vec![(34, 1)]),
        (46, vec![(40, 1)]),
        (53, vec![(40, 1)]),
        (54, vec![(41, 1)]),
        (61, vec![(41, 1)]),
    ] {
        let mut authority = authority();
        let session = authority
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let foot = BlockPos::new(0, 0, 0);
        let crop = BlockPos::new(0, 1, 0);
        let mut ctx = landing_context(&mut authority, &[session], [0.5, 1.0, 0.5], true);
        ctx.preload_ready_chunk(ready_chunk(&[(foot, FARMLAND_WET), (crop, block)]));
        let report =
            provider::settle_tramples(&mut provider::FootprintSchedule::new(), &mut ctx).unwrap();
        assert_eq!(report.applied, 1);
        assert_eq!(ctx.read().block(Dimension::OVERWORLD, crop), Some(AIR));
        let drops: Vec<_> = ctx
            .read()
            .drops(chunk_key(crop))
            .iter()
            .map(|drop| (drop.stack.item, drop.stack.count))
            .collect();
        assert_eq!(drops, expected, "block {block}");
        assert!(
            ctx.read()
                .drops(chunk_key(crop))
                .iter()
                .all(|drop| drop.pickup_delay == 10)
        );
    }

    let foot = BlockPos::new(0, 0, 0);
    let crop = BlockPos::new(0, 1, 0);
    let mut authority = authority();
    let session = authority
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let mut missing = landing_context(&mut authority, &[session], [0.5, 1.0, 0.5], false);
    missing.preload_ready_chunk(ready_chunk(&[(foot, FARMLAND_DRY), (crop, 37)]));
    let mut schedule = provider::FootprintSchedule::new();
    assert_eq!(schedule.trample_pending(), 0);
    assert!(
        !missing
            .read()
            .pre_step_motion(ActorKey::Player(session))
            .unwrap()
            .on_ground()
    );
    assert!(
        missing
            .read()
            .actor(ActorKey::Player(session))
            .unwrap()
            .motion
            .on_ground()
    );
    assert_eq!(
        provider::settle_tramples(&mut schedule, &mut missing),
        Err(server::contracts::ServerError::InvalidInput {
            field: "environment"
        })
    );
    assert_eq!(
        missing.read().block(Dimension::OVERWORLD, foot),
        Some(FARMLAND_DRY)
    );
    assert_eq!(missing.read().block(Dimension::OVERWORLD, crop), Some(37));
    assert_eq!(missing.read().drops(chunk_key(crop)).len(), 0);
    assert_eq!(schedule.trample_pending(), 0);
    assert!(
        !missing
            .read()
            .pre_step_motion(ActorKey::Player(session))
            .unwrap()
            .on_ground()
    );
    assert!(
        missing
            .read()
            .actor(ActorKey::Player(session))
            .unwrap()
            .motion
            .on_ground()
    );

    missing
        .stage(RuleEffect::Environment(environment()))
        .unwrap();
    let settled = provider::settle_tramples(&mut schedule, &mut missing).unwrap();
    assert_eq!((settled.examined, settled.applied), (1, 1));
    assert_eq!(missing.read().block(Dimension::OVERWORLD, foot), Some(DIRT));
    assert_eq!(missing.read().block(Dimension::OVERWORLD, crop), Some(AIR));
    assert_eq!(missing.read().drops(chunk_key(crop)).len(), 1);
    assert_eq!(missing.read().drops(chunk_key(crop))[0].stack.item, 34);
    let repeated = provider::settle_tramples(&mut schedule, &mut missing).unwrap();
    assert_eq!(repeated.applied, 0);
    assert_eq!(missing.read().drops(chunk_key(crop)).len(), 1);
}

#[test]
fn full_slots_merge_at_crop_cell_and_stale_ground_refuses() {
    let mut authority = authority();
    let session = authority
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let foot = BlockPos::new(0, 0, 0);
    let crop = BlockPos::new(0, 1, 0);
    let mut ctx = landing_context(&mut authority, &[session], [0.5, 1.0, 0.5], true);
    ctx.preload_ready_chunk(ready_chunk(&[(foot, FARMLAND_WET), (crop, WHEAT_MATURE)]));
    for slot in 0..32 {
        let mut drop = occupied_drop(foot, slot);
        if slot < 2 {
            drop.position = FiniteVec3::try_new([0.5, 1.5, 0.5]).unwrap();
            drop.stack.item = if slot == 0 { 35 } else { 34 };
            drop.stack.count = 60;
        }
        ctx.preload_drop(drop);
    }
    let stale_ground = ctx.read().observation(Dimension::OVERWORLD, foot).unwrap();
    let crop_observation = ctx.read().observation(Dimension::OVERWORLD, crop).unwrap();
    let report =
        provider::settle_tramples(&mut provider::FootprintSchedule::new(), &mut ctx).unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(ctx.read().drops(chunk_key(crop)).len(), 32);
    let drops = ctx.read();
    assert!(
        drops
            .drops(chunk_key(crop))
            .iter()
            .any(|drop| drop.stack.item == 35 && drop.stack.count > 60)
    );
    assert!(
        drops
            .drops(chunk_key(crop))
            .iter()
            .any(|drop| drop.stack.item == 34 && drop.stack.count > 60)
    );
    assert_eq!(
        provider::commit_trample(&mut ctx, stale_ground, Some(crop_observation)),
        provider::TrampleCommit::Refused
    );
    assert_eq!(ctx.read().block(Dimension::OVERWORLD, foot), Some(DIRT));
}
