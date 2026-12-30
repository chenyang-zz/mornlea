use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CompanionId, Dimension,
    FiniteVec3, HeldActions, HotbarSlot, LookAngles, MotionState, MotionStateParts, Movement,
    PlacementIntent, PlayerControl, PlayerControlParts, RejectReason, SurvivalState,
    SurvivalStateParts, Weather,
};
use protocol::{LoginStart, admit_login};
use server::contracts::*;
use server::core::mutation::{resolve_companion_place, resolve_mine, resolve_place};
use server::rules::world_mutation as provider;
use server::state::{AuthorityState, TickContext};
use storage::{CompanionBody, ItemStack, PlayerLocation, PlayerSave};

const AIR: u16 = 0;
const STONE: u16 = 2;
const DIRT: u16 = 3;
const BEDROCK: u16 = 5;
const DOOR_LOWER_NORTH_CLOSED: u16 = 66;
const DOOR_LOWER_NORTH_OPEN: u16 = 67;
const DOOR_UPPER: u16 = 70;
const BED_FOOT_EAST: u16 = 79;
const BED_HEAD_EAST: u16 = 83;
const ITEM_DIRT: u16 = 2;
const ITEM_DOOR: u16 = 43;
const ITEM_BED: u16 = 46;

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

fn companion_id() -> CompanionId {
    CompanionId::try_from_bytes(uuid(9)).expect("companion id")
}

fn overworld_key(pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    observation_at(pos, block, 1, 1)
}

fn observation_at(pos: BlockPos, block: u16, generation: u64, revision: u64) -> BlockObservation {
    BlockObservation::try_new(overworld_key(pos), generation, revision, pos, block)
        .expect("block observation")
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

fn player_actor(session: SessionKey, position: [f32; 3], yaw: f32, pitch: f32) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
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
        ActorBody::Player(player_body(position)),
    )
    .expect("player actor")
}

fn companion_actor(id: CompanionId, position: [f32; 3]) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Companion(id),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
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
        ActorBody::Companion(CompanionBody {
            id: storage::PlayerId::from_bytes(id.bytes()),
            dimension: 0,
            position,
            yaw: 0.0,
            pitch: 0.0,
            inventory: storage::Inventory::default(),
        }),
    )
    .expect("companion actor")
}

fn hotbar_inventory(slot: usize, item: u16, count: u8) -> InventoryRecord {
    let mut record = InventoryRecord::empty();
    record.slots[slot] = ItemStack {
        item,
        count,
        durability: 0,
        components: None,
    };
    record
}

fn south_intent() -> PlacementIntent {
    PlacementIntent::try_new(
        LookAngles::try_new(std::f32::consts::PI, 0.0).expect("look"),
        0,
    )
    .expect("placement intent")
}

fn envelope(session: SessionKey, sequence: u64, command: Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence,
        arrival_index: 0,
        command,
    })
    .expect("envelope")
}

fn place_call(envelope: &CommandEnvelope) -> RuleCall<'_> {
    RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: Some(envelope),
        internal: None,
    }
}

fn door_call(interaction: &AuthorityInteraction) -> RuleCall<'_> {
    RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: None,
        internal: Some(interaction),
    }
}

fn door_interaction(
    session: SessionKey,
    yaw: f32,
    pitch: f32,
    sequence: u64,
) -> AuthorityInteraction {
    AuthorityInteraction {
        session,
        look: LookAngles::try_new(yaw, pitch).expect("look"),
        kind: InteractionKind::Door,
        sequence,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Probe {
    cells: Vec<(BlockPos, Option<BlockObservation>)>,
    inventories: Vec<(ActorKey, Option<InventoryRecord>)>,
    events: usize,
}

fn probe(context: &TickContext<'_>, cells: &[BlockPos], actors: &[ActorKey]) -> Probe {
    let view = context.read();
    Probe {
        cells: cells
            .iter()
            .map(|pos| (*pos, view.observation(Dimension::OVERWORLD, *pos)))
            .collect(),
        inventories: actors
            .iter()
            .map(|key| (*key, view.inventory(*key).cloned()))
            .collect(),
        events: context.events().len(),
    }
}

fn south_scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    held: ItemStack,
    cells: &[(BlockPos, u16)],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            std::f32::consts::PI,
            0.0,
        )))
        .expect("actor");
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = held;
    context.preload_inventory(actor, inventory);
    for (pos, block) in cells {
        context.preload_block(observation(*pos, *block));
    }
    actor
}

