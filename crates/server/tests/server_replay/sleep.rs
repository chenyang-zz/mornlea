use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, HeldActions, LookAngles, MotionState,
    MotionStateParts, Movement, PlayerControl, PlayerControlParts, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorLifecycle, ActorRecord, ActorRuntime, AuthorityInteraction,
    BlockObservation, ChunkKey, EnvironmentState, InteractionKind, PhaseReport, RuleCall,
    RuleEffect, RulePhase, RuleTunables, RuleTunablesParts, ServerError, ServerLimits, SessionKey,
    SleepState, TickBudget, TransportKind,
};
use server::rules::sleep as provider;
use server::state::{AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

const AIR: u16 = 0;
const STONE: u16 = 2;
const BED_FOOT_SOUTH: u16 = 76;
const BED_HEAD_SOUTH: u16 = 80;

const WINTER_SOLSTICE_SEASON_OFFSET: u32 = 485_999;
const SETTLE_WORLD_TIME: u64 = 18_000;
const COMPLETED_WORLD_TIME: u64 = 18_001;
const WINTER_DAY_ARC: u16 = 8_400;
const EXPECTED_MORNING_OFFSET: u16 = 5_999;
const EQUINOX_SEASON_OFFSET: u32 = 84_000;
const SOLSTICE_SEASON_OFFSET: u32 = 156_000;

fn equinox_offset(world_time: u64) -> u32 {
    (288_000 - (world_time % 288_000) as u32) % 288_000
}

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        0,
    )
    .expect("authority")
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn mint_sessions(count: usize) -> Vec<SessionKey> {
    let mut mint = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        0,
    )
    .expect("mint authority");
    (1..=count)
        .map(|tag| {
            mint.admit(
                admitted(tag as u8, &format!("sleep-{tag}")),
                TransportKind::Memory,
            )
            .expect("session")
        })
        .collect()
}

fn harness_context(authority: &mut AuthorityState) -> TickContext<'_> {
    TickContext::harness(authority, TickBudget::full())
}

fn environment(world_time: u64, day_phase_offset: u16, season_offset: u32) -> EnvironmentState {
    EnvironmentState {
        seed: 0,
        next_tick: 0,
        world_time,
        day_phase_offset,
        season_offset,
        weather: Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn player_actor(session: SessionKey, position: [f32; 3], yaw: f32, pitch: f32) -> ActorRecord {
    player_actor_in(session, Dimension::OVERWORLD, position, yaw, pitch)
}

fn player_actor_in(
    session: SessionKey,
    dimension: Dimension,
    position: [f32; 3],
    yaw: f32,
    pitch: f32,
) -> ActorRecord {
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: i32::from(dimension.get()),
            position,
        },
        yaw,
        pitch,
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
    };
    ActorRecord::try_new(
        server::contracts::ActorKey::Player(session),
        ActorLifecycle::Active,
        dimension,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(yaw, pitch).expect("look"),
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
        ActorBody::Player(save),
    )
    .expect("player actor")
}

struct StageControlsRequest {
    actor: server::contracts::ActorKey,
    move_x: i8,
    move_z: i8,
    jump: bool,
    sprinting: bool,
    sneaking: bool,
    yaw: f32,
}

fn stage_controls(context: &mut TickContext<'_>, request: StageControlsRequest) {
    let StageControlsRequest {
        actor,
        move_x,
        move_z,
        jump,
        sprinting,
        sneaking,
        yaw,
    } = request;
    context
        .stage(RuleEffect::Runtime(ActorRuntime {
            drag: None,
            key: actor,
            controls: Some(PlayerControl::new(PlayerControlParts {
                movement: Movement {
                    move_x,
                    move_z,
                    jump,
                },
                look: LookAngles::try_new(yaw, 0.0).expect("look"),
                actions: HeldActions {
                    primary: false,
                    eating: false,
                    sprinting,
                    sneaking,
                },
            })),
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
        }))
        .expect("runtime");
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    observation_in(Dimension::OVERWORLD, pos, block)
}

fn observation_in(dimension: Dimension, pos: BlockPos, block: u16) -> BlockObservation {
    let key = ChunkKey {
        dimension,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    };
    BlockObservation::try_new(key, 1, 1, pos, block).expect("block observation")
}

fn stage_corridor(context: &mut TickContext<'_>, x: i32, cells: &[(i32, i32, i32, u16)]) {
    stage_corridor_in(context, Dimension::OVERWORLD, x, cells);
}

fn stage_corridor_in(
    context: &mut TickContext<'_>,
    dimension: Dimension,
    x: i32,
    cells: &[(i32, i32, i32, u16)],
) {
    for column in x - 1..=x + 1 {
        for y in 1..=3 {
            for z in 4..=10 {
                context.preload_block(observation_in(dimension, BlockPos::new(column, y, z), AIR));
            }
        }
    }
    for (cx, cy, cz, block) in cells {
        context.preload_block(observation_in(
            dimension,
            BlockPos::new(*cx, *cy, *cz),
            *block,
        ));
    }
}

