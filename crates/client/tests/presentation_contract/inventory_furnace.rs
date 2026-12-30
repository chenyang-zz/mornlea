use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, SessionEpoch,
};
use client::input::{ContainerToken, InputProjectionState};
use client::prediction::PlayerProjectionState;
use client::presentation::frame::InventoryUiRecord;
use client::presentation::inventory_ui::furnace::project_furnace;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
    InventoryTopic, InventoryUiView, LifecycleProjectionState, MovementIntent, OrderedRecord, Pose,
    ProducerIdentity, ProjectionOrder, ProjectionView, QueueCounters, StableRecordKey, UiOutcome,
};
use client::session::ConfirmedMirror;
use client::session::mirror::MirrorProvider;
use domain::{
    ChunkPos, CombatHit, CombatTarget, ContainerClosed, ContainerKind, ContainerRef, DomainError,
    Event, FurnaceState, FurnaceStateParts, HotbarSlot, InventoryState, InventoryStateParts,
    ItemStack,
};
use protocol::{KeepAlive, ServerPacket};

const EPOCH: u64 = 7;

const ITEM_RAW_IRON: u16 = 6;

const ITEM_COAL: u16 = 5;

const ITEM_IRON_INGOT: u16 = 7;

const ITEM_SAND: u16 = 18;

const ITEM_GLASS: u16 = 23;

const ITEM_CLAY: u16 = 27;

const ITEM_BRICK: u16 = 24;

const ITEM_STONE: u16 = 1;

fn furnace_ref(generation: u32) -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(-3, 7), ContainerKind::Furnace, 5, generation)
        .expect("checked furnace reference")
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack::try_new(item, count, 0).expect("checked item stack")
}

fn furnace_state(
    generation: u32,
    input: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    progress_ticks: u8,
    burn_ticks: u16,
) -> FurnaceState {
    FurnaceState::try_new(FurnaceStateParts {
        container: furnace_ref(generation),
        input,
        fuel,
        output,
        progress_ticks,
        burn_ticks,
        burn_total: burn_ticks,
    })
    .expect("checked furnace state")
}

fn transcript_state(generation: u32) -> FurnaceState {
    furnace_state(
        generation,
        stack(ITEM_RAW_IRON, 7),
        stack(ITEM_COAL, 2),
        stack(ITEM_IRON_INGOT, 5),
        137,
        1463,
    )
}

fn packet(event: Event) -> ServerPacket {
    ServerPacket::try_from(event).expect("publication converts to its packet")
}

fn timer_mutated_packet(progress_ticks: u8, burn_ticks: u16) -> ServerPacket {
    let mut record = protocol::FurnaceState::new(
        protocol::ContainerRef {
            dimension: 0,
            chunk_x: -3,
            chunk_z: 7,
            kind: protocol::CONTAINER_KIND_FURNACE,
            slot: 5,
            generation: 9,
        },
        stack(ITEM_RAW_IRON, 7),
        stack(ITEM_COAL, 2),
        stack(ITEM_IRON_INGOT, 5),
        137,
        1463,
        1600,
    )
    .expect("checked wire record before the mutation");
    record.progress_ticks = progress_ticks;
    record.burn_ticks = burn_ticks;
    ServerPacket::FurnaceState(record)
}

fn control_packet() -> ServerPacket {
    ServerPacket::KeepAlive(KeepAlive::new(1).expect("checked keep alive"))
}

fn admitted_mirror(epoch: u64) -> MirrorProvider {
    let epoch = SessionEpoch::try_new(epoch).expect("epoch");
    let mut provider =
        MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits")).expect("mirror");
    provider.admit().expect("admitted session");
    provider
}

fn commit(provider: &mut MirrorProvider, epoch: u64, event: Event) -> ConfirmedRevision {
    let next = provider.mirror().revision().get() + 1;
    let key = ObservationKey::try_new(
        SessionEpoch::try_new(epoch).expect("epoch"),
        ConfirmedRevision::new(next),
        0,
    )
    .expect("staged key");
    let staged =
        AcceptedObservation::try_new(key, None, packet(event), Vec::new()).expect("staged");
    provider.commit(&staged).expect("committed observation")
}

