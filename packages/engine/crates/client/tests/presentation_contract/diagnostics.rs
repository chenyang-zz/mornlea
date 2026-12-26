use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, RecordHeader,
    SessionEpoch,
};
use client::input::InputProjectionState;
use client::prediction::PlayerProjectionState;
use client::presentation::family_diagnostics::project_diagnostics;
use client::presentation::frame::DiagnosticRecord;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
    LifecycleProjectionState, MovementIntent, Pose, ProducerIdentity, ProjectionView,
    QueueCounters,
};
use client::session::{ConfirmedMirror, ConfirmedMirrorParts};
use protocol::{KeepAlive, ServerPacket};

const EPOCH: u64 = 7;

fn producer(source: u8, contract: u8) -> ProducerIdentity {
    ProducerIdentity::try_new([source; 20], [contract; 32]).expect("checked producer identity")
}

fn queues(input: u64, inbound_records: u64, preparation: u64) -> QueueCounters {
    QueueCounters::try_new(input, inbound_records, 0, 0, 0, 0, preparation)
        .expect("checked queue snapshot")
}

fn rejected(capacity: u64, io: u64) -> ErrorClassCounters {
    ErrorClassCounters::try_new(0, capacity, 0, 0, io, 0).expect("checked rejection snapshot")
}

fn epoch(value: u64) -> SessionEpoch {
    SessionEpoch::try_new(value).expect("checked epoch")
}

struct CounterOwnerDouble {
    epoch: SessionEpoch,
    input_events: u64,
    inbound_events: u64,
    preparation_events: u64,
    capacity_events: u64,
    io_events: u64,
}

impl CounterOwnerDouble {
    fn admitted(epoch_value: u64) -> Self {
        Self {
            epoch: epoch(epoch_value),
            input_events: 0,
            inbound_events: 0,
            preparation_events: 0,
            capacity_events: 0,
            io_events: 0,
        }
    }

    fn saturate_input_once(&mut self) {
        self.input_events = self.input_events.saturating_add(1);
    }

    fn reject_on_capacity_once(&mut self) {
        self.capacity_events = self.capacity_events.saturating_add(1);
    }

    fn reset(&mut self) {
        self.epoch = epoch(self.epoch.get() + 1);
        self.input_events = 0;
        self.inbound_events = 0;
        self.preparation_events = 0;
        self.capacity_events = 0;
        self.io_events = 0;
    }

    fn state(&self, producer: ProducerIdentity) -> DiagnosticProjectionState {
        DiagnosticProjectionState::try_new(
            producer,
            queues(
                self.input_events,
                self.inbound_events,
                self.preparation_events,
            ),
            rejected(self.capacity_events, self.io_events),
        )
        .expect("checked diagnostics projection state")
    }
}

struct ViewFixture {
    input: InputProjectionState,
    player: PlayerProjectionState,
    audio: AudioProjectionState,
    lifecycle: LifecycleProjectionState,
}

impl ViewFixture {
    fn new(epoch_value: u64, revision: u64) -> Self {
        Self {
            input: InputProjectionState::try_new(1).expect("input projection state"),
            player: PlayerProjectionState::try_new(
                epoch(epoch_value),
                ConfirmedRevision::new(revision),
                Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).expect("finite pose"),
                None,
                Vec::new(),
                None,
                None,
                MovementIntent::try_new(None, false).expect("movement intent"),
            )
            .expect("player projection state"),
            audio: AudioProjectionState::try_new().expect("audio projection state"),
            lifecycle: LifecycleProjectionState::try_new(1).expect("lifecycle projection state"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn view<'a>(
        &'a self,
        diagnostics: &'a DiagnosticProjectionState,
        mirror: &'a ConfirmedMirror,
        observations: &'a [AcceptedObservation],
        frame_epoch: SessionEpoch,
        frame_revision: ConfirmedRevision,
        frame_index: u64,
        limits: &'a ClientLimits,
    ) -> ProjectionView<'a> {
        ProjectionView::try_new(
            mirror,
            observations,
            &self.input,
            &self.player,
            &self.audio,
            &self.lifecycle,
            diagnostics,
            frame_epoch,
            frame_revision,
            frame_index,
            limits,
        )
        .expect("projection view")
    }
}

fn pending_mirror(epoch_value: u64) -> ConfirmedMirror {
    ConfirmedMirror::try_new(ConfirmedMirrorParts::pending(epoch(epoch_value)))
        .expect("pending mirror")
}

fn keep_alive_observation(revision: u64) -> AcceptedObservation {
    let key = ObservationKey::try_new(epoch(EPOCH), ConfirmedRevision::new(revision), 0)
        .expect("observation key");
    AcceptedObservation::try_new(
        key,
        Some(revision),
        ServerPacket::KeepAlive(KeepAlive::new(revision).expect("checked keep-alive token")),
        Vec::new(),
    )
    .expect("accepted observation")
}