fn look_at_point(eye: [f32; 3], point: [f32; 3]) -> (f32, f32) {
    let dx = f64::from(point[0] - eye[0]);
    let dy = f64::from(point[1] - eye[1]);
    let dz = f64::from(point[2] - eye[2]);
    let horizontal = dx.hypot(dz);
    let pitch = dy.atan2(horizontal) as f32;
    let yaw = (-dx).atan2(-dz) as f32;
    (yaw, pitch)
}

fn bed_interaction(
    session: SessionKey,
    yaw: f32,
    pitch: f32,
    sequence: u64,
) -> AuthorityInteraction {
    AuthorityInteraction {
        session,
        look: LookAngles::try_new(yaw, pitch).expect("look"),
        kind: InteractionKind::Bed,
        sequence,
    }
}

fn bed_call(interaction: &AuthorityInteraction) -> RuleCall<'_> {
    RuleCall {
        phase: RulePhase::SleepSettlement,
        actor: None,
        command: None,
        internal: Some(interaction),
    }
}

fn batch_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::SleepSettlement,
        actor: None,
        command: None,
        internal: None,
    }
}

fn expected_world(day_phase_offset: u16) -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset,
        world_time_ticks: SETTLE_WORLD_TIME,
        weather: Weather::Clear,
        season: Season::Autumn,
        season_progress: 255,
        temperature: 0,
    })
    .expect("published world")
}

fn effective_phase_at(world_time: u64, offset: u16, season_offset: u32) -> u16 {
    let year_ticks = 288_000u64;
    let day_ticks = 24_000u32;
    let year_index = (world_time % year_ticks + u64::from(season_offset) % year_ticks) % year_ticks;
    let fraction =
        0.5 + 0.15 * (2.0 * std::f64::consts::PI * (year_index as f64 / year_ticks as f64)).sin();
    let mut arc = (fraction * f64::from(day_ticks)).round() as i64;
    if arc % 2 == 1 {
        arc -= 1;
    }
    let arc = arc as u32;
    let p =
        (((world_time % u64::from(day_ticks)) + u64::from(offset)) % u64::from(day_ticks)) as u32;
    if p < arc {
        (p * (day_ticks / 2) / arc) as u16
    } else {
        (day_ticks / 2 + (p - arc) * (day_ticks / 2) / (day_ticks - arc)) as u16
    }
}

fn fixture_day_arc_is_winter_short() -> bool {
    let year_ticks = 288_000u64;
    let year_index = (COMPLETED_WORLD_TIME % year_ticks
        + u64::from(WINTER_SOLSTICE_SEASON_OFFSET) % year_ticks)
        % year_ticks;
    let fraction =
        0.5 + 0.15 * (2.0 * std::f64::consts::PI * (year_index as f64 / year_ticks as f64)).sin();
    let mut arc = (fraction * 24_000.0).round() as i64;
    if arc % 2 == 1 {
        arc -= 1;
    }
    arc < 12_000 && arc == i64::from(WINTER_DAY_ARC)
}