fn staged(epoch: u64, packet: ServerPacket, revision: u64) -> AcceptedObservation {
    AcceptedObservation::try_new(
        ObservationKey::try_new(
            SessionEpoch::try_new(epoch).expect("epoch"),
            ConfirmedRevision::new(revision),
            0,
        )
        .expect("staged key"),
        None,
        packet,
        Vec::new(),
    )
    .expect("staged")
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

    fn view_of<'a>(&'a self, provider: &'a MirrorProvider, epoch: u64) -> ProjectionView<'a> {
        let epoch = SessionEpoch::try_new(epoch).expect("epoch");
        let revision = ConfirmedRevision::new(provider.mirror().revision().get() + 1);
        self.view(provider.mirror(), provider.observations(), epoch, revision)
    }
}

fn view_fixture() -> ViewFixture {
    ViewFixture::new(
        SessionEpoch::try_new(EPOCH).expect("epoch"),
        ConfirmedRevision::new(1),
    )
}

fn assert_confirmed_order(entry: &OrderedRecord<InventoryUiRecord>, revision: u64, ordinal: u32) {
    match entry.order() {
        ProjectionOrder::Confirmed {
            observation,
            record_ordinal,
        } => {
            assert_eq!(observation.epoch().get(), EPOCH);
            assert_eq!(observation.confirmed_revision().get(), revision);
            assert_eq!(*record_ordinal, ordinal);
        }
        other => panic!("furnace record is server-sourced: {other:?}"),
    }
}

fn furnace_view(entry: &OrderedRecord<InventoryUiRecord>) -> FurnaceState {
    match entry.record().view() {
        InventoryUiView::Furnace(state) => state.clone(),
        other => panic!("furnace record carries a foreign view tag: {other:?}"),
    }
}

fn assert_same_source_record(
    left: &OrderedRecord<InventoryUiRecord>,
    right: &OrderedRecord<InventoryUiRecord>,
) {
    assert_eq!(left.record().view(), right.record().view());
    assert_eq!(left.record().token(), right.record().token());
    assert_eq!(left.record().outcome(), right.record().outcome());
    assert_eq!(left.stable_key(), right.stable_key());
    assert_eq!(left.order(), right.order());
}

#[test]
fn furnace_open_projects_complete_state_with_local_token() {
    let mut provider = admitted_mirror(EPOCH);
    let reference = furnace_ref(9);
    let opened = transcript_state(9);
    let staged_revision = commit(&mut provider, EPOCH, Event::FurnaceState(opened.clone()));
    assert_eq!(staged_revision.get(), 1);
    assert_eq!(
        provider.mirror().container_revision(&reference),
        Some(ConfirmedRevision::new(1))
    );

    let fixture = view_fixture();
    let view = fixture.view_of(&provider, EPOCH);
    let records = project_furnace(&view).expect("one furnace publication projects one record");
    assert_eq!(records.len(), 1);

    let entry = &records[0];
    assert_eq!(
        furnace_view(entry),
        opened,
        "the complete checked payload survives"
    );
    assert_eq!(furnace_view(entry).input(), stack(ITEM_RAW_IRON, 7));
    assert_eq!(furnace_view(entry).fuel(), stack(ITEM_COAL, 2));
    assert_eq!(furnace_view(entry).output(), stack(ITEM_IRON_INGOT, 5));
    assert_eq!(furnace_view(entry).progress_ticks(), 137);
    assert_eq!(furnace_view(entry).burn_ticks(), 1463);
    assert_eq!(furnace_view(entry).container(), reference);
    assert_eq!(
        furnace_view(entry).container().kind(),
        ContainerKind::Furnace
    );
    assert_eq!(
        furnace_view(entry).container().chunk(),
        ChunkPos::new(-3, 7),
        "the chunk position survives"
    );
    assert_eq!(furnace_view(entry).container().slot(), 5);
    assert_eq!(furnace_view(entry).container().generation(), 9);

    let token = entry
        .record()
        .token()
        .expect("an open view carries its local attribution")
        .to_owned();
    assert_eq!(
        token,
        ContainerToken::try_new(
            SessionEpoch::try_new(EPOCH).expect("epoch"),
            reference,
            ConfirmedRevision::new(1),
        )
        .expect("checked token")
    );
    assert_eq!(token.epoch().get(), EPOCH);
    assert_eq!(token.reference(), reference);
    assert_eq!(
        token.confirmed_revision(),
        provider
            .mirror()
            .container_revision(&reference)
            .expect("the mirror still holds the view"),
        "the token is the mirror's actual local attribution, never fabricated"
    );
    assert!(
        token.confirmed_revision() != view.frame_revision(),
        "the local view revision is distinct from the coherent frame revision"
    );

    assert_eq!(entry.record().header().operation(), FamilyOperation::Upsert);
    assert_eq!(
        entry.record().header().source_tick(),
        None,
        "a furnace publication carries no server tick and none is invented"
    );
    assert_eq!(entry.record().header().epoch().get(), EPOCH);
    assert_eq!(
        entry.record().header().revision(),
        view.frame_revision(),
        "headers are rebased onto the coherent candidate revision"
    );
    assert_eq!(
        entry.record().outcome(),
        None,
        "a furnace publication carries no command outcome"
    );
    assert!(
        !matches!(
            entry.record().outcome(),
            Some(UiOutcome::Rejected { .. }) | Some(UiOutcome::PlacementAccepted { .. })
        ),
        "no furnace publication fabricates a command outcome"
    );
    assert_eq!(
        *entry.stable_key(),
        StableRecordKey::Inventory {
            topic: InventoryTopic::Furnace,
            identity: Some(reference),
        }
    );
    assert_confirmed_order(entry, 1, 0);
}

