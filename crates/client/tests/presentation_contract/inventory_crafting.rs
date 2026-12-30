use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, SessionEpoch,
};
use client::input::{
    ClientIntent, ClientIntentKind, ContainerToken, CraftingViewToken, InputAction, InputBatch,
    InputProjectionState, InputTranslator,
};
use client::prediction::PlayerProjectionState;
use client::presentation::frame::InventoryUiRecord;
use client::presentation::inventory_ui::crafting::project_crafting;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
    InventoryTopic, InventoryUiView, LifecycleProjectionState, MovementIntent, OrderedRecord, Pose,
    ProducerIdentity, ProjectionOrder, ProjectionView, QueueCounters, StableRecordKey, UiOutcome,
};
use client::session::ConfirmedMirror;
use client::session::mirror::MirrorProvider;
use domain::{
    ChestState, ChestStateParts, ChunkPos, CommandRejection, ContainerClosed, ContainerKind,
    ContainerRef, CraftingSize, CraftingState, CraftingStateParts, DomainError, Event, HotbarSlot,
    InventoryState, InventoryStateParts, ItemStack, RejectReason,
};
use protocol::{KeepAlive, ServerPacket};

const EPOCH: u64 = 33;

const ITEM_STONE: u16 = 1;

const ITEM_STONE_BRICK: u16 = 4;

const ITEM_STICK: u16 = 37;

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack::try_new(item, count, 0).expect("checked nondurable stack")
}

fn crafting_state(
    size: CraftingSize,
    cells: &[(usize, ItemStack)],
    output: ItemStack,
) -> CraftingState {
    let mut slots = [ItemStack::EMPTY; 9];
    for (index, value) in cells {
        slots[*index] = value.clone();
    }
    CraftingState::try_new(CraftingStateParts {
        size,
        slots,
        output,
    })
    .expect("checked crafting state")
}

fn stocked_workbench() -> CraftingState {
    crafting_state(
        CraftingSize::Workbench,
        &[(0, stack(ITEM_STONE, 2)), (3, stack(ITEM_STICK, 1))],
        stack(ITEM_STONE_BRICK, 4),
    )
}

fn container_ref(kind: ContainerKind, generation: u32) -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(-3, 7), kind, 5, generation)
        .expect("checked container reference")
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

    fn admit_pending(&mut self, sequence: u64, kind: ClientIntentKind) {
        self.input.record_admitted(sequence, kind);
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
        self.view(
            provider.mirror(),
            provider.observations(),
            provider.mirror().epoch(),
            ConfirmedRevision::new(provider.mirror().revision().get() + 1),
        )
    }
}

fn view_fixture() -> ViewFixture {
    ViewFixture::new(
        SessionEpoch::try_new(EPOCH).expect("epoch"),
        ConfirmedRevision::new(1),
    )
}

fn crafting_view(entry: &OrderedRecord<InventoryUiRecord>) -> CraftingState {
    match entry.record().view() {
        InventoryUiView::Crafting(state) => state.clone(),
        other => panic!("crafting record carries a foreign view tag: {other:?}"),
    }
}