#[test]
fn seasonal_morning_disconnect_and_respawn() {
    let sessions = mint_sessions(2);
    let one = sessions[0];
    let two = sessions[1];
    let unready_anchor = BlockPos::new(40, 1, 40);
    let record = SleepState::try_new(vec![(one, Dimension::OVERWORLD, unready_anchor)], 0, None)
        .expect("sleep record");

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("morning settlement");
    assert_eq!(
        outcome.report,
        PhaseReport {
            examined: 4,
            applied: 1,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(
        outcome.record,
        SleepState::try_new(
            vec![(one, Dimension::OVERWORLD, unready_anchor)],
            u64::from(EXPECTED_MORNING_OFFSET),
            Some(u64::from(EXPECTED_MORNING_OFFSET)),
        )
        .expect("settled record")
    );
    assert!(outcome.sleeping.is_empty(), "every sleeper wakes");
    assert_eq!(
        context.read().world(),
        Some(expected_world(EXPECTED_MORNING_OFFSET))
    );
    assert!(
        context.events().is_empty(),
        "the morning transition publishes no routed events"
    );
    assert!(fixture_day_arc_is_winter_short());
    assert_eq!(
        effective_phase_at(
            COMPLETED_WORLD_TIME,
            EXPECTED_MORNING_OFFSET,
            WINTER_SOLSTICE_SEASON_OFFSET
        ),
        0
    );

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one], &[])
        .expect("settlement after disconnect");
    assert_eq!(
        outcome.report,
        PhaseReport {
            examined: 3,
            applied: 1,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(
        outcome.record.day_phase_offset,
        u64::from(EXPECTED_MORNING_OFFSET)
    );
    assert!(outcome.sleeping.is_empty());
    assert_eq!(
        context.read().world(),
        Some(expected_world(EXPECTED_MORNING_OFFSET))
    );

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let outcome = provider::settle(&mut context, &record, &[one], &[one, two], &[])
        .expect("blocked settlement");
    assert_eq!(
        outcome.report,
        PhaseReport {
            examined: 3,
            applied: 0,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(outcome.record, record);
    assert_eq!(outcome.sleeping, vec![one]);
    assert_eq!(
        context.read().world(),
        None,
        "nothing publishes when blocked"
    );

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let outcome =
        provider::settle(&mut context, &record, &[one], &[], &[]).expect("empty active settlement");
    assert_eq!(outcome.report.applied, 0);
    assert_eq!(outcome.record, record);
    assert_eq!(context.read().world(), None);
}

#[test]
fn movement_and_damage_wake_keep_respawn_record() {
    let sessions = mint_sessions(2);
    let one = sessions[0];
    let two = sessions[1];
    let anchor = BlockPos::new(3, 1, 5);
    let record = SleepState::try_new(
        vec![
            (one, Dimension::OVERWORLD, anchor),
            (two, Dimension::OVERWORLD, anchor),
        ],
        0,
        None,
    )
    .expect("sleep record");

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 1,
            move_z: 0,
            jump: false,
            sprinting: false,
            sneaking: false,
            yaw: 0.0,
        },
    );
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("move-wake settlement");
    assert_eq!(outcome.sleeping, vec![two]);
    assert_eq!(outcome.report.applied, 0);
    assert_eq!(outcome.record, record, "a wake never drops a bed record");

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 0,
            move_z: -1,
            jump: false,
            sprinting: false,
            sneaking: false,
            yaw: 0.0,
        },
    );
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("movez-wake settlement");
    assert_eq!(outcome.sleeping, vec![two]);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 0,
            move_z: 0,
            jump: true,
            sprinting: false,
            sneaking: false,
            yaw: 0.0,
        },
    );
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("jump-wake settlement");
    assert_eq!(outcome.sleeping, vec![two]);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 0,
            move_z: 0,
            jump: false,
            sprinting: false,
            sneaking: false,
            yaw: 0.5,
        },
    );
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("look-only settlement");
    assert!(outcome.sleeping.is_empty());
    assert_eq!(outcome.report.applied, 1);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 0,
            move_z: 0,
            jump: false,
            sprinting: true,
            sneaking: false,
            yaw: 0.0,
        },
    );
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[])
        .expect("sprint-only settlement");
    assert!(outcome.sleeping.is_empty());
    assert_eq!(outcome.report.applied, 1);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            equinox_offset(SETTLE_WORLD_TIME),
        )))
        .expect("environment");
    let outcome = provider::settle(&mut context, &record, &[one, two], &[one, two], &[one])
        .expect("damage-wake settlement");
    assert_eq!(
        outcome.sleeping,
        vec![two],
        "real damage wakes, a hostile hit does not"
    );
    assert_eq!(outcome.record, record, "a wake never drops a bed record");
}