#[test]
fn furnace_material_states_project_verbatim() {
    let materials = [
        (
            stack(ITEM_RAW_IRON, 7),
            stack(ITEM_IRON_INGOT, 5),
            "raw iron smelts to an iron ingot",
        ),
        (
            stack(ITEM_SAND, 6),
            stack(ITEM_GLASS, 4),
            "sand smelts to glass",
        ),
        (
            stack(ITEM_CLAY, 3),
            stack(ITEM_BRICK, 2),
            "clay smelts to brick",
        ),
    ];
    for (input, output, label) in materials {
        let mut provider = admitted_mirror(EPOCH);
        let published = furnace_state(
            9,
            input.clone(),
            stack(ITEM_COAL, 2),
            output.clone(),
            137,
            1463,
        );
        commit(&mut provider, EPOCH, Event::FurnaceState(published.clone()));

        let fixture = view_fixture();
        let records = project_furnace(&fixture.view_of(&provider, EPOCH)).expect(label);
        assert_eq!(records.len(), 1, "{label}");
        assert_eq!(furnace_view(&records[0]), published, "{label}");
        assert_eq!(furnace_view(&records[0]).input(), input.clone(), "{label}");
        assert_eq!(
            furnace_view(&records[0]).output(),
            output.clone(),
            "{label}"
        );
        assert_eq!(
            furnace_view(&records[0]).fuel(),
            stack(ITEM_COAL, 2),
            "{label}"
        );
    }
}

#[test]
fn checked_timer_bounds_admit_extremes_reject_plus_one() {
    let mut provider = admitted_mirror(EPOCH);
    let extremes = furnace_state(
        9,
        stack(ITEM_RAW_IRON, 7),
        stack(ITEM_COAL, 2),
        stack(ITEM_IRON_INGOT, 5),
        199,
        1600,
    );
    commit(&mut provider, EPOCH, Event::FurnaceState(extremes.clone()));

    let fixture = view_fixture();
    let records = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("the admitted timer extremes project");
    assert_eq!(records.len(), 1);
    assert_eq!(furnace_view(&records[0]), extremes);
    assert_eq!(furnace_view(&records[0]).progress_ticks(), 199);
    assert_eq!(furnace_view(&records[0]).burn_ticks(), 1600);

    let parts = |progress_ticks: u8, burn_ticks: u16| FurnaceStateParts {
        container: furnace_ref(9),
        input: stack(ITEM_RAW_IRON, 7),
        fuel: stack(ITEM_COAL, 2),
        output: stack(ITEM_IRON_INGOT, 5),
        progress_ticks,
        burn_ticks,
        burn_total: burn_ticks,
    };
    assert_eq!(
        FurnaceState::try_new(parts(200, 1463)),
        Err(DomainError::InvalidFurnaceTimers),
        "a progress at the smelt requirement rejects typed"
    );
    assert_eq!(
        FurnaceState::try_new(parts(137, 1601)),
        Err(DomainError::InvalidFurnaceTimers),
        "a burn time above the full tank rejects typed"
    );

    for mutated in [
        timer_mutated_packet(200, 1463),
        timer_mutated_packet(137, 1601),
    ] {
        let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
        let mut queue: Vec<AcceptedObservation> = provider.observations().to_vec();
        queue.push(staged(EPOCH, mutated, 2));
        assert_eq!(
            project_furnace(&fixture.view(
                provider.mirror(),
                &queue,
                epoch,
                ConfirmedRevision::new(2)
            )),
            Err(ClientError::InvalidInput),
            "a timer mutated past a bound rejects without partial output"
        );
    }
    assert_eq!(
        project_furnace(&fixture.view_of(&provider, EPOCH))
            .expect("the committed queue still projects")
            .len(),
        1
    );
}

