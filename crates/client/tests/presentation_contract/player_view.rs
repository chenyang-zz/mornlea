use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, SessionEpoch,
};
use client::input::InputProjectionState;
use client::prediction::{PlayerProjectionState, PredictionReplay};
use client::presentation::family_player_view::project_player_view;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, CorrectionReason, DiagnosticProjectionState,
    ErrorClassCounters, FiniteRay, LifecycleProjectionState, MovementIntent, Pose,
    ProducerIdentity, ProjectionView, PublicationConsumption, QueueCounters,
};
use client::session::WorldConfirmed;
use client::session::mirror::MirrorProvider;
use domain::{
    BlockPos, ChunkPos, ChunkSnapshot, ChunkSnapshotParts, ContainerClosed, ContainerKind,
    ContainerRef, Dimension, Event, FiniteVec3, HeldActions, LocomotionState, LookAngles,
    MiningState, MiningStateParts, MotionState, MotionStateParts, Movement, PalettedSection,
    PlayerControl, PlayerControlParts, PlayerState, PlayerStateParts, Season, SurvivalState,
    SurvivalStateParts, Weather, WorldState, WorldStateParts, chunk_block_index,
};
use protocol::ServerPacket;

const EPOCH: u64 = 7;

fn walking_world() -> WorldConfirmed {
    let mut world = WorldConfirmed::default();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut sections =
                Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
            let mut words = vec![0u64; 1024];
            for y in 0..16 {
                for z in 0..16 {
                    for x in 0..16 {
                        let pos = BlockPos::new(cx * 16 + x, 3 * 16 - 64 + y, cz * 16 + z);
                        if pos.y() == -1 {
                            let index = chunk_block_index(pos) as usize % 4096;
                            words[index / 4] |= 2u64 << ((index % 4) * 15);
                        }
                    }
                }
            }
            sections[3] = PalettedSection::direct(words.into_boxed_slice()).unwrap();
            world
                .apply_snapshot(
                    &ChunkSnapshot::try_new(ChunkSnapshotParts {
                        dimension: Dimension::OVERWORLD,
                        chunk: ChunkPos::new(cx, cz),
                        revision: 1,
                        sections,
                        biomes: domain::uniform_biome_column(domain::BiomeId::PLAINS),
                    })
                    .unwrap(),
                    &limits(),
                )
                .unwrap();
        }
    }
    world
}

fn step_world(
    replay: &mut PredictionReplay,
    sequence: u64,
    control: PlayerControl,
    world: &WorldConfirmed,
) -> Result<client::prediction::StepWitness, ClientError> {
    replay.admit_through(sequence)?;
    replay.predict_world(sequence, control, world, Dimension::OVERWORLD)
}

fn epoch(value: u64) -> SessionEpoch {
    SessionEpoch::try_new(value).expect("nonzero epoch")
}

fn limits() -> ClientLimits {
    ClientLimits::try_new().expect("frozen limits")
}

fn look(yaw: f32, pitch: f32) -> LookAngles {
    LookAngles::try_new(yaw, pitch).expect("finite fixture look")
}

fn forward(yaw: f32) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 1,
            jump: false,
        },
        look: look(yaw, 0.0),
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn survival() -> SurvivalState {
    SurvivalState::try_new(SurvivalStateParts {
        health: 20,
        oxygen: 300,
        hunger: 20,
        saturation_zero: false,
        armor_points: 0,
        attack_ticker: 32,
        freeze_ticks: 0,
    })
    .expect("checked survival fixture")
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
    .expect("checked world fixture")
}

fn authority(
    tick: u64,
    last_sequence: u64,
    position: [f32; 3],
    look: LookAngles,
    ready: bool,
    mining: MiningState,
) -> PlayerState {
    PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: last_sequence,
        dimension: Dimension::OVERWORLD,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("finite fixture position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("finite fixture velocity"),
            on_ground: true,
        }),
        look,
        locomotion: LocomotionState::default(),
        ready,
        reset: false,
        mining,
        survival: survival(),
        world: world(),
    })
}

