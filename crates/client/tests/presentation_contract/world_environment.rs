use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, SessionEpoch,
};
use client::input::InputProjectionState;
use client::prediction::PlayerProjectionState;
use client::presentation::frame::WorldUiRecord;
use client::presentation::world_ui::environment::project_environment;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, DiagnosticProjectionState, EnvironmentView,
    ErrorClassCounters, LifecycleProjectionState, MovementIntent, OrderedRecord, Pose,
    ProducerIdentity, ProjectionOrder, ProjectionView, QueueCounters, StableRecordKey, WorldTopic,
    WorldUiView,
};
use client::session::ConfirmedMirror;
use client::session::mirror::MirrorProvider;
use domain::{
    ChunkPos, ContainerClosed, ContainerKind, ContainerRef, Dimension, DomainError, Event,
    FiniteVec3, FogType, LookAngles, MiningState, MotionState, MotionStateParts, PlayerState,
    PlayerStateParts, Season, Skybox, SurvivalState, SurvivalStateParts, Weather, WorldState,
    WorldStateParts,
};
use protocol::{KeepAlive, ServerPacket};

const EPOCH: u64 = 21;

fn world_state(
    day_phase_offset: u16,
    world_time_ticks: u64,
    weather: Weather,
    season: Season,
    season_progress: u8,
    temperature: i8,
) -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset,
        world_time_ticks,
        weather,
        season,
        season_progress,
        temperature,
    })
    .expect("checked world state")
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

fn player_event(tick: u64, world: WorldState) -> Event {
    player_event_at(tick, world, false)
}

fn player_event_at(tick: u64, world: WorldState, reset: bool) -> Event {
    player_event_in(Dimension::OVERWORLD, tick, world, reset)
}

fn player_event_in(dimension: Dimension, tick: u64, world: WorldState, reset: bool) -> Event {
    Event::PlayerState(PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: 0,
        dimension,
        motion: MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.0, 64.0, 0.0]).expect("finite fixture position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("finite fixture velocity"),
            on_ground: true,
        }),
        look: LookAngles::try_new(0.0, 0.0).expect("finite fixture look"),
        locomotion: domain::LocomotionState::default(),
        ready: true,
        reset,
        mining: MiningState::Idle,
        survival: survival(),
        world,
    }))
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

fn admitted_mirror(epoch: u64) -> MirrorProvider {
    let epoch = SessionEpoch::try_new(epoch).expect("epoch");
    let mut provider =
        MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits")).expect("mirror");
    provider.admit().expect("admitted session");
    provider
}

fn commit(provider: &mut MirrorProvider, event: Event) -> ConfirmedRevision {
    let next = provider.mirror().revision().get() + 1;
    let key = ObservationKey::try_new(provider.mirror().epoch(), ConfirmedRevision::new(next), 0)
        .expect("staged key");
    let staged =
        AcceptedObservation::try_new(key, None, packet(event), Vec::new()).expect("staged");
    provider.commit(&staged).expect("committed observation")
}

struct ViewFixture {
    input: InputProjectionState,
    player: PlayerProjectionState,
    audio: AudioProjectionState,
    lifecycle: LifecycleProjectionState,
    diagnostics: DiagnosticProjectionState,
    limits: ClientLimits,
}

