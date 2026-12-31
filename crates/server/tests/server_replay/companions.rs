use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CompanionId, ContainerKind,
    ContainerRef, Dimension, FiniteVec3, HeldActions, LookAngles, MotionState, MotionStateParts,
    Movement, PlayerControl, PlayerControlParts, SurvivalState, SurvivalStateParts, Weather,
};
use server::contracts::*;
use server::core::companion_ingress::{
    CompanionIngress, CompanionTaskGate, CompanionTaskGateParts,
};
use server::rules::companions as provider;
use server::rules::mining as mine_provider;
use server::state::{AuthorityState, TickContext};
use storage::{CompanionBody, ItemStack};

const AIR: u16 = 0;
const STONE: u16 = 2;
const DIRT: u16 = 3;
const GRASS: u16 = 4;
const DEEP_SNOW_87: u16 = 87;
const DEEP_SNOW_88: u16 = 88;
const THIN_SNOW_85: u16 = 85;
const THIN_SNOW_86: u16 = 86;
const CHEST: u16 = 11;
const ITEM_STONE_PICKAXE: u16 = 10;
const ITEM_DIRT: u16 = 2;
const ITEM_STONE: u16 = 1;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority")
}

fn harness_context(authority: &mut AuthorityState) -> TickContext<'_> {
    TickContext::harness(authority, TickBudget::full())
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

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn companion_id(tag: u8) -> CompanionId {
    CompanionId::try_from_bytes(uuid(tag)).expect("companion id")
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

fn companion_body(id: CompanionId, position: [f32; 3]) -> CompanionBody {
    CompanionBody {
        id: storage::PlayerId::from_bytes(id.bytes()),
        dimension: 0,
        position,
        yaw: 0.0,
        pitch: 0.0,
        inventory: storage::Inventory::default(),
    }
}

fn companion_actor(
    id: CompanionId,
    position: [f32; 3],
    yaw: f32,
    lifecycle: ActorLifecycle,
) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Companion(id),
        lifecycle,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(yaw, 0.0).expect("look"),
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
        ActorBody::Companion(companion_body(id, position)),
    )
    .expect("companion actor")
}

fn envelope(id: CompanionId, tag: u8, action: CompanionAction) -> CompanionActionEnvelope {
    CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: id,
        source_tick: 0,
        request_id: AgentRequestId::try_from_bytes(uuid(tag)).expect("request id"),
        run_id: RunId::try_from_bytes(uuid(tag + 1)).expect("run id"),
        snapshot_id: SnapshotId::try_from_bytes(uuid(tag + 2)).expect("snapshot id"),
        generation: 1,
        attempt: 1,
        snapshot_digest: [0u8; 32],
        action,
    })
    .expect("companion envelope")
}

fn raw_envelope(id: CompanionId, tag: u8, action: CompanionAction) -> CompanionActionEnvelope {
    CompanionActionEnvelope {
        companion_id: id,
        source_tick: 0,
        request_id: AgentRequestId::try_from_bytes(uuid(tag)).expect("request id"),
        run_id: RunId::try_from_bytes(uuid(tag + 1)).expect("run id"),
        snapshot_id: SnapshotId::try_from_bytes(uuid(tag + 2)).expect("snapshot id"),
        generation: 1,
        attempt: 1,
        snapshot_digest: [0u8; 32],
        action,
    }
}

fn move_action(move_x: i8, move_z: i8, jump: bool, yaw: f32) -> CompanionAction {
    CompanionAction::Move {
        move_x,
        move_z,
        jump,
        yaw,
    }
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = protocol::LoginStart::new(id, name, 8).expect("login start");
    let inbound =
        protocol::LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    protocol::admit_login(inbound).expect("admitted login")
}

fn human_envelope(session: SessionKey) -> CommandEnvelope {
    let control = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::PlayerInput(control),
    })
    .expect("envelope")
}

fn intent_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::CompanionIntent,
        actor: None,
        command: None,
        internal: None,
    }
}

fn motion_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::CompanionMotion,
        actor: None,
        command: None,
        internal: None,
    }
}

fn placement_call() -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::CompanionPlacement,
        actor: None,
        command: None,
        internal: None,
    }
}