fn assert_crafting_stable_key(entry: &OrderedRecord<InventoryUiRecord>) {
    assert_eq!(
        *entry.stable_key(),
        StableRecordKey::Inventory {
            topic: InventoryTopic::Crafting,
            identity: None,
        }
    );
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
        other => panic!("crafting record is server-sourced: {other:?}"),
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
fn personal_and_workbench_checked_sizes_project_exactly() {
    assert_eq!(
        CraftingState::try_new(CraftingStateParts {
            size: CraftingSize::Personal,
            slots: [
                stack(ITEM_STONE, 1),
                ItemStack::EMPTY,
                ItemStack::EMPTY,
                ItemStack::EMPTY,
                stack(ITEM_STONE, 1),
                ItemStack::EMPTY,
                ItemStack::EMPTY,
                ItemStack::EMPTY,
                ItemStack::EMPTY,
            ],
            output: ItemStack::EMPTY,
        }),
        Err(DomainError::InvalidCraftingResidue),
        "the personal grid has exactly four usable cells"
    );
    assert_eq!(
        ItemStack::try_new(ITEM_STONE_BRICK, 65, 0),
        Err(DomainError::InvalidCount),
        "the Go oracle's over-maximum output refuses at the stack boundary"
    );
    assert_eq!(
        ItemStack::try_new(9999, 1, 0),
        Err(DomainError::InvalidItem),
        "the Go oracle's unregistered item refuses at the stack boundary"
    );

    let personal = crafting_state(
        CraftingSize::Personal,
        &[
            (0, stack(ITEM_STONE, 1)),
            (1, stack(ITEM_STONE, 1)),
            (2, stack(ITEM_STICK, 1)),
            (3, stack(ITEM_STICK, 1)),
        ],
        ItemStack::EMPTY,
    );
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, Event::CraftingState(personal.clone()));
    commit(&mut provider, Event::CraftingState(stocked_workbench()));

    let fixture = view_fixture();
    let records = project_crafting(&fixture.view_of(&provider)).expect("two grids project");
    assert_eq!(records.len(), 2, "one record per confirmed publication");

    let projected_personal = crafting_view(&records[0]);
    assert_eq!(projected_personal.size(), CraftingSize::Personal);
    assert_eq!(
        projected_personal.slots(),
        &[
            stack(ITEM_STONE, 1),
            stack(ITEM_STONE, 1),
            stack(ITEM_STICK, 1),
            stack(ITEM_STICK, 1),
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
        ][..],
        "the personal grid carries its four usable cells and publishes the rest empty"
    );
    assert_eq!(projected_personal.output(), ItemStack::EMPTY);
    assert_eq!(
        projected_personal, personal,
        "the complete value, not a delta"
    );

    let projected_workbench = crafting_view(&records[1]);
    assert_eq!(projected_workbench.size(), CraftingSize::Workbench);
    assert_eq!(projected_workbench.slots().len(), 9, "nine grid cells");
    assert_eq!(projected_workbench.slots()[0], stack(ITEM_STONE, 2));
    assert_eq!(projected_workbench.slots()[3], stack(ITEM_STICK, 1));
    assert_eq!(projected_workbench, stocked_workbench());

    let entry = &records[0];
    assert_eq!(
        entry.record().token(),
        None,
        "a crafting view never fabricates a container reference"
    );
    assert_eq!(
        entry.record().outcome(),
        None,
        "a grid publication carries no outcome"
    );
    assert_eq!(entry.record().header().operation(), FamilyOperation::Upsert);
    assert_eq!(
        entry.record().header().source_tick(),
        None,
        "the crafting wire carries no tick and none is invented"
    );
    assert_eq!(entry.record().header().epoch().get(), EPOCH);
    assert_eq!(
        entry.record().header().revision(),
        fixture.view_of(&provider).frame_revision(),
        "headers are rebased onto the coherent candidate revision"
    );
    for projected in &records {
        assert_crafting_stable_key(projected);
        assert_eq!(projected.record().header().source_tick(), None);
    }
    assert_confirmed_order(&records[0], 1, 0);
    assert_confirmed_order(&records[1], 2, 0);
    assert!(records[0].order() < records[1].order());
}

#[test]
fn recipe_availability_projects_exactly_as_published() {
    let mut provider = admitted_mirror(EPOCH);
    let valid = stocked_workbench();
    let unavailable = crafting_state(
        CraftingSize::Workbench,
        &[(0, stack(ITEM_STONE, 2)), (3, stack(ITEM_STICK, 1))],
        ItemStack::EMPTY,
    );
    let idle = crafting_state(CraftingSize::Personal, &[], ItemStack::EMPTY);
    commit(&mut provider, Event::CraftingState(valid.clone()));
    commit(&mut provider, Event::CraftingState(unavailable.clone()));
    commit(&mut provider, Event::CraftingState(idle.clone()));

    let fixture = view_fixture();
    let records = project_crafting(&fixture.view_of(&provider)).expect("three grids project");
    assert_eq!(records.len(), 3);
    assert_eq!(
        crafting_view(&records[0]).output(),
        stack(ITEM_STONE_BRICK, 4)
    );
    assert_eq!(
        crafting_view(&records[1]).output(),
        ItemStack::EMPTY,
        "an unavailable recipe stays unavailable, never fabricated into valid"
    );
    assert_eq!(crafting_view(&records[2]).output(), ItemStack::EMPTY);
    assert_eq!(crafting_view(&records[0]), valid);
    assert_eq!(crafting_view(&records[1]), unavailable);
    assert_eq!(crafting_view(&records[2]), idle);
}