impl ViewFixture {
    fn new(epoch: SessionEpoch, revision: ConfirmedRevision) -> Self {
        Self {
            input: InputProjectionState::try_new(1).expect("input projection state"),
            player: PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
                epoch,
                revision,
                confirmed_pose: Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).expect("finite pose"),
                predicted_pose: None,
                journal: Vec::new(),
                correction: None,
                look_ray: None,
                movement: MovementIntent::try_new(None, false).expect("movement intent"),
            })
            .expect("player projection state"),
            audio: AudioProjectionState::try_new().expect("audio projection state"),
            lifecycle: LifecycleProjectionState::try_new(1).expect("lifecycle projection state"),
            diagnostics: DiagnosticProjectionState::try_new(
                ProducerIdentity::try_new([0u8; 20], [0u8; 32]).expect("producer identity"),
                QueueCounters::default(),
                ErrorClassCounters::default(),
            )
            .expect("diagnostics projection state"),
            limits: ClientLimits::try_new().expect("limits"),
        }
    }

    fn view<'a>(
        &'a self,
        mirror: &'a ConfirmedMirror,
        observations: &'a [AcceptedObservation],
        epoch: SessionEpoch,
        revision: ConfirmedRevision,
    ) -> ProjectionView<'a> {
        ProjectionView::try_new(client::presentation::ProjectionViewParts {
            mirror,
            observations,
            input: &self.input,
            player: &self.player,
            audio: &self.audio,
            lifecycle: &self.lifecycle,
            diagnostics: &self.diagnostics,
            frame_epoch: epoch,
            frame_revision: revision,
            frame_index: 5,
            limits: &self.limits,
        })
        .expect("projection view")
    }

    fn view_of<'a>(&'a self, provider: &'a MirrorProvider) -> ProjectionView<'a> {
        let revision = ConfirmedRevision::new(provider.mirror().revision().get() + 1);
        self.view(
            provider.mirror(),
            provider.observations(),
            provider.mirror().epoch(),
            revision,
        )
    }
}

fn view_fixture() -> ViewFixture {
    ViewFixture::new(
        SessionEpoch::try_new(EPOCH).expect("epoch"),
        ConfirmedRevision::new(1),
    )
}

fn environment_view(entry: &OrderedRecord<WorldUiRecord>) -> EnvironmentView {
    match entry.record().view() {
        WorldUiView::Environment(state) => *state,
        other => panic!("environment record carries a foreign view tag: {other:?}"),
    }
}

fn assert_stable_key(entry: &OrderedRecord<WorldUiRecord>) {
    assert_eq!(
        *entry.stable_key(),
        StableRecordKey::World {
            topic: WorldTopic::Environment,
            identity: None,
        }
    );
}

fn assert_confirmed_order(entry: &OrderedRecord<WorldUiRecord>, revision: u64, ordinal: u32) {
    match entry.order() {
        ProjectionOrder::Confirmed {
            observation,
            record_ordinal,
        } => {
            assert_eq!(observation.epoch().get(), EPOCH);
            assert_eq!(observation.confirmed_revision().get(), revision);
            assert_eq!(*record_ordinal, ordinal);
        }
        other => panic!("environment record is server-sourced: {other:?}"),
    }
}

#[test]
fn boundary_values_project_exactly() {
    let boundary = world_state(23_999, 48_000, Weather::Thunder, Season::Winter, 255, -40);
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, player_event(17, boundary));

    let fixture = view_fixture();
    let view = fixture.view_of(&provider);
    let records = project_environment(&view).expect("one environment record projects");
    assert_eq!(records.len(), 1);

    let entry = &records[0];
    let projected = environment_view(entry);
    assert_eq!(
        projected,
        EnvironmentView::new(Dimension::OVERWORLD, boundary),
        "the complete published scalars and dimension"
    );
    assert_eq!(
        projected.world().day_phase_offset(),
        23_999,
        "the last in-cycle offset"
    );
    assert_eq!(projected.world().world_time_ticks(), 48_000);
    assert_eq!(
        projected.world().weather(),
        Weather::Thunder,
        "the highest weather kind"
    );
    assert_eq!(
        projected.world().season(),
        Season::Winter,
        "the highest season kind"
    );
    assert_eq!(
        projected.world().season_progress(),
        255,
        "the full-range progress"
    );
    assert_eq!(projected.world().temperature(), -40);
    assert_eq!(entry.record().header().operation(), FamilyOperation::Upsert);
    assert_eq!(
        entry.record().header().source_tick(),
        Some(17),
        "the actual server tick the publication carried"
    );
    assert_eq!(entry.record().header().epoch().get(), EPOCH);
    assert_eq!(
        entry.record().header().revision(),
        view.frame_revision(),
        "headers are rebased onto the coherent candidate revision"
    );
    assert_stable_key(entry);
    assert_confirmed_order(entry, 1, 0);
}