fn motion_scene(
    context: &mut TickContext<'_>,
    mover: CompanionId,
    idler: CompanionId,
) -> (ActorKey, ActorKey) {
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(companion_actor(
            mover,
            [2.5, 1.0, 0.5],
            0.0,
            ActorLifecycle::Active,
        )))
        .expect("mover");
    context
        .stage(RuleEffect::Actor(companion_actor(
            idler,
            [4.5, 1.0, 2.5],
            0.7,
            ActorLifecycle::Active,
        )))
        .expect("idler");
    for x in -4..=6 {
        for y in -1..=10 {
            for z in -4..=4 {
                context.preload_block(observation(BlockPos::new(x, y, z), AIR));
            }
        }
    }
    for x in -4..=6 {
        for z in -4..=4 {
            context.preload_block(observation(BlockPos::new(x, 0, z), GRASS));
        }
    }
    (ActorKey::Companion(mover), ActorKey::Companion(idler))
}

fn chest_record(pos: BlockPos, contents: &[ItemStack]) -> ContainerRecord {
    let mut slots = std::array::from_fn(|_| ItemStack::default());
    for (index, stack) in contents.iter().enumerate() {
        slots[index] = stack.clone();
    }
    ContainerRecord {
        reference: ContainerRef::try_new(
            ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
            ContainerKind::Chest,
            0,
            1,
        )
        .expect("container reference"),
        revision: 1,
        slots: ContainerSlots::Chest(slots),
    }
}

fn tool(item: u16, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count: 1,
        durability,
        components: None,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Probe {
    actors: Vec<(ActorKey, Option<ActorRecord>)>,
    cells: Vec<(BlockPos, Option<BlockObservation>)>,
    inventories: Vec<(ActorKey, Option<InventoryRecord>)>,
    progress: Vec<(ActorKey, Option<MiningProgress>)>,
    events: usize,
}

fn probe(context: &TickContext<'_>, actors: &[ActorKey], cells: &[BlockPos]) -> Probe {
    let view = context.read();
    Probe {
        actors: actors
            .iter()
            .map(|key| (*key, view.actor(*key).cloned()))
            .collect(),
        cells: cells
            .iter()
            .map(|pos| (*pos, view.observation(Dimension::OVERWORLD, *pos)))
            .collect(),
        inventories: actors
            .iter()
            .map(|key| (*key, view.inventory(*key).cloned()))
            .collect(),
        progress: actors
            .iter()
            .map(|key| (*key, view.mining(*key).cloned()))
            .collect(),
        events: context.events().len(),
    }
}

#[test]
fn intent_first_valid_wins_with_counts_and_no_effects() {
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let active_a = companion_id(1);
    let active_b = companion_id(2);
    let active_c = companion_id(3);
    let active_d = companion_id(4);
    let active_e = companion_id(5);
    let active_f = companion_id(6);
    let unknown = companion_id(7);
    let idle = companion_id(8);
    for (id, yaw) in [
        (active_a, 0.0),
        (active_b, 0.0),
        (active_c, 0.0),
        (active_d, 0.0),
        (active_e, 0.0),
        (active_f, 0.0),
    ] {
        context
            .stage(RuleEffect::Environment(environment()))
            .expect("environment");
        context
            .stage(RuleEffect::Actor(companion_actor(
                id,
                [2.5, 1.0, 0.5],
                yaw,
                ActorLifecycle::Active,
            )))
            .expect("actor");
    }
    context
        .stage(RuleEffect::Actor(companion_actor(
            idle,
            [2.5, 1.0, 0.5],
            0.0,
            ActorLifecycle::Pending,
        )))
        .expect("pending actor");
    let target = BlockPos::new(2, 1, 2);
    for action in [
        raw_envelope(active_a, 10, move_action(5, 0, false, 0.0)),
        envelope(active_a, 13, move_action(1, 0, false, 0.0)),
        raw_envelope(active_a, 16, move_action(0, 0, false, f32::NAN)),
        envelope(
            active_b,
            19,
            CompanionAction::Place {
                target,
                block: DIRT,
            },
        ),
        envelope(unknown, 22, move_action(1, 0, false, 0.0)),
        envelope(idle, 25, move_action(1, 0, false, 0.0)),
        envelope(
            active_c,
            28,
            CompanionAction::Place {
                target: BlockPos::new(2, 500, 2),
                block: DIRT,
            },
        ),
        envelope(active_d, 31, CompanionAction::Place { target, block: AIR }),
        envelope(
            active_e,
            34,
            CompanionAction::MineHold {
                target: BlockPos::new(2, -100, 2),
            },
        ),
        envelope(active_f, 37, CompanionAction::MineRelease),
    ] {
        context.preload_companion_action(action);
    }
    let keys = [
        ActorKey::Companion(active_a),
        ActorKey::Companion(active_b),
        ActorKey::Companion(active_c),
        ActorKey::Companion(active_d),
        ActorKey::Companion(active_e),
        ActorKey::Companion(active_f),
        ActorKey::Companion(unknown),
        ActorKey::Companion(idle),
    ];
    let before = probe(&context, &keys, &[target]);
    let report = provider::run(&mut context, intent_call()).expect("intent report");
    assert_eq!(
        report,
        PhaseReport {
            examined: 10,
            applied: 3,
            carried: 0,
            rejected: 7,
        }
    );
    assert_eq!(probe(&context, &keys, &[target]), before);
}

#[test]
fn wrong_shapes_refuse_before_effects() {
    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let id = companion_id(1);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(companion_actor(
            id,
            [2.5, 1.0, 0.5],
            0.0,
            ActorLifecycle::Active,
        )))
        .expect("actor");
    let key = ActorKey::Companion(id);
    let before = probe(&context, &[key], &[BlockPos::new(2, 1, 2)]);
    let wrong_phase = RuleCall {
        phase: RulePhase::PlayerCommand,
        actor: None,
        command: None,
        internal: None,
    };
    assert_eq!(
        provider::run(&mut context, wrong_phase).unwrap_err(),
        ServerError::InvalidInput {
            field: "companion_call"
        }
    );
    for phase in [
        RulePhase::CompanionIntent,
        RulePhase::CompanionMotion,
        RulePhase::CompanionPlacement,
    ] {
        let with_actor = RuleCall {
            phase,
            actor: Some(key),
            command: None,
            internal: None,
        };
        assert_eq!(
            provider::run(&mut context, with_actor).unwrap_err(),
            ServerError::InvalidInput {
                field: "companion_call"
            },
            "actor shape {phase:?}"
        );
    }
    let command = human_envelope(session);
    let with_command = RuleCall {
        phase: RulePhase::CompanionIntent,
        actor: None,
        command: Some(&command),
        internal: None,
    };
    assert_eq!(
        provider::run(&mut context, with_command).unwrap_err(),
        ServerError::InvalidInput {
            field: "companion_call"
        }
    );
    let interaction = AuthorityInteraction {
        session,
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        kind: InteractionKind::Door,
        sequence: 0,
    };
    let with_internal = RuleCall {
        phase: RulePhase::CompanionIntent,
        actor: None,
        command: None,
        internal: Some(&interaction),
    };
    assert_eq!(
        provider::run(&mut context, with_internal).unwrap_err(),
        ServerError::InvalidInput {
            field: "companion_call"
        }
    );
    assert_eq!(probe(&context, &[key], &[BlockPos::new(2, 1, 2)]), before);
}