#[test]
fn door_pair_and_internal_toggle() {
    let closed_upper = domain::BlockState::door(
        domain::HorizontalFacing::North,
        domain::DoorHalf::Upper,
        domain::DoorHinge::Left,
        false,
    )
    .id();
    let open_upper = domain::BlockState::door(
        domain::HorizontalFacing::North,
        domain::DoorHalf::Upper,
        domain::DoorHinge::Left,
        true,
    )
    .id();
    let lower = BlockPos::new(0, 65, 1);
    let upper = BlockPos::new(0, 66, 1);
    let cells = [
        BlockPos::new(0, 65, 0),
        lower,
        upper,
        BlockPos::new(0, 64, 1),
        BlockPos::new(0, 65, 2),
    ];
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DOOR,
            count: 1,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (lower, AIR),
            (upper, AIR),
            (BlockPos::new(0, 64, 1), STONE),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let placed = envelope(session, 1, Command::PlaceBlock(south_intent()));
    let report = provider::run(&mut context, place_call(&placed)).expect("door placed");
    assert_eq!(
        report,
        PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0
        }
    );
    let lower_after = context
        .read()
        .observation(Dimension::OVERWORLD, lower)
        .expect("lower half");
    assert_eq!(
        lower_after.block,
        domain::blocks::BlockState::door(
            domain::blocks::HorizontalFacing::North,
            domain::blocks::DoorHalf::Lower,
            domain::blocks::DoorHinge::Right,
            false,
        )
        .id()
    );
    assert_eq!(lower_after.revision, 2);
    let upper_after = context
        .read()
        .observation(Dimension::OVERWORLD, upper)
        .expect("upper half");
    assert_eq!(
        upper_after.block,
        domain::blocks::BlockState::door(
            domain::blocks::HorizontalFacing::North,
            domain::blocks::DoorHalf::Upper,
            domain::blocks::DoorHinge::Right,
            false,
        )
        .id()
    );
    assert_eq!(upper_after.revision, 2);
    assert_eq!(
        context.read().inventory(actor).expect("inventory").slots[0],
        ItemStack::default(),
        "one door item debited"
    );
    assert_eq!(context.events().len(), 0);

    let foot = BlockPos::new(15, 65, 0);
    let head = BlockPos::new(16, 65, 0);
    let bed_look = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, -1.4).expect("look");
    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [15.5, 66.0, 0.5],
            bed_look.yaw(),
            bed_look.pitch(),
        )))
        .expect("actor");
    let bed_actor = ActorKey::Player(session);
    context.preload_inventory(bed_actor, hotbar_inventory(0, ITEM_BED, 2));
    for (pos, block) in [
        (BlockPos::new(15, 67, 0), AIR),
        (BlockPos::new(15, 66, 0), AIR),
        (foot, AIR),
        (head, AIR),
        (BlockPos::new(15, 64, 0), STONE),
        (BlockPos::new(16, 64, 0), STONE),
    ] {
        context.preload_block(observation(pos, block));
    }
    let bed_intent = PlacementIntent::try_new(bed_look, 0).expect("bed intent");
    let bed_placed = envelope(session, 2, Command::PlaceBlock(bed_intent));
    let report = provider::run(&mut context, place_call(&bed_placed)).expect("bed placed");
    assert_eq!(report.applied, 1);
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, foot)
            .expect("foot cell")
            .block,
        BED_FOOT_EAST
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, head)
            .expect("head cell")
            .block,
        BED_HEAD_EAST
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, foot)
            .expect("foot cell")
            .revision,
        2
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, head)
            .expect("head cell")
            .revision,
        2
    );
    assert_eq!(
        context
            .read()
            .inventory(bed_actor)
            .expect("inventory")
            .slots[0]
            .count,
        1
    );

    let mut state = authority();
    let session = state
        .admit(admitted(3, "Cara"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (lower, DOOR_LOWER_NORTH_CLOSED),
            (upper, closed_upper),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 3);
    let report = provider::run(&mut context, door_call(&toggle)).expect("toggled open");
    assert_eq!(report.applied, 1);
    let lower_after = context
        .read()
        .observation(Dimension::OVERWORLD, lower)
        .expect("lower half");
    assert_eq!(lower_after.block, DOOR_LOWER_NORTH_OPEN);
    assert_eq!(lower_after.revision, 2);
    let upper_after = context
        .read()
        .observation(Dimension::OVERWORLD, upper)
        .expect("upper half");
    assert_eq!(
        upper_after.block,
        domain::blocks::BlockState::door(
            domain::blocks::HorizontalFacing::North,
            domain::blocks::DoorHalf::Upper,
            domain::blocks::DoorHinge::Left,
            true,
        )
        .id()
    );
    assert_eq!(
        upper_after.revision, 2,
        "the upper half updates atomically with the lower half"
    );
    assert_eq!(
        context.read().inventory(actor).expect("inventory").slots[0],
        ItemStack::default()
    );
    assert_eq!(context.events().len(), 0);

    let mut state = authority();
    let session = state
        .admit(admitted(4, "Dan"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 65.0, 0.5],
            std::f32::consts::PI,
            0.0,
        )))
        .expect("actor");
    let seer = ActorKey::Player(session);
    context.preload_inventory(seer, InventoryRecord::empty());
    let front_lower = BlockPos::new(0, 65, 1);
    let front_upper = BlockPos::new(0, 66, 1);
    let back_lower = BlockPos::new(0, 65, 2);
    let back_upper = BlockPos::new(0, 66, 2);
    let corridor = [
        BlockPos::new(0, 66, 0),
        front_lower,
        front_upper,
        back_lower,
        back_upper,
    ];
    for (pos, block) in [
        (BlockPos::new(0, 66, 0), AIR),
        (front_lower, DOOR_LOWER_NORTH_OPEN),
        (front_upper, open_upper),
        (back_lower, DOOR_LOWER_NORTH_CLOSED),
        (back_upper, closed_upper),
    ] {
        context.preload_block(observation(pos, block));
    }
    let before = probe(&context, &corridor, &[seer]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 10);
    let report = provider::run(&mut context, door_call(&toggle)).expect("behind pair opens");
    assert_eq!(report.applied, 1);
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, back_lower)
            .expect("back lower")
            .block,
        DOOR_LOWER_NORTH_OPEN,
        "only the closed pair behind the open pair toggles"
    );
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, back_upper)
            .expect("back upper")
            .block,
        domain::blocks::BlockState::door(
            domain::blocks::HorizontalFacing::North,
            domain::blocks::DoorHalf::Upper,
            domain::blocks::DoorHinge::Left,
            true,
        )
        .id(),
        "back upper toggles atomically with back lower"
    );
    let after = probe(&context, &corridor, &[seer]);
    for (index, pos) in corridor.iter().enumerate() {
        if *pos == back_lower || *pos == back_upper {
            continue;
        }
        assert_eq!(
            after.cells[index], before.cells[index],
            "front pair and eye cell stay unchanged at {pos:?}"
        );
    }
    assert_eq!(after.inventories, before.inventories);
    assert_eq!(after.events, before.events);

    let mut state = authority();
    let session = state
        .admit(admitted(11, "Kim"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 65.0, 0.5],
            std::f32::consts::PI,
            0.0,
        )))
        .expect("actor");
    let watcher = ActorKey::Player(session);
    context.preload_inventory(watcher, InventoryRecord::empty());
    let front = [BlockPos::new(0, 66, 0), front_lower, front_upper];
    for (pos, block) in [
        (BlockPos::new(0, 66, 0), AIR),
        (front_lower, DOOR_LOWER_NORTH_OPEN),
        (front_upper, open_upper),
    ] {
        context.preload_block(observation(pos, block));
    }
    let before = probe(&context, &front, &[watcher]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 12);
    assert!(provider::run(&mut context, door_call(&toggle)).is_err());
    assert_eq!(probe(&context, &front, &[watcher]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(5, "Eve"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (lower, DOOR_LOWER_NORTH_CLOSED),
            (upper, STONE),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let before = probe(&context, &cells, &[actor]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 5);
    assert!(provider::run(&mut context, door_call(&toggle)).is_err());
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(6, "Fay"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (lower, DOOR_LOWER_NORTH_CLOSED),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let ready_cells = [BlockPos::new(0, 65, 0), lower, BlockPos::new(0, 65, 2)];
    let before = probe(&context, &ready_cells, &[actor]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 6);
    assert!(provider::run(&mut context, door_call(&toggle)).is_err());
    assert_eq!(probe(&context, &ready_cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(7, "Gia"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let plain = [
        BlockPos::new(0, 65, 0),
        BlockPos::new(0, 65, 1),
        BlockPos::new(0, 65, 2),
    ];
    let before = probe(&context, &plain, &[actor]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 7);
    let report = provider::run(&mut context, door_call(&toggle)).expect("non-door no-op");
    assert_eq!(report.applied, 0);
    assert_eq!(probe(&context, &plain, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(8, "Hal"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), AIR),
            (BlockPos::new(0, 65, 2), AIR),
            (BlockPos::new(0, 65, 3), AIR),
            (BlockPos::new(0, 65, 4), AIR),
            (BlockPos::new(0, 65, 5), AIR),
            (BlockPos::new(0, 65, 6), AIR),
        ],
    );
    let reach_cells: Vec<BlockPos> = (0..=6).map(|z| BlockPos::new(0, 65, z)).collect();
    let before = probe(&context, &reach_cells, &[actor]);
    let toggle = door_interaction(session, std::f32::consts::PI, 0.0, 8);
    assert!(provider::run(&mut context, door_call(&toggle)).is_err());
    assert_eq!(probe(&context, &reach_cells, &[actor]), before);
}

#[test]
fn held_sneak_refuses_door_after_target_classification() {
    for (sneaking, target, expected) in [
        (true, DOOR_LOWER_NORTH_CLOSED, None),
        (false, DOOR_LOWER_NORTH_CLOSED, Some(1)),
        (true, STONE, Some(0)),
    ] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let lower = BlockPos::new(0, 65, 1);
        let upper = BlockPos::new(0, 66, 1);
        let actor = south_scene(
            &mut context,
            session,
            ItemStack::default(),
            &[
                (BlockPos::new(0, 65, 0), AIR),
                (lower, target),
                (upper, DOOR_UPPER),
            ],
        );
        let input = envelope(
            session,
            1,
            Command::PlayerInput(PlayerControl::new(PlayerControlParts {
                movement: Movement {
                    move_x: 0,
                    move_z: 0,
                    jump: false,
                },
                look: LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
                actions: HeldActions {
                    primary: false,
                    eating: false,
                    sprinting: false,
                    sneaking,
                },
            })),
        );
        server::rules::player_motion::run(
            &mut context,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&input),
                internal: None,
            },
        )
        .unwrap();
        let cells = [BlockPos::new(0, 65, 0), lower, upper];
        let before = probe(&context, &cells, &[actor]);
        let actor_before = context.read().actor(actor).unwrap().clone();
        let runtime_before = context.read().runtime(actor).unwrap().clone();
        let interaction = door_interaction(session, std::f32::consts::PI, 0.0, 2);
        let result = provider::run(&mut context, door_call(&interaction));
        match expected {
            None => {
                assert_eq!(
                    result,
                    Err(ServerError::InvalidInput {
                        field: "interaction"
                    })
                );
                assert_eq!(probe(&context, &cells, &[actor]), before);
            }
            Some(applied) => {
                assert_eq!(result.unwrap().applied, applied);
                if applied == 0 {
                    assert_eq!(probe(&context, &cells, &[actor]), before);
                } else {
                    assert_eq!(
                        context
                            .read()
                            .observation(Dimension::OVERWORLD, lower)
                            .unwrap()
                            .block,
                        DOOR_LOWER_NORTH_OPEN
                    );
                    assert_eq!(
                        context
                            .read()
                            .observation(Dimension::OVERWORLD, upper)
                            .unwrap()
                            .block,
                        domain::blocks::BlockState::door(
                            domain::blocks::HorizontalFacing::North,
                            domain::blocks::DoorHalf::Upper,
                            domain::blocks::DoorHinge::Left,
                            true,
                        )
                        .id()
                    );
                    assert_eq!(
                        probe(&context, &cells, &[actor]).inventories,
                        before.inventories
                    );
                    assert_eq!(context.events().len(), before.events);
                }
            }
        }
        assert_eq!(context.read().actor(actor), Some(&actor_before));
        assert_eq!(context.read().runtime(actor), Some(&runtime_before));
    }
}

#[test]
fn human_companion_collision_first_wins() {
    let contested = BlockPos::new(0, 65, 1);
    let cells = [BlockPos::new(0, 65, 0), contested, BlockPos::new(0, 65, 2)];

    let companion = companion_id();
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let player = ActorKey::Player(session);
    let companion_key = ActorKey::Companion(companion);
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            std::f32::consts::PI,
            0.0,
        )))
        .expect("actor");
    context
        .stage(RuleEffect::Actor(companion_actor(
            companion,
            [4.5, 64.0, 0.5],
        )))
        .expect("actor");
    context.preload_inventory(player, hotbar_inventory(0, ITEM_DIRT, 2));
    context.preload_inventory(companion_key, hotbar_inventory(3, ITEM_DIRT, 1));
    for (pos, block) in [
        (BlockPos::new(0, 65, 0), AIR),
        (contested, AIR),
        (BlockPos::new(0, 65, 2), STONE),
    ] {
        context.preload_block(observation(pos, block));
    }
    let placed = envelope(session, 1, Command::PlaceBlock(south_intent()));
    provider::run(&mut context, place_call(&placed)).expect("human committed");
    let before = probe(&context, &cells, &[player, companion_key]);
    let refused = resolve_companion_place(companion, contested, DIRT, &context.read());
    assert_eq!(refused, Err(RuleReject::Wire(RejectReason::Occupied)));
    assert_eq!(probe(&context, &cells, &[player, companion_key]), before);
    let committed = context
        .read()
        .observation(Dimension::OVERWORLD, contested)
        .expect("contested cell");
    assert_eq!(committed.block, DIRT);
    assert_eq!(committed.revision, 2);
    assert_eq!(
        context.read().inventory(player).expect("inventory").slots[0].count,
        1
    );
    assert_eq!(
        context
            .read()
            .inventory(companion_key)
            .expect("companion inventory")
            .slots[3]
            .count,
        1,
        "the loser keeps its item"
    );
    assert_eq!(context.events().len(), 0);

    let companion = companion_id();
    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .expect("session");
    let player = ActorKey::Player(session);
    let companion_key = ActorKey::Companion(companion);
    let mut context = harness_context(&mut state);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            std::f32::consts::PI,
            0.0,
        )))
        .expect("actor");
    context
        .stage(RuleEffect::Actor(companion_actor(
            companion,
            [4.5, 64.0, 0.5],
        )))
        .expect("actor");
    context.preload_inventory(player, hotbar_inventory(0, ITEM_DIRT, 2));
    context.preload_inventory(companion_key, hotbar_inventory(3, ITEM_DIRT, 1));
    for (pos, block) in [
        (BlockPos::new(0, 65, 0), AIR),
        (contested, AIR),
        (BlockPos::new(0, 65, 2), STONE),
    ] {
        context.preload_block(observation(pos, block));
    }
    let proposal = resolve_companion_place(companion, contested, DIRT, &context.read())
        .expect("companion place");
    let placed = envelope(session, 1, Command::PlaceBlock(south_intent()));
    provider::run(&mut context, place_call(&placed)).expect("human committed");
    let before = probe(&context, &cells, &[player, companion_key]);
    let refused = context.transaction().try_place(proposal);
    assert_eq!(refused, Err(RuleReject::StaleObservation));
    assert_eq!(probe(&context, &cells, &[player, companion_key]), before);
    let committed = context
        .read()
        .observation(Dimension::OVERWORLD, contested)
        .expect("contested cell");
    assert_eq!(committed.block, DIRT);
    assert_eq!(committed.revision, 2);
    assert_eq!(
        context.read().inventory(player).expect("inventory").slots[0].count,
        1,
        "the human winner debited once"
    );
    assert_eq!(
        context
            .read()
            .inventory(companion_key)
            .expect("companion inventory")
            .slots[3]
            .count,
        1,
        "the stale loser keeps its item"
    );
    assert_eq!(context.events().len(), 0);
}