#[test]
fn domain_bounds_admit_extremes_and_reject_plus_one() {
    let day_length = 24_000u16;
    assert_eq!(
        WorldState::try_new(WorldStateParts {
            day_phase_offset: day_length,
            world_time_ticks: 0,
            weather: Weather::Clear,
            season: Season::Spring,
            season_progress: 0,
            temperature: 0,
        }),
        Err(DomainError::InvalidDayPhaseOffset),
        "an offset at the cycle length no longer names a phase inside it"
    );
    assert_eq!(
        Weather::try_new(3),
        Err(DomainError::InvalidWeather),
        "one above the highest published weather kind"
    );
    assert_eq!(
        Season::try_new(4),
        Err(DomainError::InvalidSeason),
        "one above the highest published season"
    );
    assert_eq!(Weather::try_new(2), Ok(Weather::Thunder));
    assert_eq!(Season::try_new(3), Ok(Season::Winter));

    let mut provider = admitted_mirror(EPOCH);
    let zero_offset = world_state(0, 0, Weather::Clear, Season::Spring, 0, i8::MIN);
    let hottest = world_state(1, u64::MAX, Weather::Clear, Season::Spring, 0, i8::MAX);
    commit(&mut provider, player_event(1, zero_offset));
    commit(&mut provider, player_event(2, hottest));

    let fixture = view_fixture();
    let records = project_environment(&fixture.view_of(&provider)).expect("the extremes project");
    assert_eq!(records.len(), 2);
    assert_eq!(
        environment_view(&records[0]),
        EnvironmentView::new(Dimension::OVERWORLD, zero_offset)
    );
    assert_eq!(environment_view(&records[0]).world().temperature(), i8::MIN);
    assert_eq!(
        environment_view(&records[1]),
        EnvironmentView::new(Dimension::OVERWORLD, hottest)
    );
    assert_eq!(environment_view(&records[1]).world().temperature(), i8::MAX);
    assert_eq!(
        environment_view(&records[1]).world().world_time_ticks(),
        u64::MAX
    );
}

#[test]
fn restore_returns_exact_prior_values_never_defaults() {
    let prior = world_state(1_000, 20_000, Weather::Clear, Season::Summer, 10, 5);
    let changed = world_state(2_000, 30_000, Weather::Rain, Season::Autumn, 200, -10);
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, player_event(50, prior));
    commit(&mut provider, player_event(60, changed));
    commit(&mut provider, player_event_at(70, prior, true));

    let fixture = view_fixture();
    let records = project_environment(&fixture.view_of(&provider)).expect("three records project");
    assert_eq!(records.len(), 3, "one record per confirmed publication");

    let restored = environment_view(&records[2]);
    assert_eq!(
        restored,
        EnvironmentView::new(Dimension::OVERWORLD, prior),
        "a restore returns the exact prior values, never defaults"
    );
    assert_ne!(
        restored,
        EnvironmentView::new(
            Dimension::OVERWORLD,
            WorldState::try_new(WorldStateParts {
                day_phase_offset: 0,
                world_time_ticks: 0,
                weather: Weather::Clear,
                season: Season::Spring,
                season_progress: 0,
                temperature: 0,
            })
            .expect("the zero world state")
        )
    );
    assert_ne!(
        restored,
        EnvironmentView::new(Dimension::OVERWORLD, changed),
        "the displaced values do not survive"
    );
    assert_eq!(
        environment_view(&records[0]),
        EnvironmentView::new(Dimension::OVERWORLD, prior)
    );
    assert_eq!(
        environment_view(&records[1]),
        EnvironmentView::new(Dimension::OVERWORLD, changed)
    );
    assert!(records[0].order() < records[1].order());
    assert!(records[1].order() < records[2].order());
    for entry in &records {
        assert_stable_key(entry);
    }
    assert_confirmed_order(&records[0], 1, 0);
    assert_confirmed_order(&records[1], 2, 0);
    assert_confirmed_order(&records[2], 3, 0);
    assert_eq!(records[2].record().header().source_tick(), Some(70));
}