fn active_mining() -> MiningState {
    MiningState::try_new(MiningStateParts {
        active: true,
        target: BlockPos::new(2, 0, 3),
        progress: 0.4,
        harvestable: false,
        destroy_delay: 0,
    })
    .expect("checked active mining fixture")
}

fn closed_event(generation: u32) -> Event {
    Event::ContainerClosed(ContainerClosed::new(
        ContainerRef::try_new(ChunkPos::new(-3, 7), ContainerKind::Chest, 5, generation)
            .expect("checked container reference"),
    ))
}

fn packet(event: Event) -> ServerPacket {
    ServerPacket::try_from(event).expect("publication converts to its packet")
}

fn admitted_mirror(value: u64) -> MirrorProvider {
    let mut provider =
        MirrorProvider::new(epoch(value), limits()).expect("admitted mirror provider");
    provider.admit().expect("admitted session");
    provider
}

fn commit(
    provider: &mut MirrorProvider,
    value: u64,
    event: Event,
) -> (ConfirmedRevision, ObservationKey) {
    let next = provider.mirror().revision().get() + 1;
    let key =
        ObservationKey::try_new(epoch(value), ConfirmedRevision::new(next), 0).expect("staged key");
    let staged = AcceptedObservation::try_new(key, None, packet(event), Vec::new())
        .expect("staged observation");
    let revision = provider.commit(&staged).expect("committed observation");
    (revision, key)
}

struct ViewFixture {
    input: InputProjectionState,
    audio: AudioProjectionState,
    lifecycle: LifecycleProjectionState,
    diagnostics: DiagnosticProjectionState,
    limits: ClientLimits,
}

impl ViewFixture {
    fn new() -> Self {
        Self {
            input: InputProjectionState::try_new(1).expect("input projection state"),
            audio: AudioProjectionState::try_new().expect("audio projection state"),
            lifecycle: LifecycleProjectionState::try_new(1).expect("lifecycle state"),
            diagnostics: DiagnosticProjectionState::try_new(
                ProducerIdentity::try_new([0u8; 20], [0u8; 32]).expect("producer identity"),
                QueueCounters::default(),
                ErrorClassCounters::default(),
            )
            .expect("diagnostics projection state"),
            limits: limits(),
        }
    }

    fn view<'a>(
        &'a self,
        player: &'a PlayerProjectionState,
        mirror: &'a client::session::ConfirmedMirror,
        observations: &'a [AcceptedObservation],
        value: u64,
        revision: ConfirmedRevision,
    ) -> ProjectionView<'a> {
        ProjectionView::try_new(client::presentation::ProjectionViewParts {
            mirror,
            observations,
            input: &self.input,
            player,
            audio: &self.audio,
            lifecycle: &self.lifecycle,
            diagnostics: &self.diagnostics,
            frame_epoch: epoch(value),
            frame_revision: revision,
            frame_index: 5,
            limits: &self.limits,
        })
        .expect("projection view")
    }

    fn view_of<'a>(
        &'a self,
        player: &'a PlayerProjectionState,
        provider: &'a MirrorProvider,
        value: u64,
    ) -> ProjectionView<'a> {
        let revision = ConfirmedRevision::new(provider.mirror().revision().get() + 1);
        self.view(
            player,
            provider.mirror(),
            provider.observations(),
            value,
            revision,
        )
    }
}