#[test]
fn stale_missing_protected_duplicate_refused() {
    let target = BlockPos::new(0, 65, 1);
    let cells = [BlockPos::new(0, 65, 0), target, BlockPos::new(0, 65, 2)];

    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let resolved = resolve_place(actor, &south_intent(), &context.read()).expect("resolved place");
    context.preload_block(observation_at(target, AIR, 2, 1));
    let before = probe(&context, &cells, &[actor]);
    let refused = context.transaction().try_place(resolved);
    assert_eq!(refused, Err(RuleReject::StaleObservation));
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let resolved = resolve_place(actor, &south_intent(), &context.read()).expect("resolved place");
    for block in [STONE, AIR] {
        let current = context
            .read()
            .observation(Dimension::OVERWORLD, target)
            .expect("target");
        let advance = BlockWrite::try_new(current, block).expect("revision advance");
        context
            .transaction()
            .try_system(SystemRule::Support, vec![advance])
            .expect("unrelated write");
    }
    let before = probe(&context, &cells, &[actor]);
    let refused = context.transaction().try_place(resolved);
    assert_eq!(refused, Err(RuleReject::StaleObservation));
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(3, "Cara"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let before = probe(&context, &cells, &[actor]);
    let placed = envelope(session, 3, Command::PlaceBlock(south_intent()));
    assert!(provider::run(&mut context, place_call(&placed)).is_err());
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(4, "Dan"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack::default(),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), BEDROCK),
        ],
    );
    let before = probe(&context, &cells, &[actor]);
    let refused = resolve_mine(
        actor,
        &PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: LookAngles::try_new(std::f32::consts::PI, 0.0).expect("look"),
            actions: HeldActions {
                primary: true,
                eating: false,
                sprinting: false,
                sneaking: false,
            },
        }),
        &context.read(),
    );
    assert_eq!(refused, Err(RuleReject::Wire(RejectReason::ProtectedBlock)));
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(5, "Eve"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 1,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let placed = envelope(session, 5, Command::PlaceBlock(south_intent()));
    provider::run(&mut context, place_call(&placed)).expect("first settles");
    let before = probe(&context, &cells, &[actor]);
    assert!(provider::run(&mut context, place_call(&placed)).is_err());
    assert_eq!(probe(&context, &cells, &[actor]), before);
    assert_eq!(
        context
            .read()
            .observation(Dimension::OVERWORLD, target)
            .expect("target cell")
            .block,
        DIRT
    );

    let mut state = authority();
    let session = state
        .admit(admitted(6, "Fay"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let resolved = resolve_place(actor, &south_intent(), &context.read()).expect("resolved place");
    context
        .transaction()
        .try_place(resolved.clone())
        .expect("first commits");
    let before = probe(&context, &cells, &[actor]);
    let refused = context.transaction().try_place(resolved);
    assert_eq!(refused, Err(RuleReject::StaleObservation));
    assert_eq!(probe(&context, &cells, &[actor]), before);

    let mut state = authority();
    let session = state
        .admit(admitted(7, "Gus"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let before = probe(&context, &cells, &[actor]);
    let placed = envelope(session, 6, Command::PlaceBlock(south_intent()));
    assert!(
        provider::run(
            &mut context,
            RuleCall {
                phase: RulePhase::Publish,
                actor: None,
                command: Some(&placed),
                internal: None,
            }
        )
        .is_err()
    );
    assert!(
        provider::run(
            &mut context,
            RuleCall {
                phase: RulePhase::Interaction,
                actor: None,
                command: None,
                internal: None,
            }
        )
        .is_err()
    );
    let foreign = envelope(
        session,
        7,
        Command::SelectHotbar(HotbarSlot::new(4).expect("slot")),
    );
    assert!(provider::run(&mut context, place_call(&foreign)).is_err());
    let bed = AuthorityInteraction {
        session,
        look: LookAngles::try_new(std::f32::consts::PI, 0.0).expect("look"),
        kind: InteractionKind::Bed,
        sequence: 8,
    };
    assert!(provider::run(&mut context, door_call(&bed)).is_err());
    assert_eq!(probe(&context, &cells, &[actor]), before);
}

#[test]
fn mutation_before_fluid_support_order() {
    let target = BlockPos::new(0, 65, 1);
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = south_scene(
        &mut context,
        session,
        ItemStack {
            item: ITEM_DIRT,
            count: 2,
            durability: 0,
            components: None,
        },
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (target, AIR),
            (BlockPos::new(0, 65, 2), STONE),
        ],
    );
    let placed = envelope(session, 1, Command::PlaceBlock(south_intent()));
    provider::run(&mut context, place_call(&placed)).expect("placed");
    let read = context
        .read()
        .observation(Dimension::OVERWORLD, target)
        .expect("placed cell");
    assert_eq!(read.block, DIRT);
    assert_eq!(read.revision, 2);
    let hit = context
        .read()
        .observation(Dimension::OVERWORLD, BlockPos::new(0, 65, 2))
        .expect("hit cell");
    assert_eq!(hit.block, STONE);
    assert_eq!(hit.revision, 1);
    assert_eq!(
        context.read().inventory(actor).expect("inventory").slots[0].count,
        1
    );
    assert_eq!(context.events().len(), 0);
}

fn placement_preflight_source_scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    position: [f32; 3],
    look: LookAngles,
    item: u16,
    cells: &[(BlockPos, u16)],
) -> ActorKey {
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Environment(environment()))
        .unwrap();
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            position,
            look.yaw(),
            look.pitch(),
        )))
        .unwrap();
    context.preload_inventory(actor, hotbar_inventory(0, item, 2));
    for &(cell, block) in cells {
        context.preload_block(observation(cell, block));
    }
    actor
}