#[test]
fn completion_republication_updates_output_whole_never_partial() {
    let mut provider = admitted_mirror(EPOCH);
    let reference = furnace_ref(9);
    let smelting = transcript_state(9);
    commit(&mut provider, EPOCH, Event::FurnaceState(smelting.clone()));
    let completed = furnace_state(
        9,
        stack(ITEM_RAW_IRON, 6),
        stack(ITEM_COAL, 1),
        stack(ITEM_IRON_INGOT, 6),
        0,
        1207,
    );
    commit(&mut provider, EPOCH, Event::FurnaceState(completed.clone()));

    let fixture = view_fixture();
    let view = fixture.view_of(&provider, EPOCH);
    let records = project_furnace(&view).expect("the smelt and its completion project");
    assert_eq!(records.len(), 2);

    assert_eq!(furnace_view(&records[0]), smelting);
    assert_eq!(furnace_view(&records[1]), completed);
    assert_eq!(
        furnace_view(&records[1]).output(),
        stack(ITEM_IRON_INGOT, 6),
        "the completed publication carries the updated output"
    );
    assert_eq!(
        furnace_view(&records[1]).progress_ticks(),
        0,
        "the completed publication carries the reset progress"
    );
    assert_ne!(
        furnace_view(&records[0]).output(),
        furnace_view(&records[1]).output(),
        "the completion is a whole new publication, never a partial mix"
    );
    assert_eq!(
        records[1]
            .record()
            .token()
            .expect("the completed view carries its own attribution")
            .confirmed_revision()
            .get(),
        2,
        "the completion's token names its own observation's revision"
    );
    assert_eq!(*records[0].stable_key(), *records[1].stable_key());
    assert_eq!(
        *records[0].stable_key(),
        StableRecordKey::Inventory {
            topic: InventoryTopic::Furnace,
            identity: Some(reference),
        }
    );
    assert_eq!(
        provider.mirror().container_revision(&reference),
        Some(ConfirmedRevision::new(2)),
        "the latest republication is the mirror's current attribution"
    );
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].order() < pair[1].order())
    );
    assert_confirmed_order(&records[0], 1, 0);
    assert_confirmed_order(&records[1], 2, 0);
}

#[test]
fn exhausted_fuel_extinguished_burn_projects_exact_state() {
    let mut provider = admitted_mirror(EPOCH);
    let extinguished = furnace_state(
        9,
        stack(ITEM_RAW_IRON, 7),
        ItemStack::EMPTY,
        stack(ITEM_IRON_INGOT, 2),
        84,
        0,
    );
    commit(
        &mut provider,
        EPOCH,
        Event::FurnaceState(extinguished.clone()),
    );

    let fixture = view_fixture();
    let records = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("the extinguished state projects");
    assert_eq!(records.len(), 1);
    assert_eq!(furnace_view(&records[0]), extinguished);
    assert_eq!(
        furnace_view(&records[0]).fuel(),
        ItemStack::EMPTY,
        "the exhausted fuel slot publishes as the empty stack"
    );
    assert_eq!(
        furnace_view(&records[0]).burn_ticks(),
        0,
        "exhausted fuel extinguishes the burn per the schema"
    );
    assert_eq!(furnace_view(&records[0]).input(), stack(ITEM_RAW_IRON, 7));
    assert_eq!(
        furnace_view(&records[0]).output(),
        stack(ITEM_IRON_INGOT, 2)
    );
    assert_eq!(furnace_view(&records[0]).progress_ticks(), 84);
}