#[test]
fn confirmed_pose_stays_authoritative_while_prediction_is_explicit() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    let adopted = replay
        .apply_world(&key, &begin, &world)
        .expect("the first authority begins prediction");
    assert!(
        adopted.reset(),
        "the first adoption is an authoritative reset"
    );

    replay.begin_frame();
    let control = forward(0.4);
    let witness = step_world(&mut replay, 1, control, &world).expect("journaled prediction step");
    let player = replay.projection().expect("attributable projection state");

    let fixture = ViewFixture::new();
    let view = fixture.view_of(&player, &provider, EPOCH);
    let records =
        project_player_view(&view).expect("an attributable player state projects one record");
    assert_eq!(records.len(), 1);
    let record = &records[0];

    assert_eq!(
        record.confirmed_pose().position(),
        begin.motion().position().get().map(f64::from),
        "the confirmed pose is the authority's exact pose"
    );
    assert_eq!(record.confirmed_pose().yaw(), f64::from(0.2f32));
    assert_eq!(record.confirmed_pose().pitch(), f64::from(-0.1f32));

    assert_eq!(record.predicted_pose(), Some(witness.pose()));
    let predicted = record
        .predicted_pose()
        .expect("the pending step is attributed");
    assert_ne!(
        predicted.position(),
        record.confirmed_pose().position(),
        "an unconfirmed pose is a distinct value, never relabeled confirmed"
    );

    assert_eq!(record.movement().control(), Some(&control));
    assert_eq!(record.movement().on_ground(), witness.on_ground());

    let ray = record.look_ray().expect("the projection carries its ray");
    assert_eq!(ray.origin(), predicted.position());
    assert_eq!(ray.look(), control.look());
    assert_eq!(ray.reach(), FiniteRay::MAX_REACH);

    let correction = record
        .correction()
        .expect("the adoption published a correction");
    assert_eq!(correction.reason(), CorrectionReason::AuthoritativeReset);
    assert_eq!(correction.last_input_sequence(), 0);
    assert_eq!(record.mining(), &MiningState::Idle);
    assert_eq!(record.header().operation(), FamilyOperation::Upsert);
    assert_eq!(record.header().epoch().get(), EPOCH);
    assert_eq!(record.header().revision(), view.frame_revision());
    assert_eq!(
        record.header().source_tick(),
        None,
        "the owner-persisted summary carries no source tick and none is invented"
    );
}

#[test]
fn acknowledged_correction_publishes_reason_and_sequence() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    let control = forward(0.4);
    step_world(&mut replay, 1, control, &world).expect("first journaled step");
    step_world(&mut replay, 2, control, &world).expect("second journaled step");

    let corrected = authority(
        2,
        1,
        [0.75, 0.0, 0.25],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, corrected_key) = commit(&mut provider, EPOCH, Event::PlayerState(corrected));
    let outcome = replay
        .apply_world(&corrected_key, &corrected, &world)
        .expect("the correction admits");
    assert_eq!(outcome.acknowledged(), 1);
    assert_eq!(outcome.replayed(), 1);

    let player = replay.projection().expect("attributable projection state");
    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];

    let correction = record.correction().expect("the correction is retained");
    assert_eq!(correction.reason(), CorrectionReason::AcknowledgedReplay);
    assert_eq!(
        correction.last_input_sequence(),
        1,
        "the correction names the last input sequence it covered"
    );
    assert_eq!(
        record.confirmed_pose().position(),
        corrected.motion().position().get().map(f64::from),
        "the adopted authority pose is the confirmed one"
    );
    let predicted = record
        .predicted_pose()
        .expect("the replayed step is still attributed");
    assert_eq!(record.predicted_pose(), player.predicted_pose());
    assert_ne!(predicted.position(), record.confirmed_pose().position());
    assert_eq!(
        record.header().source_tick(),
        None,
        "the owner-persisted summary carries no source tick and none is invented"
    );
}

#[test]
fn rejected_input_publishes_rejected_reason_and_sequence() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.0, 0.0),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    let control = forward(0.0);
    step_world(&mut replay, 1, control, &world).expect("first journaled step");
    step_world(&mut replay, 2, control, &world).expect("second journaled step");

    let removed = replay
        .reject_world(1, &world, Dimension::OVERWORLD)
        .expect("the rejection removes its prediction")
        .expect("the removed sequence is published");
    assert_eq!(removed.sequence(), 1);

    let player = replay.projection().expect("attributable projection state");
    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];

    let correction = record
        .correction()
        .expect("the rejection published a correction");
    assert_eq!(correction.reason(), CorrectionReason::RejectedInput);
    assert_eq!(correction.last_input_sequence(), 1);
    let predicted = record
        .predicted_pose()
        .expect("the replayed remainder stays attributed");
    assert_ne!(predicted.position(), record.confirmed_pose().position());
}