#[test]
fn night_entry_records_foot_respawn_from_either_half() {
    let sessions = mint_sessions(2);
    let one = sessions[0];
    let two = sessions[1];
    let foot = BlockPos::new(3, 1, 5);
    let head = BlockPos::new(3, 1, 6);
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    let eye = [3.5, 1.0 + 1.62, 9.5];
    let carried = SleepState::try_new(Vec::new(), u64::from(EXPECTED_MORNING_OFFSET), None)
        .expect("carried record");

    for target in [foot, head] {
        let center = [
            target.x() as f32 + 0.5,
            target.y() as f32 + 0.5,
            target.z() as f32 + 0.5,
        ];
        let (yaw, pitch) = look_at_point(eye, center);
        let interaction = bed_interaction(one, yaw, pitch, 10);
        let outcome = provider::enter(&mut context, &carried, &interaction).expect("night entry");
        assert_eq!(
            outcome.0,
            PhaseReport {
                examined: 1,
                applied: 1,
                carried: 0,
                rejected: 0,
            }
        );
        assert_eq!(
            outcome.1.beds,
            vec![(one, Dimension::OVERWORLD, foot)],
            "the record stores the respawn anchor at the foot half"
        );
        assert_eq!(outcome.1.day_phase_offset, carried.day_phase_offset);
        assert_eq!(outcome.1.pending_offset, None);
        let staged = context
            .read()
            .runtime(server::contracts::ActorKey::Player(one))
            .expect("runtime");
        assert_eq!(
            staged.aux,
            ActorAux::Player {
                respawn: Some((Dimension::OVERWORLD, foot)),
                workbench: None,
            },
            "the runtime respawn anchor the survival death path reads names the foot cell"
        );
    }

    context
        .stage(RuleEffect::Actor(player_actor(
            two,
            [7.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        7,
        &[(7, 1, 5, BED_FOOT_SOUTH), (7, 1, 6, BED_HEAD_SOUTH)],
    );
    let second_foot = BlockPos::new(7, 1, 5);
    let (yaw, pitch) = look_at_point([7.5, 1.0 + 1.62, 9.5], [7.5, 1.5, 5.5]);
    let outcome = provider::enter(
        &mut context,
        &carried,
        &bed_interaction(two, yaw, pitch, 11),
    )
    .expect("second entry");
    assert_eq!(outcome.1.beds.len(), 1);
    let (yaw, pitch) = look_at_point(eye, [3.5, 1.5, 5.5]);
    let outcome = provider::enter(
        &mut context,
        &outcome.1,
        &bed_interaction(one, yaw, pitch, 12),
    )
    .expect("re-entry");
    assert_eq!(outcome.1.beds.len(), 2);
    assert!(
        outcome.1.beds.contains(&(one, Dimension::OVERWORLD, foot))
            && outcome
                .1
                .beds
                .contains(&(two, Dimension::OVERWORLD, second_foot)),
        "re-entry replaces the session row and keeps the other player's anchor"
    );
}

#[test]
fn night_entry_preserves_staged_workbench_anchor() {
    let one = mint_sessions(1)[0];
    let foot = BlockPos::new(3, 1, 5);
    let bench = BlockPos::new(0, 63, 0);
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    context
        .stage(RuleEffect::Runtime(ActorRuntime {
            drag: None,
            key: server::contracts::ActorKey::Player(one),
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
                workbench: Some(bench),
            },
            item_cooldowns: Default::default(),
        }))
        .expect("runtime");
    let carried = SleepState::try_new(Vec::new(), u64::from(EXPECTED_MORNING_OFFSET), None)
        .expect("carried record");
    let eye = [3.5, 1.0 + 1.62, 9.5];
    let (yaw, pitch) = look_at_point(eye, [3.5, 1.5, 5.5]);
    provider::enter(
        &mut context,
        &carried,
        &bed_interaction(one, yaw, pitch, 10),
    )
    .expect("night entry");
    let staged = context
        .read()
        .runtime(server::contracts::ActorKey::Player(one))
        .expect("runtime");
    assert_eq!(
        staged.aux,
        ActorAux::Player {
            respawn: Some((Dimension::OVERWORLD, foot)),
            workbench: Some(bench),
        },
        "sleep records respawn without clearing the workbench anchor"
    );
}

#[test]
fn sneak_day_and_miss_refusals_keep_record() {
    let one = mint_sessions(1)[0];
    let sentinel = SleepState::try_new(
        vec![(one, Dimension::OVERWORLD, BlockPos::new(9, 8, 7))],
        0,
        None,
    )
    .expect("sentinel record");
    let eye = [3.5, 1.0 + 1.62, 9.5];
    let (yaw, pitch) = look_at_point(eye, [3.5, 1.5, 5.5]);
    let interaction = bed_interaction(one, yaw, pitch, 10);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [3.5, 1.0, 9.5],
            yaw,
            pitch,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(one),
            move_x: 0,
            move_z: 0,
            jump: false,
            sprinting: false,
            sneaking: true,
            yaw,
        },
    );
    let outcome = provider::enter(&mut context, &sentinel, &interaction);
    assert_eq!(
        outcome,
        Err(ServerError::InvalidInput { field: "sleep" }),
        "sneaking refuses the entry"
    );
    let staged = context
        .read()
        .runtime(server::contracts::ActorKey::Player(one))
        .expect("runtime");
    assert_eq!(
        staged.aux,
        ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        "no anchor on refusal"
    );
    assert!(context.events().is_empty());

    for phase in [0u64, 12_999, 23_001, 23_999] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        context
            .stage(RuleEffect::Environment(environment(
                phase,
                0,
                equinox_offset(phase),
            )))
            .expect("environment");
        context
            .stage(RuleEffect::Actor(player_actor(
                one,
                [3.5, 1.0, 9.5],
                yaw,
                pitch,
            )))
            .expect("actor");
        stage_corridor(
            &mut context,
            3,
            &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
        );
        let outcome = provider::enter(&mut context, &sentinel, &interaction);
        assert_eq!(
            outcome,
            Err(ServerError::InvalidInput { field: "sleep" }),
            "phase {phase} is outside the night window"
        );
        assert!(
            context
                .read()
                .runtime(server::contracts::ActorKey::Player(one))
                .is_none()
        );
    }

    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [3.5, 1.0, 9.5],
            yaw,
            pitch,
        )))
        .expect("actor");
    stage_corridor(&mut context, 3, &[]);
    for column in 2..=4 {
        for y in 1..=3 {
            for z in 0..4 {
                context.preload_block(observation(BlockPos::new(column, y, z), AIR));
            }
        }
    }
    let outcome = provider::enter(&mut context, &sentinel, &interaction);
    assert_eq!(outcome, Err(ServerError::InvalidInput { field: "sleep" }));
}