#[test]
fn new_generation_replaces_view_and_late_state_refuses_whole() {
    let mut provider = admitted_mirror(EPOCH);
    let current_reference = furnace_ref(9);
    let opened = transcript_state(9);
    commit(&mut provider, EPOCH, Event::FurnaceState(opened.clone()));

    let next = furnace_state(
        10,
        stack(ITEM_SAND, 6),
        stack(ITEM_COAL, 1),
        stack(ITEM_GLASS, 1),
        1,
        1599,
    );
    commit(&mut provider, EPOCH, Event::FurnaceState(next.clone()));

    let fixture = view_fixture();
    let view = fixture.view_of(&provider, EPOCH);
    let records = project_furnace(&view).expect("the replace lifecycle projects");
    assert_eq!(records.len(), 2);
    assert_eq!(furnace_view(&records[0]), opened);
    assert_eq!(furnace_view(&records[1]), next);
    assert_eq!(
        provider.mirror().container_revision(&current_reference),
        None,
        "the replaced generation's view is retired"
    );
    assert_eq!(
        provider.mirror().container_revision(&furnace_ref(10)),
        Some(ConfirmedRevision::new(2)),
        "the new generation is the mirror's current view"
    );
    assert_ne!(*records[0].stable_key(), *records[1].stable_key());
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].order() < pair[1].order())
    );

    let baseline = records;
    let late = packet(Event::FurnaceState(transcript_state(9)));
    assert!(
        provider.commit(&staged(EPOCH, late, 3)).is_err(),
        "a furnace state at an already-replaced generation refuses the whole observation"
    );
    assert_eq!(provider.mirror().revision().get(), 2);
    assert_eq!(provider.observations().len(), 2);
    assert_eq!(
        provider.mirror().inventory().container_count(),
        1,
        "the refused late state applied no partial view"
    );
    assert_eq!(
        project_furnace(&fixture.view_of(&provider, EPOCH)).expect("projection still succeeds"),
        baseline,
        "the refused late state leaves the projection unchanged"
    );
}

#[test]
fn matching_close_retires_view_and_stale_close_changes_nothing() {
    let mut provider = admitted_mirror(EPOCH);
    let reference = furnace_ref(10);
    let current = furnace_state(
        10,
        stack(ITEM_RAW_IRON, 7),
        stack(ITEM_COAL, 2),
        stack(ITEM_IRON_INGOT, 5),
        137,
        1463,
    );
    commit(&mut provider, EPOCH, Event::FurnaceState(current.clone()));

    let fixture = view_fixture();
    let baseline =
        project_furnace(&fixture.view_of(&provider, EPOCH)).expect("the current view projects");
    assert_eq!(baseline.len(), 1);

    let stale = furnace_ref(9);
    commit(
        &mut provider,
        EPOCH,
        Event::ContainerClosed(ContainerClosed::new(stale)),
    );
    assert_eq!(
        provider.mirror().container_revision(&reference),
        Some(ConfirmedRevision::new(1)),
        "a stale-generation close changes no store"
    );
    let after_stale = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("the tolerated stale close still projects");
    assert_eq!(after_stale.len(), 1);
    assert_same_source_record(&after_stale[0], &baseline[0]);

    commit(
        &mut provider,
        EPOCH,
        Event::ContainerClosed(ContainerClosed::new(reference)),
    );
    assert_eq!(
        provider.mirror().container_revision(&reference),
        None,
        "the matching close retired the mirror's furnace view"
    );
    let after_close = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("the close observation still projects the queue's furnace records");
    assert_eq!(after_close.len(), 1);
    assert_same_source_record(&after_close[0], &baseline[0]);
}

#[test]
fn old_epoch_rejects_whole_projection_without_partial_output() {
    let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
    let fixture = view_fixture();
    let mut provider = admitted_mirror(EPOCH);
    let opened = transcript_state(9);
    commit(&mut provider, EPOCH, Event::FurnaceState(opened.clone()));

    let stale_epoch = AcceptedObservation::try_new(
        ObservationKey::try_new(
            SessionEpoch::try_new(EPOCH + 1).expect("next epoch"),
            ConfirmedRevision::new(2),
            0,
        )
        .expect("key"),
        None,
        packet(Event::FurnaceState(transcript_state(9))),
        Vec::new(),
    )
    .expect("staged in another epoch");
    let mut queue: Vec<AcceptedObservation> = provider.observations().to_vec();
    queue.push(stale_epoch);
    assert_eq!(
        project_furnace(
            &fixture.view(provider.mirror(), &queue, epoch, ConfirmedRevision::new(2),)
        ),
        Err(ClientError::StaleEpoch),
        "an observation from another epoch rejects without partial output"
    );

    let records = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("the committed queue still projects");
    assert_eq!(records.len(), 1);
    assert_eq!(furnace_view(&records[0]), opened);
}