fn placement_preflight_source_refused(
    context: &TickContext<'_>,
    actor: ActorKey,
    look: LookAngles,
    cells: &[BlockPos],
    reason: RejectReason,
) {
    let before = probe(context, cells, &[actor]);
    let intent = PlacementIntent::try_new(look, 0).unwrap();
    assert_eq!(
        resolve_place(actor, &intent, &context.read()),
        Err(RuleReject::Wire(reason))
    );
    assert_eq!(probe(context, cells, &[actor]), before);
}

#[test]
fn placement_preflight_source_partner_readiness_before_fluid() {
    let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let mut context = harness_context(&mut state);
    let cells = [
        (BlockPos::new(0, 319, 0), AIR),
        (BlockPos::new(0, 319, 1), 27),
        (BlockPos::new(0, 319, 2), STONE),
    ];
    let actor = placement_preflight_source_scene(
        &mut context,
        session,
        [0.5, 318.0, 0.5],
        look,
        ITEM_DOOR,
        &cells,
    );
    placement_preflight_source_refused(
        &context,
        actor,
        look,
        &[cells[0].0, cells[1].0, cells[2].0, BlockPos::new(0, 320, 1)],
        RejectReason::ChunkNotReady,
    );

    let look = LookAngles::try_new(-std::f32::consts::FRAC_PI_2, -1.4).unwrap();
    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .unwrap();
    let mut context = harness_context(&mut state);
    let cells = [
        (BlockPos::new(15, 67, 0), AIR),
        (BlockPos::new(15, 66, 0), AIR),
        (BlockPos::new(15, 65, 0), 27),
        (BlockPos::new(15, 64, 0), STONE),
    ];
    let actor = placement_preflight_source_scene(
        &mut context,
        session,
        [15.1, 66.0, 0.5],
        look,
        ITEM_BED,
        &cells,
    );
    placement_preflight_source_refused(
        &context,
        actor,
        look,
        &[
            cells[0].0,
            cells[1].0,
            cells[2].0,
            cells[3].0,
            BlockPos::new(16, 65, 0),
        ],
        RejectReason::ChunkNotReady,
    );
}