#[test]
fn rejection_projects_separate_and_never_advances_the_confirmed_view() {
    let mut provider = admitted_mirror(EPOCH);
    let confirmed = stocked_workbench();
    commit(&mut provider, Event::CraftingState(confirmed.clone()));
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(1))
    );

    let fixture = view_fixture();
    let baseline = project_crafting(&fixture.view_of(&provider)).expect("baseline projects");
    assert_eq!(baseline.len(), 1);

    commit(
        &mut provider,
        Event::CommandRejected(CommandRejection::new(7, RejectReason::InvalidInput)),
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(1)),
        "a rejected crafting action's sequence never advances the confirmed view"
    );

    let after = project_crafting(&fixture.view_of(&provider)).expect("projection still succeeds");
    assert_eq!(after.len(), 2, "the rejection is one separate record");
    assert_same_source_record(&after[0], &baseline[0]);
    assert_eq!(crafting_view(&after[0]), confirmed);
    assert_crafting_stable_key(&after[0]);

    let rejection = &after[1];
    assert_eq!(
        rejection.record().view(),
        &InventoryUiView::Rejected(CommandRejection::new(7, RejectReason::InvalidInput)),
        "the rejection carries its exact checked payload"
    );
    assert_eq!(
        rejection.record().outcome(),
        Some(&UiOutcome::Rejected {
            sequence: 7,
            reason: RejectReason::InvalidInput,
        }),
        "the outcome keeps the refused action's actual sequence"
    );
    assert_eq!(rejection.record().token(), None);
    assert_eq!(
        rejection.record().header().operation(),
        FamilyOperation::Upsert
    );
    assert_eq!(rejection.record().header().source_tick(), None);
    assert_eq!(
        *rejection.stable_key(),
        StableRecordKey::Inventory {
            topic: InventoryTopic::Rejected,
            identity: None,
        }
    );
    assert_confirmed_order(rejection, 2, 0);

    let reference = container_ref(ContainerKind::Chest, 9);
    let chest = ChestState::try_new(ChestStateParts {
        container: reference,
        items: [ItemStack::EMPTY; 27],
    })
    .expect("checked chest state");
    commit(&mut provider, Event::ChestState(chest.clone()));
    commit(
        &mut provider,
        Event::ContainerClosed(ContainerClosed::new(reference)),
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(1)),
        "a container-token event never mutates the crafting attribution"
    );
    let after_containers =
        project_crafting(&fixture.view_of(&provider)).expect("projection still succeeds");
    assert_eq!(
        after_containers.len(),
        2,
        "container events are ignored wholesale"
    );
    assert_same_source_record(&after_containers[0], &baseline[0]);
    assert_same_source_record(&after_containers[1], &after[1]);
}