#[test]
fn motion_steps_move_and_retains_yaw_neutral() {
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let mover = companion_id(1);
    let idler = companion_id(2);
    let (mover_key, idler_key) = motion_scene(&mut context, mover, idler);
    context.preload_companion_action(envelope(mover, 10, move_action(1, 0, false, 0.0)));
    let report = provider::run(&mut context, motion_call()).expect("motion report");
    assert_eq!(
        report,
        PhaseReport {
            examined: 2,
            applied: 2,
            carried: 0,
            rejected: 0,
        }
    );
    let moved = context.read().actor(mover_key).expect("mover").clone();
    assert!(
        moved.motion.position().get()[0] > 2.5,
        "strafe input moves +X like the player exit: {:?}",
        moved.motion.position().get()
    );
    assert_eq!(moved.motion.position().get()[2], 0.5);
    assert!(moved.motion.on_ground());
    assert_eq!(moved.look.yaw(), 0.0);
    let idle = context.read().actor(idler_key).expect("idler").clone();
    assert_eq!(idle.look.yaw(), 0.7, "neutral input retains yaw");
    assert!(idle.motion.on_ground());
    assert_eq!(context.read().runtime(mover_key), None);
    assert_eq!(context.read().runtime(idler_key), None);
    assert_eq!(context.read().mining(mover_key), None);
    assert_eq!(context.events().len(), 0);
}

const AIR_WALK_STEP: f32 = 0.098;
const HORIZON_GROUND_DRAG: f32 = 0.6 * 0.91;
const AIR_GROUND_SPEED: f32 = 0.1_f32;
const AIR_X_BITS: u32 = (2.5_f32 + ((0.98_f32 as f64) * AIR_GROUND_SPEED as f64) as f32).to_bits();
const AIR_VX_BITS: u32 =
    ((((0.98_f32 as f64) * AIR_GROUND_SPEED as f64) * HORIZON_GROUND_DRAG as f64) as f32).to_bits();