#[test]
fn exhausted_journal_publishes_no_prediction_and_never_relabels() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    let control = forward(0.4);
    step_world(&mut replay, 1, control, &world).expect("first journaled step");
    step_world(&mut replay, 2, control, &world).expect("second journaled step");

    let corrected = authority(
        2,
        2,
        [0.75, 0.0, 0.25],
        look(0.1, 0.0),
        true,
        MiningState::Idle,
    );
    let (_, corrected_key) = commit(&mut provider, EPOCH, Event::PlayerState(corrected));
    let outcome = replay
        .apply_world(&corrected_key, &corrected, &world)
        .expect("the acknowledgement admits");
    assert_eq!(outcome.acknowledged(), 2);
    assert_eq!(outcome.replayed(), 0);

    let player = replay
        .projection()
        .expect("the confirmed base still projects");
    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];

    assert_eq!(
        record.predicted_pose(),
        None,
        "an exhausted journal attributes no predicted pose"
    );
    assert_eq!(
        record.confirmed_pose().position(),
        corrected.motion().position().get().map(f64::from)
    );
    let correction = record
        .correction()
        .expect("the acknowledgement is retained");
    assert_eq!(correction.reason(), CorrectionReason::AcknowledgedReplay);
    assert_eq!(correction.last_input_sequence(), 2);
    let ray = record.look_ray().expect("the projection carries its ray");
    assert_eq!(
        ray.origin(),
        corrected.motion().position().get().map(f64::from)
    );
    assert_eq!(ray.look(), corrected.look());
    assert_eq!(record.movement().control(), None);
    assert_eq!(
        record.movement().on_ground(),
        corrected.motion().on_ground()
    );
}

#[test]
fn look_ray_is_always_inside_the_checked_finite_domain() {
    assert_eq!(
        FiniteRay::try_new([0.0; 3], look(0.0, 0.0), 0.0),
        Err(ClientError::InvalidInput),
        "a zero reach describes no ray"
    );
    assert_eq!(
        FiniteRay::try_new([0.0, f64::NAN, 0.0], look(0.0, 0.0), 6.0),
        Err(ClientError::InvalidInput),
        "a NaN origin is not finite"
    );
    assert!(
        LookAngles::try_new(f32::NAN, 0.0).is_err(),
        "a NaN look rejects before a ray can exist"
    );
    assert_eq!(
        FiniteRay::try_new([0.0; 3], look(0.0, 0.0), FiniteRay::MAX_REACH + 0.1),
        Err(ClientError::InvalidInput),
        "a reach beyond the accepted interaction distance rejects"
    );
    assert!(FiniteRay::try_new([0.0, 64.0, 0.0], look(0.0, 0.0), 6.0).is_ok());

    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");
    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    step_world(&mut replay, 1, forward(0.4), &world).expect("journaled prediction step");

    let player = replay.projection().expect("attributable projection state");
    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let ray = records[0]
        .look_ray()
        .expect("the projection carries its ray");
    assert!(ray.origin().iter().all(|value| value.is_finite()));
    assert!(ray.reach().is_finite() && ray.reach() > 0.0 && ray.reach() <= FiniteRay::MAX_REACH);
    assert_eq!(
        FiniteRay::try_new(ray.origin(), ray.look(), ray.reach()),
        Ok(*ray)
    );
}