#[test]
fn optional_source_tick_preserved_verbatim() {
    let morning = world_state(0, 100, Weather::Clear, Season::Spring, 0, 0);
    let evening = world_state(12_000, 100, Weather::Clear, Season::Spring, 0, 0);
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, player_event(0, morning));
    let mut observations = provider.observations().to_vec();
    observations.push(
        AcceptedObservation::try_new(
            ObservationKey::try_new(provider.mirror().epoch(), ConfirmedRevision::new(2), 0)
                .unwrap(),
            Some(0),
            packet(player_event(0, evening)),
            Vec::new(),
        )
        .unwrap(),
    );

    let fixture = view_fixture();
    let records = project_environment(&fixture.view(
        provider.mirror(),
        &observations,
        provider.mirror().epoch(),
        ConfirmedRevision::new(3),
    ))
    .expect("two records project");
    assert_eq!(records.len(), 2);
    assert_eq!(
        records[0].record().header().source_tick(),
        Some(0),
        "the legal zero tick is preserved, not dropped or shifted"
    );
    assert_eq!(records[1].record().header().source_tick(), Some(0));
    assert_eq!(
        environment_view(&records[0]),
        EnvironmentView::new(Dimension::OVERWORLD, morning)
    );
    assert_eq!(
        environment_view(&records[1]),
        EnvironmentView::new(Dimension::OVERWORLD, evening)
    );
    assert!(
        records[0].order() < records[1].order(),
        "equal ticks never decide order; the observation keys alone do"
    );

    let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
    let tickless = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(3), 0).expect("key"),
        None,
        packet(player_event(9, morning)),
        Vec::new(),
    )
    .expect("staged without a retained tick");
    let direct = project_environment(&fixture.view(
        provider.mirror(),
        &[tickless],
        epoch,
        ConfirmedRevision::new(3),
    ))
    .expect("the tickless observation projects");
    assert_eq!(direct.len(), 1, "no tick is required to project");
    assert_eq!(
        direct[0].record().header().source_tick(),
        None,
        "an absent tick stays absent; none is fabricated"
    );
}

#[test]
fn late_or_duplicate_inputs_leave_committed_state_unchanged() {
    let confirmed = world_state(600, 6_000, Weather::Thunder, Season::Winter, 128, -40);
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, player_event(30, confirmed));

    let fixture = view_fixture();
    let baseline = project_environment(&fixture.view_of(&provider)).expect("baseline projects");
    assert_eq!(baseline.len(), 1);

    let staged = |provider: &MirrorProvider, revision: u64, event: Event| {
        AcceptedObservation::try_new(
            ObservationKey::try_new(
                provider.mirror().epoch(),
                ConfirmedRevision::new(revision),
                0,
            )
            .expect("key"),
            None,
            packet(event),
            Vec::new(),
        )
        .expect("staged")
    };
    let later = world_state(7_000, 7_000, Weather::Clear, Season::Spring, 0, 0);
    assert!(
        provider
            .commit(&staged(&provider, 1, player_event(31, later)))
            .is_err(),
        "a revision the mirror already issued is a duplicate"
    );
    assert!(
        provider
            .commit(&staged(&provider, 0, player_event(31, later)))
            .is_err(),
        "a backward revision is a malformed observation identity"
    );
    assert_eq!(provider.mirror().revision().get(), 1);
    assert_eq!(provider.observations().len(), 1);
    assert_eq!(
        project_environment(&fixture.view_of(&provider)).expect("projection still succeeds"),
        baseline,
        "the refused inputs leave the projection unchanged"
    );
}