const SNOW_GROUND_SPEED: f32 = 0.1_f32 * 0.7_f32;
const SNOW_X_BITS: u32 =
    (2.5_f32 + ((0.98_f32 as f64) * SNOW_GROUND_SPEED as f64) as f32).to_bits();
const SNOW_VX_BITS: u32 = ((((0.98_f32 as f64) * SNOW_GROUND_SPEED as f64)
    * HORIZON_GROUND_DRAG as f64) as f32)
    .to_bits();

fn snow_walk_tick(
    context: &mut TickContext<'_>,
    mover: CompanionId,
    idler: CompanionId,
    foot: (u16, Option<u16>),
    support: u16,
    mover_on_ground: bool,
    mover_action: CompanionAction,
) -> (ActorRecord, ActorRecord, ActorRecord) {
    let (mover_key, idler_key) = motion_scene(context, mover, idler);
    let mut staged = companion_actor(mover, [2.5, 1.0, 0.5], 0.0, ActorLifecycle::Active);
    staged.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([2.5, 1.0, 0.5]).expect("position"),
        velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
        on_ground: mover_on_ground,
    });
    let baseline = staged.clone();
    context
        .stage(RuleEffect::Actor(staged))
        .expect("moving mover");
    let mut idler_staged = companion_actor(idler, [4.5, 1.0, 2.5], 0.0, ActorLifecycle::Active);
    idler_staged.motion = MotionState::new(MotionStateParts {
        position: FiniteVec3::try_new([4.5, 1.0, 2.5]).expect("position"),
        velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
        on_ground: true,
    });
    context
        .stage(RuleEffect::Actor(idler_staged))
        .expect("moving idler");
    let foot_pos = BlockPos::new(2, 1, 0);
    context.preload_block(observation(foot_pos, foot.0));
    context.preload_block(observation(BlockPos::new(2, 0, 0), support));
    if let Some(new) = foot.1 {
        let before = context
            .read()
            .observation(Dimension::OVERWORLD, foot_pos)
            .expect("foot before write");
        let write = BlockWrite::try_new(before, new).expect("foot write");
        let outcome = context
            .transaction()
            .try_system(SystemRule::Support, vec![write])
            .expect("foot system write");
        assert_eq!(outcome.changed.len(), 1, "exactly the foot cell changes");
    }
    context.preload_companion_action(envelope(mover, 10, mover_action));
    context.preload_companion_action(envelope(idler, 10, move_action(1, 0, false, 0.0)));
    assert_eq!(
        provider::run(context, motion_call()).expect("motion report"),
        PhaseReport {
            examined: 2,
            applied: 2,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(context.read().runtime(mover_key), None);
    assert_eq!(context.read().runtime(idler_key), None);
    assert_eq!(context.read().mining(mover_key), None);
    assert_eq!(context.read().mining(idler_key), None);
    assert_eq!(context.events().len(), 0);
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, foot_pos)
            .expect("foot after motion")
            .block,
        foot.1.unwrap_or(foot.0)
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, BlockPos::new(2, 0, 0))
            .expect("floor after motion")
            .block,
        support
    );
    assert_eq!(
        context.read().environment().expect("environment").tunables,
        RuleTunables::source_defaults()
    );
    (
        baseline,
        context.read().actor(mover_key).expect("mover").clone(),
        context.read().actor(idler_key).expect("idler").clone(),
    )
}

fn assert_only_motion_changed(baseline: &ActorRecord, moved: &ActorRecord) {
    let mut expected = baseline.clone();
    expected.motion = moved.motion;
    assert_eq!(&expected, moved, "snow step changes motion only");
}