#[test]
fn absent_ray_and_default_authority_publish_no_invented_values() {
    let mut provider = admitted_mirror(EPOCH);
    let _ = commit(&mut provider, EPOCH, closed_event(9));

    let player = PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
        epoch: epoch(EPOCH),
        revision: ConfirmedRevision::new(1),
        confirmed_pose: Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).expect("finite pose"),
        predicted_pose: None,
        journal: Vec::new(),
        correction: None,
        look_ray: None,
        movement: MovementIntent::try_new(None, true).expect("movement intent"),
    })
    .expect("checked player projection state");

    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(
        record.look_ray(),
        None,
        "no ray is invented for a state that carries none"
    );
    assert_eq!(
        record.mining(),
        &MiningState::Idle,
        "a directly constructed state carries the idle default authority"
    );
    assert_eq!(
        record.header().source_tick(),
        None,
        "no source tick is invented for the owner-persisted summary"
    );
    assert_eq!(record.predicted_pose(), None);
}

#[test]
fn not_ready_authority_publishes_no_correction_and_no_prediction() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let not_ready = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.0, 0.0),
        false,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(not_ready));
    replay
        .apply_world(&key, &not_ready, &world)
        .expect("the not-ready observation admits");

    let player = replay
        .projection()
        .expect("the not-ready base still projects");
    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(
        record.correction(),
        None,
        "a not-ready authority publishes no correction"
    );
    assert_eq!(record.predicted_pose(), None);
    assert_eq!(
        record.confirmed_pose().position(),
        not_ready.motion().position().get().map(f64::from)
    );
}

#[test]
fn stale_epoch_inputs_reject_whole_projection_without_partial_output() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");
    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.0, 0.0),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    let player = replay.projection().expect("attributable projection state");

    let fixture = ViewFixture::new();
    let fresh = EPOCH + 1;
    assert_eq!(
        project_player_view(&fixture.view_of(&player, &provider, fresh)),
        Err(ClientError::StaleEpoch),
        "an old-epoch player state rejects without partial output"
    );

    let stale = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch(fresh), ConfirmedRevision::new(2), 0).expect("key"),
        None,
        packet(closed_event(9)),
        Vec::new(),
    )
    .expect("staged in another epoch");
    let queue: Vec<AcceptedObservation> = provider.observations().to_vec();
    let extended_queue = [queue, vec![stale]].concat();
    assert_eq!(
        project_player_view(&fixture.view(
            &player,
            provider.mirror(),
            &extended_queue,
            EPOCH,
            ConfirmedRevision::new(2),
        )),
        Err(ClientError::StaleEpoch),
        "a foreign-epoch observation rejects without partial output"
    );

    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("still projects");
    assert_eq!(records.len(), 1);
}

#[test]
fn epoch_reset_clears_projection_and_republishes_authoritative_reset() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");
    let begin = authority(
        1,
        0,
        [0.5, 0.0, 0.5],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    step_world(&mut replay, 1, forward(0.4), &world).expect("journaled prediction step");
    assert!(
        replay
            .projection()
            .expect("attributable before reset")
            .predicted_pose()
            .is_some()
    );

    let fresh_epoch = EPOCH + 1;
    replay.reset_epoch(epoch(fresh_epoch)).expect("reset");
    assert!(
        matches!(replay.projection(), Err(ClientError::InvalidState)),
        "after the reset nothing is projectable — the view is cleared"
    );

    let mut fresh_provider = admitted_mirror(fresh_epoch);
    let fresh_begin = authority(
        5,
        0,
        [1.5, 0.0, 1.5],
        look(0.0, 0.0),
        true,
        MiningState::Idle,
    );
    let (_, fresh_key) = commit(
        &mut fresh_provider,
        fresh_epoch,
        Event::PlayerState(fresh_begin),
    );
    let adopted = replay
        .apply_world(&fresh_key, &fresh_begin, &world)
        .expect("the fresh authority begins prediction");
    assert!(adopted.reset());

    let player = replay.projection().expect("the fresh base projects");
    assert_eq!(player.epoch(), epoch(fresh_epoch));
    let fixture = ViewFixture::new();
    let records = project_player_view(&fixture.view_of(&player, &fresh_provider, fresh_epoch))
        .expect("projects");
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(
        record.predicted_pose(),
        None,
        "the reset cleared every pending prediction"
    );
    let correction = record
        .correction()
        .expect("the fresh adoption published a correction");
    assert_eq!(correction.reason(), CorrectionReason::AuthoritativeReset);
    assert_eq!(correction.last_input_sequence(), 0);
    assert_eq!(
        record.confirmed_pose().position(),
        fresh_begin.motion().position().get().map(f64::from)
    );
}