#[test]
fn record_carries_identity_correlation_and_counter_snapshots_only() {
    let mut owner = CounterOwnerDouble::admitted(EPOCH);
    for _ in 0..3 {
        owner.saturate_input_once();
    }
    owner.inbound_events = 2;
    owner.preparation_events = 1;
    owner.reject_on_capacity_once();
    let identity = producer(0x11, 0x22);
    let state = owner.state(identity);

    let fixture = ViewFixture::new(EPOCH, 9);
    let mirror = pending_mirror(EPOCH);
    let observations = [keep_alive_observation(9)];
    let limits = ClientLimits::try_new().expect("frozen limits");
    let view = fixture.view(
        &state,
        &mirror,
        &observations,
        epoch(EPOCH),
        ConfirmedRevision::new(9),
        5,
        &limits,
    );
    let records = project_diagnostics(&view).expect("one diagnostics record");
    assert_eq!(records.len(), 1);

    let expected = DiagnosticRecord::try_new(
        RecordHeader::try_new(
            epoch(EPOCH),
            ConfirmedRevision::new(9),
            None,
            FamilyOperation::Upsert,
        )
        .expect("checked header"),
        identity,
        5,
        queues(3, 2, 1),
        rejected(1, 0),
    )
    .expect("checked expected record");
    assert_eq!(records[0], expected);
    assert_eq!(
        records[0].header().source_tick(),
        None,
        "a local diagnostics record fabricates no server tick"
    );
    assert_eq!(records[0].producer().source_sha(), [0x11; 20]);
    assert_eq!(records[0].producer().contract_sha(), [0x22; 32]);
    assert_eq!(records[0].frame_index(), 5);
}

#[test]
fn queue_saturation_counts_once_per_event_not_per_poll() {
    let mut owner = CounterOwnerDouble::admitted(EPOCH);
    for _ in 0..3 {
        owner.saturate_input_once();
    }
    let state = owner.state(producer(0x11, 0x22));

    let fixture = ViewFixture::new(EPOCH, 4);
    let mirror = pending_mirror(EPOCH);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(4),
        12,
        &limits,
    );
    let first = project_diagnostics(&view).expect("first poll projects");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].queue_high_water(), &queues(3, 0, 0));

    let second = project_diagnostics(&view).expect("second poll projects");
    assert_eq!(
        first, second,
        "a poll is not a saturation event: the published count never grows by projecting"
    );

    owner.saturate_input_once();
    let next_state = owner.state(producer(0x11, 0x22));
    let next_view = fixture.view(
        &next_state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(4),
        13,
        &limits,
    );
    let third = project_diagnostics(&next_view).expect("projection after one event");
    assert_eq!(
        third[0].queue_high_water(),
        &queues(4, 0, 0),
        "one saturation event advances the published high-water by exactly one"
    );
}

#[test]
fn reset_clears_epoch_scoped_counters_under_the_new_epoch() {
    let mut owner = CounterOwnerDouble::admitted(EPOCH);
    owner.saturate_input_once();
    owner.reject_on_capacity_once();
    let state = owner.state(producer(0x11, 0x22));

    let fixture = ViewFixture::new(EPOCH, 3);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let old_mirror = pending_mirror(EPOCH);
    let old_view = fixture.view(
        &state,
        &old_mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(3),
        2,
        &limits,
    );
    let old_records = project_diagnostics(&old_view).expect("pre-reset publication");
    assert_eq!(old_records[0].header().epoch(), epoch(EPOCH));
    assert_eq!(old_records[0].queue_high_water(), &queues(1, 0, 0));
    assert_eq!(old_records[0].rejected(), &rejected(1, 0));

    owner.reset();
    assert_eq!(owner.epoch.get(), EPOCH + 1);
    let reset_state = owner.state(producer(0x11, 0x22));
    let new_mirror = pending_mirror(EPOCH + 1);
    let new_view = fixture.view(
        &reset_state,
        &new_mirror,
        &[],
        owner.epoch,
        ConfirmedRevision::new(0),
        3,
        &limits,
    );
    let new_records = project_diagnostics(&new_view).expect("post-reset publication");
    assert_eq!(
        new_records[0].header().epoch(),
        epoch(EPOCH + 1),
        "the reset record carries the new epoch"
    );
    assert_eq!(
        new_records[0].queue_high_water(),
        &QueueCounters::default(),
        "reset clears every epoch-scoped queue counter"
    );
    assert_eq!(
        new_records[0].rejected(),
        &ErrorClassCounters::default(),
        "reset clears every epoch-scoped rejection counter"
    );
    assert_eq!(new_records[0].frame_index(), 3);
}