#[test]
fn motion_snow_thick_native_displacement() {
    for (foot, x_bits, vx_bits) in [
        ((DEEP_SNOW_87, None), SNOW_X_BITS, SNOW_VX_BITS),
        ((DEEP_SNOW_88, None), SNOW_X_BITS, SNOW_VX_BITS),
        ((AIR, None), AIR_X_BITS, AIR_VX_BITS),
    ] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            foot,
            GRASS,
            true,
            move_action(1, 0, false, 0.0),
        );
        assert_eq!(
            moved.motion.position().get()[0].to_bits(),
            x_bits,
            "grounded walk over foot block {}",
            foot.0
        );
        assert_eq!(
            moved.motion.velocity().get()[0].to_bits(),
            vx_bits,
            "grounded walk over foot block {}",
            foot.0
        );
        assert_eq!(moved.motion.position().get()[1], 1.0);
        assert_eq!(moved.motion.position().get()[2], 0.5);
        assert!(moved.motion.on_ground());
        assert_eq!(moved.look.yaw(), 0.0);
        assert_only_motion_changed(&baseline, &moved);
        assert!(
            (idle.motion.position().get()[0] - (4.5 + AIR_WALK_STEP)).abs() < 1e-3,
            "idler keeps its own air walk: {:?}",
            idle.motion.position().get()
        );
        assert!(
            (idle.motion.velocity().get()[0] - (AIR_WALK_STEP * HORIZON_GROUND_DRAG)).abs() < 1e-4
        );
        assert!(idle.motion.on_ground());
        assert_eq!(idle.look.yaw(), 0.0);
    }
}

#[test]
fn motion_snow_guards_preserve_native_controls() {
    for base in [AIR, THIN_SNOW_85, THIN_SNOW_86] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            (base, None),
            GRASS,
            true,
            move_action(1, 0, false, 0.0),
        );
        assert_eq!(
            moved.motion.position().get()[0].to_bits(),
            AIR_X_BITS,
            "grounded walk over foot block {base}"
        );
        assert_eq!(
            moved.motion.velocity().get()[0].to_bits(),
            AIR_VX_BITS,
            "grounded walk over foot block {base}"
        );
        assert!(moved.motion.on_ground());
        assert_only_motion_changed(&baseline, &moved);
        assert!((idle.motion.position().get()[0] - (4.5 + AIR_WALK_STEP)).abs() < 1e-3);
        assert!(idle.motion.on_ground());
    }

    let mut state = authority();
    let mut context = harness_context(&mut state);
    let (_, air_airborne, _) = snow_walk_tick(
        &mut context,
        companion_id(1),
        companion_id(2),
        (AIR, None),
        GRASS,
        false,
        move_action(1, 0, false, 0.0),
    );
    for foot in [DEEP_SNOW_87, DEEP_SNOW_88] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            (foot, None),
            GRASS,
            false,
            move_action(1, 0, false, 0.0),
        );
        assert_eq!(
            moved.motion, air_airborne.motion,
            "airborne over foot block {foot} equals the air control exit"
        );
        assert!(moved.motion.position().get()[1] <= 1.0);
        assert_only_motion_changed(&baseline, &moved);
        assert!((idle.motion.position().get()[0] - (4.5 + AIR_WALK_STEP)).abs() < 1e-3);
        assert!(idle.motion.on_ground());
    }

    let mut state = authority();
    let mut context = harness_context(&mut state);
    let (_, air_neutral, _) = snow_walk_tick(
        &mut context,
        companion_id(1),
        companion_id(2),
        (AIR, None),
        GRASS,
        true,
        move_action(0, 0, false, 0.0),
    );
    for foot in [DEEP_SNOW_87, DEEP_SNOW_88] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            (foot, None),
            GRASS,
            true,
            move_action(0, 0, false, 0.0),
        );
        assert_eq!(
            moved.motion, air_neutral.motion,
            "neutral over foot block {foot} equals the air neutral exit"
        );
        assert!(
            moved.motion.velocity().get()[0].abs() < 1e-6,
            "neutral from rest stays stationary over foot block {foot}: {:?}",
            moved.motion.velocity().get()
        );
        assert!(
            (moved.motion.position().get()[0] - 2.5).abs() < 1e-6,
            "neutral from rest holds position over foot block {foot}: {:?}",
            moved.motion.position().get()
        );
        assert!(moved.motion.on_ground());
        assert_eq!(moved.look.yaw(), 0.0);
        assert_only_motion_changed(&baseline, &moved);
        assert!((idle.motion.position().get()[0] - (4.5 + AIR_WALK_STEP)).abs() < 1e-3);
        assert!(idle.motion.on_ground());
    }

    for foot in [DEEP_SNOW_87, DEEP_SNOW_88] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            (foot, None),
            GRASS,
            true,
            move_action(1, 0, true, 0.0),
        );
        assert_eq!(
            moved.motion.position().get()[0].to_bits(),
            SNOW_X_BITS,
            "jump over foot block {foot} still pays the snow walk"
        );
        assert_eq!(
            moved.motion.velocity().get()[0].to_bits(),
            SNOW_VX_BITS,
            "jump over foot block {foot} still pays the snow velocity"
        );
        assert!(moved.motion.position().get()[1] > 1.0);
        assert!(!moved.motion.on_ground());
        assert_only_motion_changed(&baseline, &moved);
        assert!((idle.motion.position().get()[0] - (4.5 + AIR_WALK_STEP)).abs() < 1e-3);
        assert!(idle.motion.on_ground());
    }
}