#[test]
fn mining_is_the_persisted_source_state_of_the_confirmed_base() {
    let world = walking_world();
    let mut provider = admitted_mirror(EPOCH);
    let mut replay = PredictionReplay::try_new(epoch(EPOCH), limits()).expect("replay owner");

    let swing = active_mining();
    let begin = authority(1, 0, [0.5, 0.0, 0.5], look(0.2, -0.1), true, swing);
    let (_, key) = commit(&mut provider, EPOCH, Event::PlayerState(begin));
    replay.apply_world(&key, &begin, &world).expect("begins");
    replay.begin_frame();
    step_world(&mut replay, 1, forward(0.4), &world).expect("journaled prediction step");
    let player = replay.projection().expect("attributable projection state");
    assert_eq!(player.mining(), &swing);

    let fixture = ViewFixture::new();
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].mining(), &swing);
    let active = match records[0].mining() {
        MiningState::Active(active) => *active,
        other => panic!("the authoritative swing is active: {other:?}"),
    };
    assert_eq!(active.target(), BlockPos::new(2, 0, 3));
    assert_eq!(active.progress().to_bits(), 0.4_f32.to_bits());
    assert!(!active.harvestable());

    let _ = commit(&mut provider, EPOCH, closed_event(9));
    let _ = commit(&mut provider, EPOCH, closed_event(10));
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].mining(),
        &swing,
        "elapsed frame revisions never advance authoritative mining progress"
    );

    let drained = PublicationConsumption::try_new(provider.observations().len(), 0, 0, 0)
        .expect("full drain cursor");
    provider.consume(&drained).expect("full drain consumes");
    assert!(
        provider.observations().is_empty(),
        "the queue is fully drained"
    );
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].mining(),
        &swing,
        "a fully drained queue never flips an active swing to idle"
    );
    assert_eq!(
        records[0].confirmed_pose().position(),
        begin.motion().position().get().map(f64::from),
        "the mining stays paired with the confirmed base's own pose"
    );

    let stopped = authority(
        2,
        1,
        [0.75, 0.0, 0.25],
        look(0.2, -0.1),
        true,
        MiningState::Idle,
    );
    let _ = commit(&mut provider, EPOCH, Event::PlayerState(stopped));
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].mining(),
        &swing,
        "a newer retained observation alone never replaces the persisted swing"
    );
    assert_eq!(
        records[0].confirmed_pose().position(),
        begin.motion().position().get().map(f64::from),
        "the record never pairs the base's mining with a newer observation's pose"
    );

    let observations = provider.observations().to_vec();
    let stopped_key = *observations
        .last()
        .expect("the newer player observation is retained")
        .key();
    replay
        .apply_world(&stopped_key, &stopped, &world)
        .expect("the newer authority admits");
    let player = replay.projection().expect("attributable projection state");
    let records =
        project_player_view(&fixture.view_of(&player, &provider, EPOCH)).expect("projects");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].mining(),
        &MiningState::Idle,
        "the newer authoritative confirmation ended the swing exactly"
    );
    assert_eq!(
        records[0].confirmed_pose().position(),
        stopped.motion().position().get().map(f64::from),
        "the replaced mining pairs with the newly confirmed pose"
    );
}