#[test]
fn night_window_follows_seasonal_effective_phase() {
    let one = mint_sessions(1)[0];
    let foot = BlockPos::new(3, 1, 5);
    let carried = SleepState::try_new(Vec::new(), 0, None).expect("record");
    let (yaw, pitch) = look_at_point([3.5, 1.0 + 1.62, 9.5], [3.5, 1.5, 5.5]);
    let interaction = bed_interaction(one, yaw, pitch, 10);
    const LINEAR_PHASE_TIME: u64 = 60_000;

    for (season_offset, accepted) in [
        (EQUINOX_SEASON_OFFSET, false),
        (SOLSTICE_SEASON_OFFSET, true),
    ] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        context
            .stage(RuleEffect::Environment(environment(
                LINEAR_PHASE_TIME,
                0,
                season_offset,
            )))
            .expect("environment");
        context
            .stage(RuleEffect::Actor(player_actor(
                one,
                [3.5, 1.0, 9.5],
                yaw,
                pitch,
            )))
            .expect("actor");
        stage_corridor(
            &mut context,
            3,
            &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
        );
        let outcome = provider::enter(&mut context, &carried, &interaction);
        if accepted {
            let outcome = outcome.expect("winter effective phase is night");
            assert_eq!(
                outcome.1.beds,
                vec![(one, Dimension::OVERWORLD, foot)],
                "the winter entry records the foot anchor"
            );
        } else {
            assert_eq!(
                outcome,
                Err(ServerError::InvalidInput { field: "sleep" }),
                "the equinox effective phase 12000 is not night"
            );
        }
    }
}