#[test]
fn foreign_publications_contribute_nothing_and_control_packets_reject() {
    let mut provider = admitted_mirror(EPOCH);
    commit(
        &mut provider,
        EPOCH,
        Event::FurnaceState(transcript_state(9)),
    );
    let mut chest_items = [ItemStack::EMPTY; 27];
    chest_items[0] = stack(ITEM_STONE, 5);
    commit(
        &mut provider,
        EPOCH,
        Event::ChestState(
            domain::ChestState::try_new(domain::ChestStateParts {
                container: ContainerRef::try_new(ChunkPos::new(-3, 7), ContainerKind::Chest, 5, 9)
                    .expect("checked chest reference"),
                items: chest_items,
            })
            .expect("checked chest state"),
        ),
    );
    commit(
        &mut provider,
        EPOCH,
        Event::InventoryState(
            InventoryState::try_new(InventoryStateParts {
                selected: HotbarSlot::new(0).expect("checked hotbar slot"),
                hotbar: [ItemStack::EMPTY; 9],
                backpack: [ItemStack::EMPTY; 27],
                armor: [ItemStack::EMPTY; 4],
                carried: ItemStack::EMPTY,
            })
            .expect("checked inventory state"),
        ),
    );
    commit(
        &mut provider,
        EPOCH,
        Event::CombatHit(
            CombatHit::try_new(43, 2, CombatTarget::Hostile).expect("checked combat hit"),
        ),
    );

    let fixture = view_fixture();
    let records = project_furnace(&fixture.view_of(&provider, EPOCH))
        .expect("foreign publications still project");
    assert_eq!(
        records.len(),
        1,
        "only the furnace publication contributes a furnace record"
    );

    let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
    let mut queue: Vec<AcceptedObservation> = provider.observations().to_vec();
    queue.push(staged(EPOCH, control_packet(), 5));
    assert_eq!(
        project_furnace(
            &fixture.view(provider.mirror(), &queue, epoch, ConfirmedRevision::new(5),)
        ),
        Err(ClientError::InvalidInput),
        "a control packet rejects without partial output"
    );
    assert_eq!(
        project_furnace(&fixture.view_of(&provider, EPOCH))
            .expect("the committed queue still projects")
            .len(),
        1
    );
}

#[test]
fn fresh_epoch_starts_empty_and_attributes_its_own_epoch() {
    let mut previous = admitted_mirror(EPOCH);
    commit(
        &mut previous,
        EPOCH,
        Event::FurnaceState(transcript_state(9)),
    );

    let fresh_epoch_value = EPOCH + 1;
    let fresh_epoch = SessionEpoch::try_new(fresh_epoch_value).expect("next epoch");
    let mut fresh = MirrorProvider::new(fresh_epoch, ClientLimits::try_new().expect("limits"))
        .expect("fresh mirror");
    fresh.admit().expect("admitted session");
    assert_eq!(
        fresh.mirror().inventory().container_count(),
        0,
        "a fresh epoch holds no furnace views"
    );

    let reopened = transcript_state(9);
    let reference = reopened.container();
    commit(
        &mut fresh,
        fresh_epoch_value,
        Event::FurnaceState(reopened.clone()),
    );

    let fixture = view_fixture();
    let records = project_furnace(&fixture.view_of(&fresh, fresh_epoch_value))
        .expect("the fresh epoch projects its own view");
    assert_eq!(records.len(), 1);
    let token = records[0]
        .record()
        .token()
        .expect("the fresh view carries its attribution")
        .to_owned();
    assert_eq!(
        token.epoch(),
        fresh_epoch,
        "the token names the fresh epoch"
    );
    assert_eq!(token.reference(), reference);
    assert_eq!(
        token.confirmed_revision(),
        fresh
            .mirror()
            .container_revision(&reference)
            .expect("the fresh mirror holds the view")
    );
    assert_eq!(records[0].record().header().epoch(), fresh_epoch);

    let stale = AcceptedObservation::try_new(
        ObservationKey::try_new(
            SessionEpoch::try_new(EPOCH).expect("old epoch"),
            ConfirmedRevision::new(2),
            0,
        )
        .expect("key"),
        None,
        packet(Event::FurnaceState(transcript_state(9))),
        Vec::new(),
    )
    .expect("staged in the old epoch");
    let mut queue: Vec<AcceptedObservation> = fresh.observations().to_vec();
    queue.push(stale);
    assert_eq!(
        project_furnace(&fixture.view(
            fresh.mirror(),
            &queue,
            fresh_epoch,
            ConfirmedRevision::new(2),
        )),
        Err(ClientError::StaleEpoch),
        "an old-epoch observation never enters the fresh epoch's frame"
    );
}