#[test]
fn project_player_view_publishes_confirmed_biome_from_mirror() {
    use domain::{BIOMES_PER_SECTION, BiomeId, BiomeSection, quart_cell_index};

    let mut provider = admitted_mirror(EPOCH);
    let mut biomes = domain::uniform_biome_column(BiomeId::PLAINS);
    let mut dense = [BiomeId::FOREST; BIOMES_PER_SECTION];
    dense[quart_cell_index(1, 0, 2)] = BiomeId::BIRCH_FOREST;
    biomes[4] = BiomeSection::from_dense(dense);

    let snapshot = ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::OVERWORLD,
        chunk: ChunkPos::new(0, 0),
        revision: 1,
        sections: Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap())),
        biomes,
    })
    .expect("checked snapshot");
    let _ = commit(&mut provider, EPOCH, Event::ChunkSnapshot(snapshot));

    let fixture = ViewFixture::new();

    // Confirmed pose in quart (1, 0, 2) => x in 4..8, y in 0..4, z in 8..12 => Birch Forest.
    let in_birch = PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
        epoch: epoch(EPOCH),
        revision: ConfirmedRevision::new(1),
        confirmed_pose: Pose::try_new([5.2, 1.5, 9.8], 0.0, 0.0).expect("pose"),
        predicted_pose: None,
        journal: Vec::new(),
        correction: None,
        look_ray: None,
        movement: MovementIntent::try_new(None, true).expect("movement"),
    })
    .expect("player")
    .with_world_dimension(Dimension::OVERWORLD);

    let records = project_player_view(&fixture.view_of(&in_birch, &provider, EPOCH))
        .expect("birch projection");
    assert_eq!(records[0].biome(), Some(BiomeId::BIRCH_FOREST));

    // Predicted pose overrides confirmed pose for biome lookup: x=0.5, y=1.5, z=0.5 => Forest.
    let predicted_forest =
        PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
            epoch: epoch(EPOCH),
            revision: ConfirmedRevision::new(1),
            confirmed_pose: Pose::try_new([5.2, 1.5, 9.8], 0.0, 0.0).expect("pose"),
            predicted_pose: Some(Pose::try_new([0.5, 1.5, 0.5], 0.0, 0.0).expect("pose")),
            journal: Vec::new(),
            correction: None,
            look_ray: None,
            movement: MovementIntent::try_new(None, true).expect("movement"),
        })
        .expect("player")
        .with_world_dimension(Dimension::OVERWORLD);

    let records = project_player_view(&fixture.view_of(&predicted_forest, &provider, EPOCH))
        .expect("forest projection");
    assert_eq!(records[0].biome(), Some(BiomeId::FOREST));

    // Absent chunk or absent world dimension produces None without inventing a biome.
    let unloaded = PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
        epoch: epoch(EPOCH),
        revision: ConfirmedRevision::new(1),
        confirmed_pose: Pose::try_new([64.5, 1.5, 64.5], 0.0, 0.0).expect("pose"),
        predicted_pose: None,
        journal: Vec::new(),
        correction: None,
        look_ray: None,
        movement: MovementIntent::try_new(None, true).expect("movement"),
    })
    .expect("player")
    .with_world_dimension(Dimension::OVERWORLD);
    assert_eq!(
        project_player_view(&fixture.view_of(&unloaded, &provider, EPOCH))
            .expect("unloaded projection")[0]
            .biome(),
        None
    );

    let no_dim = PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
        epoch: epoch(EPOCH),
        revision: ConfirmedRevision::new(1),
        confirmed_pose: Pose::try_new([5.2, 1.5, 9.8], 0.0, 0.0).expect("pose"),
        predicted_pose: None,
        journal: Vec::new(),
        correction: None,
        look_ray: None,
        movement: MovementIntent::try_new(None, true).expect("movement"),
    })
    .expect("player");
    assert_eq!(
        project_player_view(&fixture.view_of(&no_dim, &provider, EPOCH))
            .expect("no-dimension projection")[0]
            .biome(),
        None
    );
}