#[test]
fn non_bed_target_is_silent_noop() {
    let one = mint_sessions(1)[0];
    let carried = SleepState::try_new(Vec::new(), 0, None).expect("record");
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [0.5, 1.0, 8.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(&mut context, 0, &[(0, 2, 5, STONE)]);
    let eye = [0.5, 1.0 + 1.62, 8.5];
    let (yaw, pitch) = look_at_point(eye, [0.5, 2.5, 5.5]);
    let interaction = bed_interaction(one, yaw, pitch, 10);
    let outcome = provider::enter(&mut context, &carried, &interaction).expect("silent entry");
    assert_eq!(
        outcome.0,
        PhaseReport {
            examined: 1,
            applied: 0,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(outcome.1, carried, "a non-bed target changes nothing");
    assert!(
        context
            .read()
            .runtime(server::contracts::ActorKey::Player(one))
            .is_none()
    );
    assert!(context.events().is_empty());
}

#[test]
fn full_record_replaces_within_bound() {
    let sessions = mint_sessions(8);
    let anchor = BlockPos::new(3, 1, 5);
    let full: Vec<(SessionKey, Dimension, BlockPos)> = sessions
        .iter()
        .map(|session| (*session, Dimension::OVERWORLD, anchor))
        .collect();
    let carried = SleepState::try_new(full, 1234, Some(5678)).expect("full record");
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let eighth = sessions[7];
    context
        .stage(RuleEffect::Actor(player_actor(
            eighth,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    let (yaw, pitch) = look_at_point([3.5, 1.0 + 1.62, 9.5], [3.5, 1.5, 5.5]);

    let replaced_anchor = BlockPos::new(7, 1, 5);
    context
        .stage(RuleEffect::Actor(player_actor(
            eighth,
            [7.5, 1.0, 9.5],
            yaw,
            pitch,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        7,
        &[(7, 1, 5, BED_FOOT_SOUTH), (7, 1, 6, BED_HEAD_SOUTH)],
    );
    let (yaw_seven, pitch_seven) = look_at_point([7.5, 1.0 + 1.62, 9.5], [7.5, 1.5, 5.5]);
    let outcome = provider::enter(
        &mut context,
        &carried,
        &bed_interaction(eighth, yaw_seven, pitch_seven, 11),
    )
    .expect("eighth re-entry");
    assert_eq!(outcome.1.beds.len(), 8);
    assert!(
        outcome
            .1
            .beds
            .contains(&(eighth, Dimension::OVERWORLD, replaced_anchor))
    );
}

#[test]
fn entry_shape_gate_reports_zero_work_and_refuses_foreign_shapes() {
    let one = mint_sessions(1)[0];
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    let zero = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    let interaction = bed_interaction(one, 0.0, 0.0, 10);
    assert_eq!(provider::run(&mut context, batch_call()), Ok(zero));
    assert_eq!(
        provider::run(&mut context, bed_call(&interaction)),
        Ok(zero)
    );
    assert_eq!(context.read().world(), None);
    assert!(context.events().is_empty());

    let door = AuthorityInteraction {
        session: one,
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        kind: InteractionKind::Door,
        sequence: 11,
    };
    assert_eq!(
        provider::run(&mut context, bed_call(&door)),
        Err(ServerError::InvalidInput { field: "phase" })
    );
    let wrong_phase = RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: None,
        internal: Some(&interaction),
    };
    assert_eq!(
        provider::run(&mut context, wrong_phase),
        Err(ServerError::InvalidInput { field: "phase" })
    );
    let with_actor = RuleCall {
        phase: RulePhase::SleepSettlement,
        actor: Some(server::contracts::ActorKey::Player(one)),
        command: None,
        internal: None,
    };
    assert_eq!(
        provider::run(&mut context, with_actor),
        Err(ServerError::InvalidInput { field: "phase" })
    );
}

#[test]
fn night_entry_passes_transparent_cells() {
    const WATER_SOURCE: u16 = 27;
    const WATER_FLOWING: u16 = 34;
    const DOOR_LOWER_SOUTH_OPEN: u16 = 63;
    const DOOR_LOWER_SOUTH_CLOSED: u16 = 62;
    let foot = BlockPos::new(3, 1, 5);
    let eye = [3.5, 1.0 + 1.62, 9.5];
    for corridor in [WATER_SOURCE, WATER_FLOWING, DOOR_LOWER_SOUTH_OPEN] {
        let one = mint_sessions(1)[0];
        let mut state = authority();
        let mut context = harness_context(&mut state);
        context
            .stage(RuleEffect::Environment(environment(
                SETTLE_WORLD_TIME,
                0,
                WINTER_SOLSTICE_SEASON_OFFSET,
            )))
            .expect("environment");
        context
            .stage(RuleEffect::Actor(player_actor(
                one,
                [3.5, 1.0, 9.5],
                0.0,
                0.0,
            )))
            .expect("actor");
        let mut corridor_cells = vec![
            (3, 1, 7, corridor),
            (3, 1, 5, BED_FOOT_SOUTH),
            (3, 1, 6, BED_HEAD_SOUTH),
        ];
        if corridor == DOOR_LOWER_SOUTH_OPEN {
            let open_door_upper = domain::BlockState::door(
                domain::HorizontalFacing::South,
                domain::DoorHalf::Upper,
                domain::DoorHinge::Left,
                true,
            )
            .id();
            corridor_cells.push((3, 2, 7, open_door_upper));
        }
        stage_corridor(&mut context, 3, &corridor_cells);
        let carried = SleepState::try_new(Vec::new(), u64::from(EXPECTED_MORNING_OFFSET), None)
            .expect("carried record");
        let (yaw, pitch) = look_at_point(eye, [3.5, 1.5, 5.5]);
        let outcome = provider::enter(
            &mut context,
            &carried,
            &bed_interaction(one, yaw, pitch, 10),
        )
        .expect("entry through a transparent cell");
        assert_eq!(
            outcome.1.beds,
            vec![(one, Dimension::OVERWORLD, foot)],
            "corridor {corridor} stays transparent to the bed ray"
        );
    }

    let one = mint_sessions(1)[0];
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            one,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor(
        &mut context,
        3,
        &[
            (3, 1, 7, DOOR_LOWER_SOUTH_CLOSED),
            (3, 2, 7, 70),
            (3, 1, 5, BED_FOOT_SOUTH),
            (3, 1, 6, BED_HEAD_SOUTH),
        ],
    );
    let carried = SleepState::try_new(Vec::new(), u64::from(EXPECTED_MORNING_OFFSET), None)
        .expect("carried record");
    let (yaw, pitch) = look_at_point(eye, [3.5, 1.5, 5.5]);
    let outcome = provider::enter(
        &mut context,
        &carried,
        &bed_interaction(one, yaw, pitch, 11),
    )
    .expect("a closed door is the silent non-bed hit");
    assert_eq!(outcome.0.applied, 0);
    assert!(outcome.1.beds.is_empty());
}

#[derive(Clone, Debug, PartialEq)]
struct SleepEntryProbe {
    state: server::contracts::FixtureState,
    environment: Option<EnvironmentState>,
    record: SleepState,
    sleeping: Vec<SessionKey>,
    cells: Vec<Option<BlockObservation>>,
    changes: Vec<BlockObservation>,
    events: Vec<domain::RoutedEvent>,
}

fn entry_probe(context: &TickContext<'_>, cells: &[BlockPos]) -> SleepEntryProbe {
    SleepEntryProbe {
        state: context.snapshot_state(expected_world(0)),
        environment: context.read().environment().cloned(),
        record: context.sleep_record().clone(),
        sleeping: context.sleeping(),
        cells: cells
            .iter()
            .map(|pos| context.read().observation(Dimension::OVERWORLD, *pos))
            .collect(),
        changes: context.changed_blocks(),
        events: context.events().to_vec(),
    }
}

#[test]
fn replacement_session_full_record_refuses_without_effect() {
    let mut state = authority();
    let sessions: Vec<_> = (1..=8)
        .map(|tag| {
            state
                .admit(admitted(tag, &format!("old-{tag}")), TransportKind::Memory)
                .expect("old session")
        })
        .collect();
    state
        .retire(sessions[0], server::contracts::CloseReason::Shutdown)
        .expect("retire");
    let ninth = state
        .admit(admitted(9, "replacement"), TransportKind::Memory)
        .expect("replacement session");
    assert_eq!(ninth.get(), 9);
    let foot = BlockPos::new(3, 1, 5);
    let head = BlockPos::new(3, 1, 6);
    let carried = SleepState::try_new(
        sessions
            .iter()
            .enumerate()
            .map(|(index, session)| {
                (
                    *session,
                    Dimension::OVERWORLD,
                    BlockPos::new(4 + index as i32, 1, 5),
                )
            })
            .collect(),
        1234,
        Some(5678),
    )
    .expect("full carried record");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            ninth,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    let actor = server::contracts::ActorKey::Player(ninth);
    stage_controls(
        &mut context,
        StageControlsRequest {
            actor,
            move_x: 0,
            move_z: 0,
            jump: false,
            sprinting: false,
            sneaking: false,
            yaw: 0.0,
        },
    );
    let mut inventory = server::contracts::InventoryRecord::empty();
    inventory.slots[0] = ItemStack {
        item: 2,
        count: 3,
        durability: 0,
        components: None,
    };
    context.preload_inventory(actor, inventory);
    context.set_sleep_record(carried.clone());
    context.set_sleeping(vec![sessions[1]]);
    stage_corridor(
        &mut context,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    let before = entry_probe(&context, &[foot, head]);
    let (yaw, pitch) = look_at_point([3.5, 2.62, 9.5], [3.5, 1.5, 5.5]);
    assert!(matches!(
        provider::enter(
            &mut context,
            &carried,
            &bed_interaction(ninth, yaw, pitch, 1)
        ),
        Err(ServerError::InvalidInput { field: "sleep" })
    ));
    assert_eq!(entry_probe(&context, &[foot, head]), before);
    assert_eq!(carried, before.record);
}

fn stage_edge_scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    target: BlockPos,
    block: u16,
) -> AuthorityInteraction {
    let mut baseline = environment(SETTLE_WORLD_TIME, 0, WINTER_SOLSTICE_SEASON_OFFSET);
    let mut position = [target.x() as f32 + 0.5, 0.75, target.z() as f32 + 0.5];
    let mut yaw = 0.0;
    if target.x() == i32::MIN {
        position = [i32::MIN as f32 + 0.5, 0.75, 6.5];
        yaw = 0.0;
        context.preload_block(observation(BlockPos::new(i32::MIN, 2, 6), AIR));
    } else if target.z() == i32::MIN {
        position = [4.5, 0.75, i32::MIN as f32 + 0.5];
        yaw = -std::f32::consts::FRAC_PI_2;
        context.preload_block(observation(BlockPos::new(4, 2, i32::MIN), AIR));
    } else if target.x() == i32::MAX || target.z() == i32::MAX {
        baseline.tunables = RuleTunables::try_new(RuleTunablesParts {
            physics: RuleTunables::source_defaults().physics(),
            eating_ticks: 32,
            furnace_burn_ticks: 1600,
            furnace_smelt_ticks: 200,
            fluid_delay: 5,
            random_attempts: 3,
            interaction_reach: 130.0,
            eye_height: 1.62,
            drop_pickup_delay_ticks: 10,
            player_drop_pickup_delay_ticks: 40,
            drop_lifetime_ticks: 6000,
        })
        .expect("edge reach");
        let origin = i32::MAX - 127;
        if target.x() == i32::MAX {
            position = [origin as f32, 0.75, 5.5];
            yaw = -std::f32::consts::FRAC_PI_2;
            for x in (origin - 1)..i32::MAX {
                context.preload_block(observation(BlockPos::new(x, 2, 5), AIR));
            }
        } else {
            position = [5.5, 0.75, origin as f32];
            yaw = std::f32::consts::PI;
            for z in (origin - 1)..i32::MAX {
                context.preload_block(observation(BlockPos::new(5, 2, z), AIR));
            }
        }
    }
    context
        .stage(RuleEffect::Environment(baseline.clone()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(session, position, yaw, 0.0)))
        .expect("actor");
    stage_controls(
        context,
        StageControlsRequest {
            actor: server::contracts::ActorKey::Player(session),
            move_x: 0,
            move_z: 0,
            jump: false,
            sprinting: false,
            sneaking: false,
            yaw,
        },
    );
    context.preload_block(observation(target, block));
    let direction = server::core::interaction::look_direction(yaw, 0.0);
    let actual_hit = server::core::interaction::cast_target_ray(
        &context.read(),
        Dimension::OVERWORLD,
        [
            position[0],
            position[1] + baseline.tunables.eye_height(),
            position[2],
        ],
        direction,
        baseline.tunables.interaction_reach(),
    )
    .expect("certified ray")
    .expect("the actual ray must reach the boundary bed")
    .observed
    .pos;
    assert_eq!(actual_hit, target);
    bed_interaction(session, yaw, 0.0, 1)
}

#[test]
fn bed_partner_coordinate_overflow_refuses_without_effect() {
    let mut failed_refusals = Vec::new();
    for (target, block) in [
        (BlockPos::new(i32::MIN, 2, 5), 77),
        (BlockPos::new(i32::MAX, 2, 5), 79),
        (BlockPos::new(i32::MAX, 2, 5), 81),
        (BlockPos::new(i32::MIN, 2, 5), 83),
        (BlockPos::new(5, 2, i32::MIN), 78),
        (BlockPos::new(5, 2, i32::MAX), 76),
        (BlockPos::new(5, 2, i32::MAX), 82),
        (BlockPos::new(5, 2, i32::MIN), 80),
    ] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "edge"), TransportKind::Memory)
            .expect("session");
        let mut context = harness_context(&mut state);
        let interaction = stage_edge_scene(&mut context, session, target, block);

        let carried = SleepState::try_new(vec![], 1234, Some(5678)).expect("carried record");
        context.set_sleep_record(carried.clone());
        context.set_sleeping(vec![session]);
        let before = entry_probe(&context, &[target]);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider::enter(&mut context, &carried, &interaction)
        }));
        if !matches!(
            outcome,
            Ok(Err(ServerError::InvalidInput { field: "sleep" }))
        ) {
            failed_refusals.push(format!("target {target:?}, block {block}: {outcome:?}"));
        }
        assert_eq!(
            entry_probe(&context, &[target]),
            before,
            "target {target:?}, block {block}"
        );
    }
    assert!(
        failed_refusals.is_empty(),
        "expected atomic geometry refusals: {failed_refusals:?}"
    );
}

#[test]
fn bed_partner_coordinate_edges_keep_representable_pairs() {
    for (target, block, foot) in [
        (
            BlockPos::new(i32::MIN, 2, 5),
            79,
            BlockPos::new(i32::MIN, 2, 5),
        ),
        (
            BlockPos::new(i32::MAX, 2, 5),
            77,
            BlockPos::new(i32::MAX, 2, 5),
        ),
        (
            BlockPos::new(i32::MIN, 2, 5),
            81,
            BlockPos::new(i32::MIN + 1, 2, 5),
        ),
        (
            BlockPos::new(i32::MAX, 2, 5),
            83,
            BlockPos::new(i32::MAX - 1, 2, 5),
        ),
        (
            BlockPos::new(5, 2, i32::MIN),
            76,
            BlockPos::new(5, 2, i32::MIN),
        ),
        (
            BlockPos::new(5, 2, i32::MAX),
            78,
            BlockPos::new(5, 2, i32::MAX),
        ),
        (
            BlockPos::new(5, 2, i32::MIN),
            82,
            BlockPos::new(5, 2, i32::MIN + 1),
        ),
        (
            BlockPos::new(5, 2, i32::MAX),
            80,
            BlockPos::new(5, 2, i32::MAX - 1),
        ),
    ] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "edge"), TransportKind::Memory)
            .expect("session");
        let mut context = harness_context(&mut state);
        let interaction = stage_edge_scene(&mut context, session, target, block);
        let carried = SleepState::try_new(vec![], 1234, Some(5678)).expect("carried record");
        context.set_sleep_record(carried.clone());
        let (report, updated) = provider::enter(&mut context, &carried, &interaction)
            .unwrap_or_else(|error| panic!("target {target:?}, block {block}: {error:?}"));
        assert_eq!(report.applied, 1);
        assert_eq!(updated.beds, vec![(session, Dimension::OVERWORLD, foot)]);
        assert_eq!(updated.day_phase_offset, 1234);
        assert_eq!(updated.pending_offset, Some(5678));
        assert_eq!(
            context.sleep_record(),
            &carried,
            "entry returns a record for its caller to commit"
        );
        assert_eq!(
            context
                .read()
                .runtime(server::contracts::ActorKey::Player(session))
                .expect("runtime")
                .aux,
            ActorAux::Player {
                respawn: Some((Dimension::OVERWORLD, foot)),
                workbench: None
            }
        );
    }
}