#[test]
fn reset_clears_projection_and_old_epoch_rejects_whole() {
    let mut provider = admitted_mirror(EPOCH);
    commit(
        &mut provider,
        player_event(1, world_state(0, 0, Weather::Clear, Season::Spring, 0, 0)),
    );

    let next_epoch_value = EPOCH + 1;
    let reset_provider = admitted_mirror(next_epoch_value);
    let fixture = view_fixture();
    assert!(
        project_environment(&fixture.view_of(&reset_provider))
            .expect("empty queue projects")
            .is_empty(),
        "a reset mirror carries no previous-session environment"
    );

    let next_epoch = SessionEpoch::try_new(next_epoch_value).expect("next epoch");
    let old_epoch_observation = provider.observations()[0].clone();
    assert_eq!(
        project_environment(&fixture.view(
            reset_provider.mirror(),
            &[old_epoch_observation],
            next_epoch,
            ConfirmedRevision::new(1)
        )),
        Err(ClientError::StaleEpoch),
        "an old-epoch observation never enters the new epoch's frame"
    );

    let mut fresh = admitted_mirror(next_epoch_value);
    let valid = commit(
        &mut fresh,
        player_event(2, world_state(0, 0, Weather::Clear, Season::Spring, 0, 0)),
    );
    assert_eq!(valid.get(), 1);
    let stale = provider.observations()[0].clone();
    assert_ne!(
        stale.key().epoch().get(),
        next_epoch_value,
        "the stale observation belongs to the reset-away epoch"
    );
    let mixed = vec![fresh.observations()[0].clone(), stale];
    assert_eq!(
        project_environment(&fixture.view(
            fresh.mirror(),
            &mixed,
            next_epoch,
            ConfirmedRevision::new(2)
        )),
        Err(ClientError::StaleEpoch),
        "a mixed queue rejects whole, never a partial prefix"
    );
}

#[test]
fn other_kinds_are_ignored_and_non_event_rejects_whole() {
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, closed_event(1));
    commit(&mut provider, closed_event(2));

    let fixture = view_fixture();
    assert!(
        project_environment(&fixture.view_of(&provider))
            .expect("foreign topics project no environment records")
            .is_empty(),
        "observations of other kinds are ignored wholesale"
    );

    let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
    let valid = provider.observations()[0].clone();
    let non_event = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(3), 0).expect("key"),
        None,
        ServerPacket::KeepAlive(KeepAlive::new(1).expect("checked keep-alive token")),
        Vec::new(),
    )
    .expect("staged with a non-publication packet");
    assert_eq!(
        project_environment(&fixture.view(
            provider.mirror(),
            &[valid, non_event],
            epoch,
            ConfirmedRevision::new(3)
        )),
        Err(ClientError::InvalidInput),
        "a packet that is not an event publication rejects without a partial prefix"
    );
}

#[test]
fn environment_view_tracks_dimension_transitions_and_derived_facts() {
    let overworld_world = world_state(1_000, 20_000, Weather::Clear, Season::Spring, 10, 5);
    let depths_world = world_state(13_000, 20_001, Weather::Rain, Season::Autumn, 200, -10);
    let returned_world = world_state(6_000, 20_002, Weather::Clear, Season::Summer, 40, 22);
    let mut provider = admitted_mirror(EPOCH);
    for (tick, dimension, world) in [
        (10, Dimension::OVERWORLD, overworld_world),
        (11, Dimension::DEPTHS, depths_world),
        (12, Dimension::OVERWORLD, returned_world),
    ] {
        commit(
            &mut provider,
            player_event_in(dimension, tick, world, false),
        );
    }

    let fixture = view_fixture();
    let records = project_environment(&fixture.view_of(&provider)).expect("three records project");
    assert_eq!(records.len(), 3);
    let expected = [
        (
            Dimension::OVERWORLD,
            overworld_world,
            Skybox::Overworld,
            FogType::Atmospheric,
        ),
        (
            Dimension::DEPTHS,
            depths_world,
            Skybox::None,
            FogType::Enclosed,
        ),
        (
            Dimension::OVERWORLD,
            returned_world,
            Skybox::Overworld,
            FogType::Atmospheric,
        ),
    ];
    for (entry, (dimension, world, skybox, fog_type)) in records.iter().zip(expected) {
        let view = environment_view(entry);
        assert_eq!(view, EnvironmentView::new(dimension, world));
        assert_eq!(view.dimension(), dimension);
        assert_eq!(view.world(), world);
        let facts = view.facts();
        assert_eq!(facts.skybox(), skybox);
        assert_eq!(facts.fog_type(), fog_type);
        assert_eq!(
            facts.allows_precipitation(),
            dimension == Dimension::OVERWORLD
        );
        assert_eq!(
            facts.skylight().has_skylight(),
            dimension == Dimension::OVERWORLD
        );
        assert_eq!(
            facts.coordinate_scale(),
            if dimension == Dimension::DEPTHS {
                8.0
            } else {
                1.0
            }
        );
    }
}