#[test]
fn motion_snow_reads_foot_not_support() {
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let (baseline, moved, _idle) = snow_walk_tick(
        &mut context,
        companion_id(1),
        companion_id(2),
        (AIR, None),
        DEEP_SNOW_87,
        true,
        move_action(1, 0, false, 0.0),
    );
    assert_eq!(
        moved.motion.position().get()[0].to_bits(),
        AIR_X_BITS,
        "snow under an air foot cell never slows the walk"
    );
    assert_eq!(
        moved.motion.velocity().get()[0].to_bits(),
        AIR_VX_BITS,
        "snow under an air foot cell never retunes velocity"
    );
    assert!(moved.motion.position().get()[1] <= 1.0);
    assert_only_motion_changed(&baseline, &moved);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    let (baseline, moved, _idle) = snow_walk_tick(
        &mut context,
        companion_id(1),
        companion_id(2),
        (DEEP_SNOW_87, None),
        GRASS,
        true,
        move_action(1, 0, false, 0.0),
    );
    assert_eq!(
        moved.motion.position().get()[0].to_bits(),
        SNOW_X_BITS,
        "snow in the foot cell on grass slows the walk"
    );
    assert_eq!(
        moved.motion.velocity().get()[0].to_bits(),
        SNOW_VX_BITS,
        "snow in the foot cell on grass retunes velocity"
    );
    assert!(moved.motion.on_ground());
    assert_only_motion_changed(&baseline, &moved);
}

#[test]
fn motion_snow_current_write_controls_native_step() {
    for (base, new, x_bits, vx_bits) in [
        (AIR, DEEP_SNOW_87, SNOW_X_BITS, SNOW_VX_BITS),
        (DEEP_SNOW_87, AIR, AIR_X_BITS, AIR_VX_BITS),
    ] {
        let mut state = authority();
        let mut context = harness_context(&mut state);
        let (baseline, moved, _idle) = snow_walk_tick(
            &mut context,
            companion_id(1),
            companion_id(2),
            (base, Some(new)),
            GRASS,
            true,
            move_action(1, 0, false, 0.0),
        );
        assert_eq!(
            moved.motion.position().get()[0].to_bits(),
            x_bits,
            "current write {base} -> {new} retunes the same tick"
        );
        assert_eq!(
            moved.motion.velocity().get()[0].to_bits(),
            vx_bits,
            "current write {base} -> {new} retunes the same tick"
        );
        assert!(moved.motion.on_ground());
        assert_only_motion_changed(&baseline, &moved);
    }
}

#[test]
fn mining_intents_stage_nothing_here() {
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let miner = companion_id(1);
    let (miner_key, _) = motion_scene(&mut context, miner, companion_id(2));
    let target = BlockPos::new(2, 1, 2);
    context.preload_companion_action(envelope(miner, 10, CompanionAction::MineHold { target }));
    let intent = provider::run(&mut context, intent_call()).expect("intent");
    assert_eq!(intent.applied, 1);
    assert_eq!(intent.rejected, 0);
    let before_yaw = context.read().actor(miner_key).expect("miner").look.yaw();
    provider::run(&mut context, motion_call()).expect("motion");
    assert_eq!(
        context.read().actor(miner_key).expect("miner").look.yaw(),
        before_yaw,
        "mining selection steps neutrally"
    );
    let placement = provider::run(&mut context, placement_call()).expect("placement");
    assert_eq!(
        placement,
        PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        }
    );
    assert_eq!(context.read().mining(miner_key), None);
    assert_eq!(context.events().len(), 0);
}