#[test]
fn depths_night_bed_entry_explodes_without_setting_respawn() {
    let one = mint_sessions(1)[0];
    let mut state = authority();
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment(
            SETTLE_WORLD_TIME,
            0,
            WINTER_SOLSTICE_SEASON_OFFSET,
        )))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor_in(
            one,
            Dimension::DEPTHS,
            [3.5, 1.0, 9.5],
            0.0,
            0.0,
        )))
        .expect("actor");
    stage_corridor_in(
        &mut context,
        Dimension::DEPTHS,
        3,
        &[(3, 1, 5, BED_FOOT_SOUTH), (3, 1, 6, BED_HEAD_SOUTH)],
    );
    let (yaw, pitch) = look_at_point([3.5, 1.0 + 1.62, 9.5], [3.5, 1.5, 5.5]);
    let interaction = bed_interaction(one, yaw, pitch, 10);
    let carried = SleepState::try_new(Vec::new(), 0, None).expect("record");
    let outcome = provider::enter_classified(&mut context, &carried, &interaction)
        .expect("classified bed entry");
    assert!(
        matches!(
            outcome,
            provider::SleepEnterOutcome::Exploded(
                PhaseReport {
                    examined: 1,
                    applied: 1,
                    carried: 0,
                    rejected: 0,
                },
                ref victims,
            ) if victims == &[one]
        ),
        "expected depths bed to explode and damage nearby player, got {outcome:?}"
    );
    assert_eq!(
        context
            .read()
            .block(Dimension::DEPTHS, BlockPos::new(3, 1, 5)),
        Some(AIR)
    );
    assert_eq!(
        context
            .read()
            .block(Dimension::DEPTHS, BlockPos::new(3, 1, 6)),
        Some(AIR)
    );
    assert_eq!(
        context
            .read()
            .runtime(server::contracts::ActorKey::Player(one))
            .and_then(|runtime| match runtime.aux {
                ActorAux::Player { respawn, .. } => respawn,
                _ => None,
            }),
        None,
        "an exploding bed entry stages no respawn anchor"
    );
}