#[test]
fn placement_preflight_bed_requires_solid_support_under_both_halves() {
    let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
    for (foot_support, head_support, expected_err) in [
        (AIR, STONE, Some(RejectReason::InvalidBlock)),
        (STONE, AIR, Some(RejectReason::InvalidBlock)),
        (STONE, STONE, None),
    ] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let cells = [
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), AIR),
            (BlockPos::new(0, 65, 2), STONE),
            (BlockPos::new(0, 64, 1), foot_support),
            (BlockPos::new(0, 64, 0), head_support),
        ];
        let actor = placement_preflight_source_scene(
            &mut context,
            session,
            [0.5, 64.0, 0.5],
            look,
            ITEM_BED,
            &cells,
        );
        let result = resolve_place(
            actor,
            &PlacementIntent::try_new(look, 0).unwrap(),
            &context.read(),
        );
        match expected_err {
            Some(reason) => {
                assert_eq!(result, Err(RuleReject::Wire(reason)));
                assert_eq!(context.read().inventory(actor).unwrap().slots[0].count, 2);
            }
            None => {
                let resolved = result.expect("bed with solid floor under both halves succeeds");
                context.transaction().try_place(resolved).unwrap();
                assert_eq!(
                    context
                        .read()
                        .block(Dimension::OVERWORLD, BlockPos::new(0, 65, 1)),
                    Some(78)
                );
                assert_eq!(
                    context
                        .read()
                        .block(Dimension::OVERWORLD, BlockPos::new(0, 65, 0)),
                    Some(82)
                );
                assert_eq!(context.read().inventory(actor).unwrap().slots[0].count, 1);
            }
        }
    }
}