#[test]
fn placement_settles_in_id_order_with_atomic_refusals() {
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let first = companion_id(1);
    let second = companion_id(2);
    let stale = companion_id(3);
    let empty_handed = companion_id(4);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    for id in [first, second, stale, empty_handed] {
        context
            .stage(RuleEffect::Actor(companion_actor(
                id,
                [2.5, 1.0, 0.5],
                0.0,
                ActorLifecycle::Active,
            )))
            .expect("actor");
    }
    let shared = BlockPos::new(2, 1, 2);
    let taken = BlockPos::new(3, 1, 2);
    context.preload_block(observation(shared, AIR));
    context.preload_block(observation(taken, STONE));
    let mut first_inventory = InventoryRecord::empty();
    first_inventory.slots[0] = ItemStack {
        item: ITEM_DIRT,
        count: 3,
        durability: 0,
        components: None,
    };
    context.preload_inventory(ActorKey::Companion(first), first_inventory);
    let mut second_inventory = InventoryRecord::empty();
    second_inventory.slots[0] = ItemStack {
        item: ITEM_DIRT,
        count: 1,
        durability: 0,
        components: None,
    };
    context.preload_inventory(ActorKey::Companion(second), second_inventory);
    let mut stale_inventory = InventoryRecord::empty();
    stale_inventory.slots[0] = ItemStack {
        item: ITEM_DIRT,
        count: 1,
        durability: 0,
        components: None,
    };
    context.preload_inventory(ActorKey::Companion(stale), stale_inventory);
    context.preload_inventory(ActorKey::Companion(empty_handed), InventoryRecord::empty());
    for (id, tag, target) in [
        (empty_handed, 10u8, shared),
        (stale, 13u8, taken),
        (second, 16u8, shared),
        (first, 19u8, shared),
    ] {
        context.preload_companion_action(envelope(
            id,
            tag,
            CompanionAction::Place {
                target,
                block: DIRT,
            },
        ));
    }
    let intent = provider::run(&mut context, intent_call()).expect("intent");
    assert_eq!(intent.applied, 4);
    let report = provider::run(&mut context, placement_call()).expect("placement");
    assert_eq!(
        report,
        PhaseReport {
            examined: 4,
            applied: 1,
            carried: 0,
            rejected: 3,
        }
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, shared)
            .expect("cell")
            .block,
        DIRT,
        "lowest ID bytes commit first"
    );
    assert_eq!(
        context
            .read()
            .inventory(ActorKey::Companion(first))
            .expect("inventory")
            .slots[0],
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        "winner debits the first matching stack"
    );
    assert_eq!(
        context
            .read()
            .inventory(ActorKey::Companion(second))
            .expect("inventory")
            .slots[0],
        ItemStack {
            item: ITEM_DIRT,
            count: 1,
            durability: 0,
            components: None,
        },
        "losing claim keeps its item"
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, taken)
            .expect("cell")
            .block,
        STONE,
        "stale target keeps its block"
    );
    assert_eq!(context.events().len(), 0);
}