#[test]
fn crafting_token_stays_separate_from_container_tokens() {
    let mut provider = admitted_mirror(EPOCH);
    let personal = crafting_state(
        CraftingSize::Workbench,
        &[(0, stack(ITEM_STONE, 1))],
        ItemStack::EMPTY,
    );
    commit(&mut provider, Event::CraftingState(personal.clone()));
    let epoch = provider.mirror().epoch();
    let limits = ClientLimits::try_new().expect("limits");
    let move_crafting = || InputAction {
        intent: ClientIntent::MenuClick(
            domain::MenuClick::try_new(
                domain::MenuTarget::Workbench,
                domain::MenuAction::Swap {
                    slot: 1,
                    hotbar: HotbarSlot::new(0).expect("hotbar"),
                },
            )
            .expect("checked menu click"),
        ),
        container: None,
        crafting: None,
    };

    let current =
        CraftingViewToken::try_new(epoch, ConfirmedRevision::new(1), CraftingSize::Workbench)
            .expect("checked crafting token");
    let mut action = move_crafting();
    action.crafting = Some(current);
    let batch = InputBatch::try_new(epoch, vec![action]).expect("batch");
    assert!(
        InputTranslator::validate_batch(&batch, provider.mirror(), &limits).is_ok(),
        "the current crafting attribution admits the crafting intent"
    );

    let mut stale = move_crafting();
    stale.crafting = Some(
        CraftingViewToken::try_new(epoch, ConfirmedRevision::new(0), CraftingSize::Workbench)
            .expect("checked crafting token"),
    );
    let batch = InputBatch::try_new(epoch, vec![stale]).expect("batch");
    assert_eq!(
        InputTranslator::validate_batch(&batch, provider.mirror(), &limits),
        Err(ClientError::StaleEpoch),
        "a stale crafting revision never admits a crafting intent"
    );

    let reference = container_ref(ContainerKind::Chest, 9);
    let mut wrong_kind = move_crafting();
    wrong_kind.container = Some(
        ContainerToken::try_new(epoch, reference, ConfirmedRevision::new(1))
            .expect("checked container token"),
    );
    let batch = InputBatch::try_new(epoch, vec![wrong_kind]).expect("batch");
    assert_eq!(
        InputTranslator::validate_batch(&batch, provider.mirror(), &limits),
        Err(ClientError::InvalidInput),
        "a crafting intent with a container token fabricates a workbench reference"
    );

    let chest = ChestState::try_new(ChestStateParts {
        container: reference,
        items: [ItemStack::EMPTY; 27],
    })
    .expect("checked chest state");
    commit(&mut provider, Event::ChestState(chest.clone()));
    assert_eq!(
        provider.mirror().container_revision(&reference),
        Some(ConfirmedRevision::new(2))
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(1)),
        "staging a container view changes no crafting attribution"
    );
    let close = InputAction {
        intent: ClientIntent::CloseContainer,
        container: Some(
            ContainerToken::try_new(epoch, reference, ConfirmedRevision::new(2))
                .expect("checked container token"),
        ),
        crafting: None,
    };
    let batch = InputBatch::try_new(epoch, vec![close]).expect("batch");
    assert!(
        InputTranslator::validate_batch(&batch, provider.mirror(), &limits).is_ok(),
        "the separate container token path keeps working beside the crafting path"
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(1))
    );

    let fixture = view_fixture();
    let records = project_crafting(&fixture.view_of(&provider)).expect("one crafting record");
    assert_eq!(records.len(), 1);
    assert_eq!(crafting_view(&records[0]), personal);
    assert_crafting_stable_key(&records[0]);
    assert_confirmed_order(&records[0], 1, 0);
}

#[test]
fn later_publication_advances_the_confirmed_revision_and_stales_old_tokens() {
    let mut provider = admitted_mirror(EPOCH);
    let personal = crafting_state(
        CraftingSize::Personal,
        &[(0, stack(ITEM_STONE, 1))],
        ItemStack::EMPTY,
    );
    let workbench = stocked_workbench();
    let cleared = crafting_state(CraftingSize::Personal, &[], ItemStack::EMPTY);
    commit(&mut provider, Event::CraftingState(personal.clone()));
    commit(&mut provider, Event::CraftingState(workbench.clone()));
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Personal),
        None
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        Some(ConfirmedRevision::new(2)),
        "the workbench replaces the current crafting attribution"
    );

    let epoch = provider.mirror().epoch();
    let limits = ClientLimits::try_new().expect("limits");
    let action_with = |token: CraftingViewToken| {
        let mut action = InputAction {
            intent: ClientIntent::MenuClick(
                domain::MenuClick::try_new(
                    domain::MenuTarget::Workbench,
                    domain::MenuAction::Swap {
                        slot: 1,
                        hotbar: HotbarSlot::new(0).expect("hotbar"),
                    },
                )
                .expect("checked menu click"),
            ),
            container: None,
            crafting: None,
        };
        action.crafting = Some(token);
        InputBatch::try_new(epoch, vec![action]).expect("batch")
    };
    let old_token =
        CraftingViewToken::try_new(epoch, ConfirmedRevision::new(1), CraftingSize::Workbench)
            .expect("checked crafting token");
    assert_eq!(
        InputTranslator::validate_batch(&action_with(old_token), provider.mirror(), &limits),
        Err(ClientError::StaleEpoch)
    );

    commit(&mut provider, Event::CraftingState(cleared.clone()));
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Personal),
        Some(ConfirmedRevision::new(3)),
        "the later publication advances the personal view's revision"
    );
    assert_eq!(
        provider.mirror().crafting_revision(CraftingSize::Workbench),
        None,
        "the personal grid retires the previous workbench attribution"
    );
    assert_eq!(
        InputTranslator::validate_batch(&action_with(old_token), provider.mirror(), &limits),
        Err(ClientError::StaleEpoch),
        "the superseded crafting attribution is stale after the revision change"
    );
    let inv_action = InputAction {
        intent: ClientIntent::MenuClick(
            domain::MenuClick::try_new(
                domain::MenuTarget::Inventory,
                domain::MenuAction::Swap {
                    slot: 1,
                    hotbar: HotbarSlot::new(0).expect("hotbar"),
                },
            )
            .expect("checked menu click"),
        ),
        container: None,
        crafting: None,
    };
    assert!(
        InputTranslator::validate_batch(
            &InputBatch::try_new(epoch, vec![inv_action]).expect("batch"),
            provider.mirror(),
            &limits
        )
        .is_ok(),
        "inventory menu click admits without a crafting token"
    );

    let fixture = view_fixture();
    let records = project_crafting(&fixture.view_of(&provider)).expect("three records project");
    assert_eq!(records.len(), 3);
    assert_eq!(crafting_view(&records[0]), personal);
    assert_eq!(crafting_view(&records[1]), workbench);
    assert_eq!(
        crafting_view(&records[2]),
        cleared,
        "the latest publication per size is the live one; earlier records keep their source order"
    );
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].order() < pair[1].order()),
        "order follows the observation keys alone"
    );
}

