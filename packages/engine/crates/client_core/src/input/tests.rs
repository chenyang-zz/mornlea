use super::*;

use crate::session::{ConfirmedMirror, ConfirmedMirrorParts};

/// Sequence exhaustion is unreachable through the public surface — the
/// journal bound caps one epoch at 256 issued sequences — so this guard
/// drives the private counter directly: a batch whose sequence span would
/// wrap returns `Capacity` and leaves every owner unchanged, never a
/// wrapped zero sequence or an overflow.
#[test]
fn sequence_exhaustion_returns_capacity_without_mutation() {
    let epoch = SessionEpoch::try_new(1).expect("nonzero epoch");
    let limits = ClientLimits::try_new().expect("frozen limits");
    let mirror = ConfirmedMirror::try_new(ConfirmedMirrorParts {
        epoch,
        revision: ConfirmedRevision::new(0),
        phase: crate::contracts::SessionPhase::Admitted,
        world: None,
        actors: None,
        inventory: None,
        world_ui: None,
    })
    .expect("admitted mirror");
    let mut admission = InputAdmissionState::try_new(epoch, limits).expect("owner");
    admission.next_sequence = u64::MAX;
    let action = InputAction {
        intent: ClientIntent::DropSelectedItem,
        container: None,
        crafting: None,
    };
    let batch = InputBatch::try_new(epoch, vec![action]).expect("batch");
    let validated = InputTranslator::validate_batch(&batch, &mirror, &limits).expect("validated");
    assert_eq!(
        InputTranslator::commit(validated, &mut admission),
        Err(ClientError::Capacity),
        "the exhausted sequence space rejects the whole batch"
    );
    assert_eq!(admission.next_sequence, u64::MAX, "sequence unchanged");
    assert_eq!(admission.outbound_records(), 0, "no partial send");
    assert_eq!(admission.outbound_bytes(), 0, "no queued bytes");
    assert_eq!(admission.journal_entries(), 0, "no journal entry");
    assert!(admission.overlay.tombstones().is_empty(), "no tombstone");
}
fn admitted_fixture(limits: ClientLimits, intents: Vec<ClientIntent>) -> InputAdmissionState {
    let epoch = SessionEpoch::try_new(1).unwrap();
    let mirror = ConfirmedMirror::try_new(ConfirmedMirrorParts {
        epoch,
        revision: ConfirmedRevision::new(0),
        phase: crate::contracts::SessionPhase::Admitted,
        world: None,
        actors: None,
        inventory: None,
        world_ui: None,
    })
    .unwrap();
    let mut admission = InputAdmissionState::try_new(epoch, limits).unwrap();
    let actions = intents
        .into_iter()
        .map(|intent| InputAction {
            intent,
            container: None,
            crafting: None,
        })
        .collect();
    let batch = InputBatch::try_new(epoch, actions).unwrap();
    let validated = InputTranslator::validate_batch(&batch, &mirror, &limits).unwrap();
    InputTranslator::commit(validated, &mut admission).unwrap();
    admission
}

fn fixture_control() -> PlayerControl {
    PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 1,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: domain::HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    })
}

#[test]
fn successful_send_drains_fifo_bytes_without_retiring_journal() {
    let mut admission = admitted_fixture(
        ClientLimits::try_new().unwrap(),
        vec![
            ClientIntent::DropSelectedItem,
            ClientIntent::SelectHotbar(HotbarSlot::new(2).unwrap()),
        ],
    );
    let first = admission.outbound_head_frame().unwrap().to_vec();
    let second = admission.outbound[1].frame.clone();
    let held = admission.outbound_bytes();
    assert_eq!(admission.outbound_head_frame(), Some(first.as_slice()));
    assert_eq!(admission.outbound_bytes(), held);
    admission.sent_head().unwrap();
    assert_eq!(admission.outbound_head_frame(), Some(second.as_slice()));
    assert_eq!(admission.outbound_bytes(), second.len());
    assert_eq!(admission.journal_entries(), 2);
    assert_eq!(admission.next_sequence(), 3);
    admission.sent_head().unwrap();
    assert_eq!(admission.outbound_head_frame(), None);
    assert_eq!(admission.outbound_bytes(), 0);
    assert_eq!(admission.sent_head(), Err(ClientError::InvalidState));
    assert_eq!(admission.journal_entries(), 2);
}