#[test]
fn neutral_hold_release_and_container_atomic() {
    let id = companion_id(1);
    let gate = CompanionTaskGate::try_new(CompanionTaskGateParts {
        companion_id: id,
        request_id: AgentRequestId::try_from_bytes(uuid(0xA1)).expect("request id"),
        run_id: RunId::try_from_bytes(uuid(0xB1)).expect("run id"),
        snapshot_id: SnapshotId::try_from_bytes(uuid(0xC1)).expect("snapshot id"),
        snapshot_digest: [0xAB; 32],
        generation: 5,
        attempt: 7,
    })
    .expect("gate");
    let mut ingress = CompanionIngress::try_new().expect("ingress");
    let mut late = CompanionActionEnvelope::try_new(CompanionActionEnvelopeParts {
        companion_id: id,
        source_tick: 10,
        request_id: gate.request_id(),
        run_id: gate.run_id(),
        snapshot_id: gate.snapshot_id(),
        generation: gate.generation(),
        attempt: gate.attempt(),
        snapshot_digest: gate.snapshot_digest(),
        action: CompanionAction::MineRelease,
    })
    .expect("gate-bound candidate");
    late.snapshot_digest = [0xCD; 32];
    assert_eq!(
        ingress.admit(&gate, 100, late).unwrap_err(),
        ServerError::InvalidInput {
            field: "snapshot_digest"
        }
    );
    assert_eq!(ingress.pending(), 0);
    let mut state = authority();
    let mut context = harness_context(&mut state);
    let report = provider::run(&mut context, intent_call()).expect("silent intent");
    assert_eq!(
        report,
        PhaseReport {
            examined: 0,
            applied: 0,
            carried: 0,
            rejected: 0,
        },
        "refused candidates never reach the view"
    );

    let mut state = authority();
    let mut context = harness_context(&mut state);
    let miner = companion_id(2);
    let (miner_key, _) = motion_scene(&mut context, miner, companion_id(3));
    let target = BlockPos::new(2, 1, 2);
    context.preload_block(observation(target, STONE));
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = tool(ITEM_STONE_PICKAXE, 100);
    context.preload_inventory(miner_key, inventory);
    context.preload_companion_action(envelope(miner, 43, CompanionAction::MineHold { target }));
    let mine_call = RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(miner_key),
        command: None,
        internal: None,
    };
    mine_provider::run(&mut context, mine_call).expect("first hold tick");
    assert!(matches!(
        context.read().mining(miner_key).expect("progress").state,
        server::contracts::MiningEntry::Active { ticks: 1, .. }
    ));
    provider::run(&mut context, intent_call()).expect("intent");
    provider::run(&mut context, motion_call()).expect("motion");
    provider::run(&mut context, placement_call()).expect("placement");
    assert!(matches!(
        context.read().mining(miner_key).expect("progress").state,
        server::contracts::MiningEntry::Active { ticks: 1, .. }
    ));
    mine_provider::run(&mut context, mine_call).expect("second hold tick");
    assert!(matches!(
        context.read().mining(miner_key).expect("progress").state,
        server::contracts::MiningEntry::Active { ticks: 2, .. }
    ));
    let carried = context.resident_snapshot();
    drop(context);
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .unwrap();
    for record in carried.actors {
        context.stage(RuleEffect::Actor(record)).unwrap();
    }
    for runtime in carried.runtimes.into_values() {
        context.stage(RuleEffect::Runtime(runtime)).unwrap();
    }
    for (key, inventory) in carried.inventories {
        context.preload_inventory(key, inventory);
    }
    for (actor, progress) in carried.mining {
        context
            .stage(RuleEffect::Mining {
                actor,
                progress: Some(progress),
            })
            .unwrap();
    }
    for observed in carried.blocks.into_values() {
        context.preload_block(observed);
    }
    context.preload_companion_action(envelope(miner, 46, CompanionAction::MineRelease));
    mine_provider::run(&mut context, mine_call).expect("release tick");
    assert_eq!(context.read().mining(miner_key), None);

    let mut state = authority();
    let mut context = harness_context(&mut state);
    let hauler = companion_id(4);
    let (hauler_key, _) = motion_scene(&mut context, hauler, companion_id(5));
    let chest = BlockPos::new(2, 1, 2);
    context.preload_block(observation(chest, CHEST));
    let mut full = InventoryRecord::empty();
    full.slots[0] = tool(ITEM_STONE_PICKAXE, 100);
    for slot in full.slots.iter_mut().skip(1) {
        *slot = ItemStack {
            item: ITEM_DIRT,
            count: 64,
            durability: 0,
            components: None,
        };
    }
    context.preload_inventory(hauler_key, full);
    context.preload_container(chest_record(
        chest,
        &[
            ItemStack {
                item: ITEM_DIRT,
                count: 3,
                durability: 0,
                components: None,
            },
            ItemStack {
                item: ITEM_STONE,
                count: 2,
                durability: 0,
                components: None,
            },
        ],
    ));
    context.preload_companion_action(envelope(
        hauler,
        49,
        CompanionAction::MineHold { target: chest },
    ));
    let haul_call = RuleCall {
        phase: RulePhase::MiningStep,
        actor: Some(hauler_key),
        command: None,
        internal: None,
    };
    for _ in 1..76u32 {
        mine_provider::run(&mut context, haul_call).expect("progress");
    }
    assert!(
        mine_provider::run(&mut context, haul_call).is_err(),
        "full container output refuses"
    );
    let saturated = context
        .read()
        .mining(hauler_key)
        .cloned()
        .expect("saturated progress");
    assert!(matches!(
        saturated.state,
        server::contracts::MiningEntry::Active { progress, .. } if progress >= 1.0
    ));
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, chest)
            .expect("cell")
            .block,
        CHEST,
        "refused container mining keeps its block"
    );
    assert_eq!(
        context
            .read()
            .inventory(hauler_key)
            .expect("inventory")
            .slots[0],
        tool(ITEM_STONE_PICKAXE, 100),
        "refused container mining never wears the tool"
    );
    provider::run(&mut context, intent_call()).expect("intent");
    provider::run(&mut context, motion_call()).expect("motion");
    provider::run(&mut context, placement_call()).expect("placement");
    assert_eq!(
        context.read().mining(hauler_key).expect("progress"),
        &saturated,
        "saturated progress survives the action phases"
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, chest)
            .expect("cell")
            .block,
        CHEST
    );
}