#[test]
fn unset_producer_identity_rejects_typed() {
    let fixture = ViewFixture::new(EPOCH, 2);
    let mirror = pending_mirror(EPOCH);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let unset = [
        ProducerIdentity::try_new([0u8; 20], [0u8; 32]).expect("checked identity"),
        ProducerIdentity::try_new([1u8; 20], [0u8; 32]).expect("checked identity"),
        ProducerIdentity::try_new([0u8; 20], [1u8; 32]).expect("checked identity"),
    ];
    for identity in unset {
        let state =
            DiagnosticProjectionState::try_new(identity, QueueCounters::default(), rejected(1, 0))
                .expect("checked state");
        let view = fixture.view(
            &state,
            &mirror,
            &[],
            epoch(EPOCH),
            ConfirmedRevision::new(2),
            1,
            &limits,
        );
        assert_eq!(
            project_diagnostics(&view),
            Err(ClientError::InvalidInput),
            "an identity naming no producer or no contract rejects typed"
        );
    }

    let attributed = producer(0x11, 0x22);
    let state =
        DiagnosticProjectionState::try_new(attributed, QueueCounters::default(), rejected(1, 0))
            .expect("checked state");
    let view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(2),
        1,
        &limits,
    );
    assert!(
        project_diagnostics(&view).is_ok(),
        "an attributed identity projects"
    );
}

#[test]
fn saturated_counter_publishes_incomplete_evidence_without_wrap() {
    let mut owner = CounterOwnerDouble::admitted(EPOCH);
    owner.input_events = u64::MAX - 1;
    owner.capacity_events = u64::MAX;
    owner.saturate_input_once();

    let state = owner.state(producer(0x11, 0x22));
    let fixture = ViewFixture::new(EPOCH, 6);
    let mirror = pending_mirror(EPOCH);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(6),
        9,
        &limits,
    );
    let records = project_diagnostics(&view).expect("a saturated snapshot still publishes");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].queue_high_water(),
        &queues(u64::MAX, 0, 0),
        "the maximum queue value is the incomplete-evidence report"
    );
    assert_eq!(
        records[0].rejected(),
        &rejected(u64::MAX, 0),
        "the maximum rejection value is the incomplete-evidence report"
    );

    owner.saturate_input_once();
    let next_state = owner.state(producer(0x11, 0x22));
    let next_view = fixture.view(
        &next_state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(6),
        10,
        &limits,
    );
    let next_records = project_diagnostics(&next_view).expect("saturation stays reportable");
    assert_eq!(
        next_records[0].queue_high_water(),
        &queues(u64::MAX, 0, 0),
        "one event past the maximum neither wraps nor lowers the report"
    );
}

#[test]
fn oversized_record_rejects_and_keeps_the_previous_publication() {
    let mut owner = CounterOwnerDouble::admitted(EPOCH);
    owner.saturate_input_once();
    let state = owner.state(producer(0x11, 0x22));

    let fixture = ViewFixture::new(EPOCH, 8);
    let mirror = pending_mirror(EPOCH);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(8),
        4,
        &limits,
    );
    let accepted = project_diagnostics(&view).expect("the frozen limits admit the record");
    assert_eq!(accepted.len(), 1);

    let tight = ClientLimits::try_new_with(
        ClientLimits::MAX_QUEUED_INPUT_EVENTS,
        ClientLimits::MAX_INBOUND_OBSERVATIONS,
        ClientLimits::MAX_INBOUND_BYTES,
        ClientLimits::MAX_OUTBOUND_COMMANDS,
        ClientLimits::MAX_OUTBOUND_BYTES,
        ClientLimits::MAX_PREDICTION_JOURNAL,
        ClientLimits::MAX_MESSAGE_WORK,
        ClientLimits::MAX_MESH_WORK,
        ClientLimits::MAX_PREPARATION_RESULTS,
        ClientLimits::MAX_PREPARATION_BYTES,
        ClientLimits::MAX_FAMILY_RECORDS,
        1,
    )
    .expect("tight but legal limits");
    let oversize_view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(8),
        5,
        &tight,
    );
    assert_eq!(
        project_diagnostics(&oversize_view),
        Err(ClientError::Capacity),
        "an oversized record rejects typed with no partial vector"
    );

    let after = project_diagnostics(&view).expect("the old publication still projects");
    assert_eq!(
        accepted, after,
        "the rejected projection leaves the previous publication intact"
    );
}

#[test]
fn pending_revision_zero_projects_the_local_record() {
    let state = CounterOwnerDouble::admitted(EPOCH).state(producer(0x11, 0x22));
    let fixture = ViewFixture::new(EPOCH, 0);
    let mirror = pending_mirror(EPOCH);
    let limits = ClientLimits::try_new().expect("frozen limits");
    let view = fixture.view(
        &state,
        &mirror,
        &[],
        epoch(EPOCH),
        ConfirmedRevision::new(0),
        0,
        &limits,
    );
    let records = project_diagnostics(&view).expect("revision zero admits diagnostics");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].header().revision(), ConfirmedRevision::new(0));
    assert_eq!(records[0].header().epoch(), epoch(EPOCH));
    assert_eq!(records[0].frame_index(), 0);
    assert_eq!(records[0].queue_high_water(), &QueueCounters::default());
}