#[test]
fn placement_preflight_source_outside_height_support_is_air() {
    for item in [ITEM_DOOR, 57] {
        let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let cells = [
            (BlockPos::new(0, -64, 0), AIR),
            (BlockPos::new(0, -64, 1), AIR),
            (BlockPos::new(0, -64, 2), STONE),
            (BlockPos::new(0, -63, 1), AIR),
        ];
        let actor = placement_preflight_source_scene(
            &mut context,
            session,
            [0.5, -65.5, 0.5],
            look,
            item,
            &cells,
        );
        placement_preflight_source_refused(
            &context,
            actor,
            look,
            &[
                cells[0].0,
                cells[1].0,
                cells[2].0,
                cells[3].0,
                BlockPos::new(0, -65, 1),
            ],
            RejectReason::InvalidBlock,
        );
    }
}

#[test]
fn placement_preflight_source_ordinary_partner_and_support_controls() {
    for fluid in [true, false] {
        let look = LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap();
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let cells = [
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 65, 1), if fluid { 27 } else { AIR }),
            (BlockPos::new(0, 65, 2), STONE),
            (BlockPos::new(0, 66, 1), AIR),
            (BlockPos::new(0, 64, 1), STONE),
        ];
        let actor = placement_preflight_source_scene(
            &mut context,
            session,
            [0.5, 64.0, 0.5],
            look,
            ITEM_DOOR,
            &cells,
        );
        if fluid {
            placement_preflight_source_refused(
                &context,
                actor,
                look,
                &[cells[0].0, cells[1].0, cells[2].0, cells[3].0, cells[4].0],
                RejectReason::Occupied,
            );
        } else {
            let resolved = resolve_place(
                actor,
                &PlacementIntent::try_new(look, 0).unwrap(),
                &context.read(),
            )
            .unwrap();
            context.transaction().try_place(resolved).unwrap();
            assert_eq!(
                context.read().block(Dimension::OVERWORLD, cells[1].0),
                Some(
                    domain::blocks::BlockState::door(
                        domain::blocks::HorizontalFacing::North,
                        domain::blocks::DoorHalf::Lower,
                        domain::blocks::DoorHinge::Right,
                        false,
                    )
                    .id()
                )
            );
            assert_eq!(
                context.read().block(Dimension::OVERWORLD, cells[3].0),
                Some(
                    domain::blocks::BlockState::door(
                        domain::blocks::HorizontalFacing::North,
                        domain::blocks::DoorHalf::Upper,
                        domain::blocks::DoorHinge::Right,
                        false,
                    )
                    .id()
                )
            );
            assert_eq!(context.read().inventory(actor).unwrap().slots[0].count, 1);
        }
    }
}