#[test]
fn pending_control_tracks_only_unpredicted_movement_and_acknowledges_all_actions() {
    let control = fixture_control();
    let mut admission = admitted_fixture(
        ClientLimits::try_new().unwrap(),
        vec![
            ClientIntent::DropSelectedItem,
            ClientIntent::PlayerInput(control),
            ClientIntent::CollectWater(LookAngles::try_new(0.0, 0.0).unwrap()),
            ClientIntent::PlayerInput(control),
        ],
    );
    assert_eq!(admission.pending_control(), Some((2, control)));
    let before = admission.journal.clone();
    assert_eq!(admission.mark_predicted(1), Err(ClientError::InvalidInput));
    assert_eq!(admission.mark_predicted(4), Err(ClientError::InvalidInput));
    assert_eq!(admission.journal, before);
    admission.mark_predicted(2).unwrap();
    assert_eq!(admission.pending_control(), Some((4, control)));
    assert_eq!(admission.mark_predicted(2), Err(ClientError::InvalidInput));
    admission.mark_predicted(4).unwrap();
    assert_eq!(admission.pending_control(), None);
    admission.acknowledge(0).unwrap();
    assert_eq!(admission.journal_entries(), 4);
    let before = admission.journal.clone();
    assert_eq!(admission.acknowledge(5), Err(ClientError::InvalidInput));
    assert_eq!(admission.journal, before);
    admission.acknowledge(3).unwrap();
    assert_eq!(admission.journal_entries(), 1);
    admission.acknowledge(4).unwrap();
    assert_eq!(admission.journal_entries(), 0);
    assert_eq!(admission.outbound_records(), 4);
    assert_eq!(admission.projection().admitted().len(), 4);
}

#[test]
fn rejection_metadata_cap_and_unknown_sequences_preserve_held_journal() {
    let base = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        2,
        base.inbound_observations(),
        base.inbound_bytes(),
        base.outbound_commands(),
        base.outbound_bytes(),
        base.prediction_journal(),
        base.message_work(),
        base.mesh_work(),
        base.preparation_results(),
        base.preparation_bytes(),
        base.family_records(),
        base.frame_bytes(),
    )
    .unwrap();
    let mut admission = admitted_fixture(limits, vec![ClientIntent::DropSelectedItem; 2]);
    let before = admission.journal.clone();
    assert_eq!(
        admission.reject(1, ClientError::InvalidInput),
        Err(ClientError::Capacity)
    );
    assert_eq!(admission.journal, before);
    assert!(admission.projection().rejected().is_empty());
    *admission.publication_input().projection_mut() = InputProjectionState::try_new(3).unwrap();
    assert_eq!(
        admission.reject(0, ClientError::InvalidInput),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        admission.reject(3, ClientError::InvalidInput),
        Err(ClientError::InvalidInput)
    );
    admission.reject(1, ClientError::InvalidInput).unwrap();
    assert_eq!(admission.journal_entries(), 1);
    assert_eq!(
        admission.projection().rejected(),
        &[(1, ClientError::InvalidInput)]
    );
    assert_eq!(
        admission.reject(1, ClientError::InvalidInput),
        Err(ClientError::InvalidInput)
    );
    admission.reject(2, ClientError::InvalidInput).unwrap();
    assert_eq!(admission.journal_entries(), 0);
    assert_eq!(admission.next_sequence(), 3);
    assert_eq!(admission.outbound_records(), 2);
}

#[test]
fn publication_consumes_the_actual_admission_cue_queue() {
    use crate::presentation::assembly::{commit_publication, prepare_publication};
    use crate::presentation::frame::{FamilyFrame, FamilyRecords, PresentationFrame};
    use crate::presentation::{
        AudioDedupDelta, AudioProjectionState, LifecycleProjectionState, PublicationConsumption,
        PublicationOwners,
    };
    let limits = ClientLimits::try_new().unwrap();
    let mut admission = admitted_fixture(
        limits,
        vec![ClientIntent::CollectWater(
            LookAngles::try_new(0.0, 0.0).unwrap(),
        )],
    );
    let epoch = admission.overlay().epoch();
    let empty_frame = |index| {
        let families = vec![
            FamilyRecords::Session(vec![]),
            FamilyRecords::Input(vec![]),
            FamilyRecords::Terrain(vec![]),
            FamilyRecords::Actors(vec![]),
            FamilyRecords::PlayerView(vec![]),
            FamilyRecords::InventoryUi(vec![]),
            FamilyRecords::WorldUi(vec![]),
            FamilyRecords::AudioCues(vec![]),
            FamilyRecords::Lifecycle(vec![]),
            FamilyRecords::Diagnostics(vec![]),
        ]
        .into_iter()
        .map(|records| FamilyFrame::try_new(records.key(), records).unwrap())
        .collect();
        PresentationFrame::try_new(epoch, ConfirmedRevision::new(0), index, families).unwrap()
    };
    let mut visible = std::sync::Arc::new(empty_frame(0));
    let mut observations = vec![];
    let mut audio = AudioProjectionState::try_new().unwrap();
    let mut lifecycle = LifecycleProjectionState::try_new(1).unwrap();
    let mut owners = PublicationOwners::try_new(
        &mut visible,
        &mut observations,
        admission.publication_input(),
        &mut audio,
        &mut lifecycle,
    )
    .unwrap();
    let reservation = prepare_publication(
        &owners,
        empty_frame(1),
        AudioDedupDelta::default(),
        PublicationConsumption::try_new(0, 0, 1, 0).unwrap(),
        &limits,
    )
    .unwrap();
    commit_publication(&mut owners, reservation);
    assert!(admission.pending_local_cues().is_empty());
    assert!(admission.projection().pending_local_cues().is_empty());
    assert_eq!(admission.projection().admitted().len(), 1);
}