#[test]
fn pending_local_crafting_actions_never_debit_the_projection() {
    let mut provider = admitted_mirror(EPOCH);
    let confirmed = stocked_workbench();
    commit(&mut provider, Event::CraftingState(confirmed.clone()));

    let mut fixture = view_fixture();
    fixture.admit_pending(9, ClientIntentKind::MenuClick);
    fixture.admit_pending(10, ClientIntentKind::MenuClick);
    let baseline = project_crafting(&fixture.view_of(&provider)).expect("baseline projects");
    assert_eq!(baseline.len(), 1);
    assert_eq!(crafting_view(&baseline[0]), confirmed);

    let unchanged = |records: &[OrderedRecord<InventoryUiRecord>], context: &str| {
        assert_eq!(records.len(), 1, "{context}");
        assert_eq!(crafting_view(&records[0]), confirmed, "{context}");
        assert_crafting_stable_key(&records[0]);
        assert_confirmed_order(&records[0], 1, 0);
    };
    unchanged(
        &project_crafting(&fixture.view_of(&provider)).expect("pending input projects"),
        "a pending local crafting action leaves the confirmed projection untouched",
    );

    commit(
        &mut provider,
        Event::CommandRejected(CommandRejection::new(9, RejectReason::InvalidInput)),
    );
    let after_refusal =
        project_crafting(&fixture.view_of(&provider)).expect("projection still succeeds");
    assert_eq!(after_refusal.len(), 2, "the refusal is one separate record");
    assert_same_source_record(&after_refusal[0], &baseline[0]);
    assert_eq!(
        after_refusal[1].record().outcome(),
        Some(&UiOutcome::Rejected {
            sequence: 9,
            reason: RejectReason::InvalidInput,
        }),
        "a refused crafting action changes no projected contents"
    );

    let mut hotbar = [ItemStack::EMPTY; 9];
    hotbar[0] = stack(ITEM_STONE, 3);
    commit(
        &mut provider,
        Event::InventoryState(
            InventoryState::try_new(InventoryStateParts {
                selected: HotbarSlot::new(0).expect("checked hotbar slot"),
                hotbar,
                backpack: [ItemStack::EMPTY; 27],
                armor: [ItemStack::EMPTY; 4],
                carried: ItemStack::EMPTY,
            })
            .expect("checked inventory state"),
        ),
    );
    let after_inventory =
        project_crafting(&fixture.view_of(&provider)).expect("projection still succeeds");
    assert_eq!(
        after_inventory.len(),
        2,
        "an inventory publication changes no projected crafting contents"
    );
    assert_same_source_record(&after_inventory[0], &baseline[0]);
    assert_same_source_record(&after_inventory[1], &after_refusal[1]);

    let taken = crafting_state(
        CraftingSize::Workbench,
        &[(0, stack(ITEM_STONE, 2))],
        ItemStack::EMPTY,
    );
    commit(&mut provider, Event::CraftingState(taken.clone()));
    let records = project_crafting(&fixture.view_of(&provider)).expect("authoritative projects");
    assert_eq!(
        records.len(),
        3,
        "one grid record per confirmed publication beside the refusal"
    );
    assert_eq!(crafting_view(&records[0]), confirmed);
    assert_eq!(crafting_view(&records[2]), taken);
    assert_same_source_record(&records[0], &baseline[0]);
}

#[test]
fn reset_clears_projection_and_old_epoch_rejects_whole() {
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, Event::CraftingState(stocked_workbench()));

    let next_epoch_value = EPOCH + 1;
    let reset_provider = admitted_mirror(next_epoch_value);
    let fixture = view_fixture();
    assert!(
        project_crafting(&fixture.view_of(&reset_provider))
            .expect("empty queue projects")
            .is_empty(),
        "a reset mirror carries no previous-session crafting view"
    );

    let next_epoch = SessionEpoch::try_new(next_epoch_value).expect("next epoch");
    let old_epoch_observation = provider.observations()[0].clone();
    assert_eq!(
        project_crafting(&fixture.view(
            reset_provider.mirror(),
            &[old_epoch_observation],
            next_epoch,
            ConfirmedRevision::new(1)
        )),
        Err(ClientError::StaleEpoch),
        "an old-epoch observation never enters the new epoch's frame"
    );

    let mut fresh = admitted_mirror(next_epoch_value);
    let personal = crafting_state(
        CraftingSize::Personal,
        &[(0, stack(ITEM_STONE, 1))],
        ItemStack::EMPTY,
    );
    let valid = commit(&mut fresh, Event::CraftingState(personal.clone()));
    assert_eq!(valid.get(), 1);
    let stale = provider.observations()[0].clone();
    assert_ne!(
        stale.key().epoch().get(),
        next_epoch_value,
        "the stale observation belongs to the reset-away epoch"
    );
    let mixed = vec![fresh.observations()[0].clone(), stale];
    assert_eq!(
        project_crafting(&fixture.view(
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
fn late_or_duplicate_inputs_leave_committed_state_unchanged() {
    let mut provider = admitted_mirror(EPOCH);
    let confirmed = stocked_workbench();
    commit(&mut provider, Event::CraftingState(confirmed.clone()));

    let fixture = view_fixture();
    let baseline = project_crafting(&fixture.view_of(&provider)).expect("baseline projects");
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
    let later = crafting_state(
        CraftingSize::Personal,
        &[(1, stack(ITEM_STICK, 2))],
        ItemStack::EMPTY,
    );
    assert!(
        provider
            .commit(&staged(&provider, 1, Event::CraftingState(later.clone())))
            .is_err(),
        "a revision the mirror already issued is a duplicate"
    );
    assert!(
        provider
            .commit(&staged(&provider, 0, Event::CraftingState(later.clone())))
            .is_err(),
        "a backward revision is a malformed observation identity"
    );
    assert_eq!(provider.mirror().revision().get(), 1);
    assert_eq!(provider.observations().len(), 1);
    assert_eq!(
        project_crafting(&fixture.view_of(&provider)).expect("projection still succeeds"),
        baseline,
        "the refused inputs leave the projection unchanged"
    );
}

#[test]
fn non_publication_packet_rejects_whole_projection() {
    let epoch = SessionEpoch::try_new(EPOCH).expect("epoch");
    let fixture = view_fixture();
    let provider = admitted_mirror(EPOCH);
    let non_publication = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key"),
        None,
        ServerPacket::KeepAlive(KeepAlive::new(1).expect("checked keep-alive token")),
        Vec::new(),
    )
    .expect("staged with a non-publication packet");
    assert_eq!(
        project_crafting(&fixture.view(
            provider.mirror(),
            &[non_publication],
            epoch,
            ConfirmedRevision::new(1)
        )),
        Err(ClientError::InvalidInput),
        "a packet that is not an event publication rejects without a record"
    );
}
