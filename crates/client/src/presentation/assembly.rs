use std::sync::Arc;

use crate::contracts::{
    ClientError, ClientLimits, FAMILY_ACTORS, FAMILY_AUDIO_CUES, FAMILY_DIAGNOSTICS, FAMILY_INPUT,
    FAMILY_INVENTORY_UI, FAMILY_LIFECYCLE, FAMILY_PLAYER_VIEW, FAMILY_SESSION, FAMILY_TERRAIN,
    FAMILY_WORLD_UI, FamilyKey, ObservationKey,
};
use crate::input::{ClientIntentKind, InputProjectionState};
use crate::presentation::frame::{
    FamilyFrame, FamilyRecords, InputReceiptState, PresentationFrame,
};
use crate::presentation::{
    AcceptedObservation, AudioDedupDelta, AudioDedupKey, AudioProjectionState, CueProvenance,
    InputAdmissionOwner, LifecycleProjectionState, PublicationConsumption, PublicationOwners,
    PublicationReservation,
};

impl<'a> PublicationOwners<'a> {
    pub(crate) fn try_new(
        visible: &'a mut Arc<PresentationFrame>,
        observations: &'a mut Vec<AcceptedObservation>,
        input: &'a mut InputAdmissionOwner,
        audio: &'a mut AudioProjectionState,
        lifecycle: &'a mut LifecycleProjectionState,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            visible,
            observations,
            input,
            audio,
            lifecycle,
        })
    }
}

#[doc(hidden)]
pub fn publication_owners<'a>(
    visible: &'a mut Arc<PresentationFrame>,
    observations: &'a mut Vec<AcceptedObservation>,
    input: &'a mut InputAdmissionOwner,
    audio: &'a mut AudioProjectionState,
    lifecycle: &'a mut LifecycleProjectionState,
) -> Result<PublicationOwners<'a>, ClientError> {
    PublicationOwners::try_new(visible, observations, input, audio, lifecycle)
}

fn check_candidate(
    current: &PresentationFrame,
    candidate: &PresentationFrame,
    limits: &ClientLimits,
) -> Result<(), ClientError> {
    candidate.validate(limits)?;
    let required = [
        FAMILY_SESSION,
        FAMILY_INPUT,
        FAMILY_TERRAIN,
        FAMILY_ACTORS,
        FAMILY_PLAYER_VIEW,
        FAMILY_INVENTORY_UI,
        FAMILY_WORLD_UI,
        FAMILY_AUDIO_CUES,
        FAMILY_LIFECYCLE,
        FAMILY_DIAGNOSTICS,
    ];
    if candidate.families().len() != required.len()
        || required.iter().any(|name| {
            !candidate
                .families()
                .iter()
                .any(|family| family.key().logical_name == *name)
        })
    {
        return Err(ClientError::InvalidInput);
    }
    if candidate.session_epoch() != current.session_epoch() {
        return Err(ClientError::StaleEpoch);
    }
    if candidate.confirmed_revision().get() < current.confirmed_revision().get() {
        return Err(ClientError::InvalidInput);
    }
    let next = current
        .frame_index()
        .checked_add(1)
        .ok_or(ClientError::Capacity)?;
    if candidate.frame_index() != next {
        return Err(ClientError::InvalidInput);
    }
    Ok(())
}

pub(super) fn validate_family_budget<T: Clone>(
    epoch: crate::contracts::SessionEpoch,
    revision: crate::contracts::ConfirmedRevision,
    family: &'static str,
    record_count: usize,
    limits: &ClientLimits,
    build: impl FnOnce() -> Vec<T>,
    project: impl FnOnce(&[T]) -> FamilyRecords,
) -> Result<Vec<T>, ClientError> {
    if record_count > limits.family_records() {
        return Err(ClientError::Capacity);
    }
    let records = build();
    let projected = project(&records);
    let candidate = PresentationFrame::try_new(
        epoch,
        revision,
        0,
        vec![FamilyFrame::try_new(
            FamilyKey::try_new(family)?,
            projected,
        )?],
    )?;
    if candidate.validated_size()? > limits.frame_bytes() {
        return Err(ClientError::Capacity);
    }
    Ok(records)
}

/// Checks one complete candidate and returns it as a prepared immutable
/// `Arc` without changing the current frame. The old Arc stays fully
/// readable, and a snapshot taken from it stays safe across every later
/// failure of the same publication attempt.
pub fn assemble_frame(
    current: &Arc<PresentationFrame>,
    candidate: PresentationFrame,
    limits: &ClientLimits,
) -> Result<Arc<PresentationFrame>, ClientError> {
    check_candidate(current, &candidate, limits)?;
    Ok(Arc::new(candidate))
}

fn stage_audio(
    current: &AudioProjectionState,
    delta: &AudioDedupDelta,
    limits: &ClientLimits,
) -> Result<AudioProjectionState, ClientError> {
    if delta
        .cancellations()
        .iter()
        .any(|key| !matches!(key, AudioDedupKey::Predicted { .. }))
    {
        return Err(ClientError::InvalidInput);
    }
    let mut committed = Vec::new();
    for key in current.committed().iter().chain(delta.insertions()) {
        if !delta.retirements().contains(key)
            && !delta.cancellations().contains(key)
            && !super::family_audio::duplicates(key, &committed)
        {
            committed.push(*key);
        }
    }
    let mut pending_cancellations = Vec::new();
    for key in current
        .pending_cancellations()
        .iter()
        .chain(delta.cancellations())
    {
        if !delta.retirements().contains(key) && !pending_cancellations.contains(key) {
            pending_cancellations.push(*key);
        }
    }
    AudioProjectionState::from_history(committed, pending_cancellations, limits)
}

/// Reserves one publication transaction: the complete candidate, every
/// byte and count, and the dequeued entries' actual source keys are
/// validated before any owner mutates — the borrowed bundle is immutable
/// here by construction — and the checked reservation carries the validated
/// new Arc, the preallocated proposed audio dedup state and the consumption
/// cursors. A rejection is typed and consumes nothing: events, removals,
/// cancellations and the dedup proposal stay retry-owned.
pub fn prepare_publication(
    owners: &PublicationOwners<'_>,
    candidate: PresentationFrame,
    audio: AudioDedupDelta,
    consume: PublicationConsumption,
    limits: &ClientLimits,
) -> Result<PublicationReservation, ClientError> {
    check_candidate(owners.visible, &candidate, limits)?;

    let observations = owners
        .observations
        .get(..consume.observations())
        .ok_or(ClientError::InvalidInput)?;
    let projection = &owners.input.projection;
    let input_count = consume.input_records();
    let admitted_count = input_count.min(projection.admitted().len());
    let rejected_count = input_count - admitted_count;
    if rejected_count > projection.rejected().len() {
        return Err(ClientError::InvalidInput);
    }
    let dequeued_admitted = &projection.admitted()[..admitted_count];
    let dequeued_rejected = &projection.rejected()[..rejected_count];
    let dequeued_cues = projection
        .pending_local_cues()
        .get(..consume.local_cues())
        .ok_or(ClientError::InvalidInput)?;
    if consume.lifecycle_records() > owners.lifecycle.pending().len() {
        return Err(ClientError::InvalidInput);
    }

    let attests_observation =
        |wanted: &ObservationKey| observations.iter().any(|entry| entry.key() == wanted);
    for key in audio.insertions() {
        match key {
            AudioDedupKey::Confirmed { observation, .. } => {
                if !attests_observation(observation) {
                    return Err(ClientError::InvalidInput);
                }
            }
            AudioDedupKey::Local {
                local_event_sequence,
                ..
            } => {
                if !dequeued_cues
                    .iter()
                    .any(|source| source.local_event_sequence == *local_event_sequence)
                {
                    return Err(ClientError::InvalidInput);
                }
            }
            AudioDedupKey::Predicted { .. } => {}
        }
    }

    let mut input_attested_admitted: Vec<(u64, ClientIntentKind)> = Vec::new();
    let mut input_attested_rejected: Vec<u64> = Vec::new();
    let mut attested_hint = 0u64;
    for family in candidate.families() {
        match family.records() {
            FamilyRecords::AudioCues(records) => {
                for record in records {
                    match record.provenance() {
                        CueProvenance::Confirmed { observation, .. } => {
                            if !attests_observation(observation) {
                                return Err(ClientError::InvalidInput);
                            }
                        }
                        CueProvenance::Local {
                            local_event_sequence,
                        } => {
                            if !dequeued_cues
                                .iter()
                                .any(|source| source.local_event_sequence == *local_event_sequence)
                            {
                                return Err(ClientError::InvalidInput);
                            }
                        }
                        CueProvenance::Predicted { .. } => {}
                    }
                }
            }
            FamilyRecords::Input(records) => {
                for record in records {
                    match record.receipt() {
                        InputReceiptState::Queued => {
                            let sequence =
                                record.local_sequence().ok_or(ClientError::InvalidInput)?;
                            if !dequeued_admitted.iter().any(|(held, kind)| {
                                *held == sequence && *kind == record.intent_kind()
                            }) {
                                return Err(ClientError::InvalidInput);
                            }
                            input_attested_admitted.push((sequence, record.intent_kind()));
                        }
                        InputReceiptState::Rejected { .. } => {
                            let sequence =
                                record.local_sequence().ok_or(ClientError::InvalidInput)?;
                            if !dequeued_rejected.iter().any(|(held, _)| *held == sequence) {
                                return Err(ClientError::InvalidInput);
                            }
                            input_attested_rejected.push(sequence);
                        }
                        InputReceiptState::Confirmed { server_tick } => {
                            let sequence =
                                record.local_sequence().ok_or(ClientError::InvalidInput)?;
                            if record.header().source_tick() != *server_tick
                                || !observations.iter().any(|source| {
                                    match (server_tick, source.packet()) {
                                        (
                                            Some(tick),
                                            protocol::ServerPacket::PlayerState(state),
                                        ) => {
                                            state.server_tick == *tick
                                                && state.last_input_sequence >= sequence
                                        }
                                        (
                                            None,
                                            protocol::ServerPacket::PlaceBlockSucceeded(success),
                                        ) => {
                                            record.intent_kind() == ClientIntentKind::PlaceBlock
                                                && success.sequence == sequence
                                        }
                                        _ => false,
                                    }
                                })
                            {
                                return Err(ClientError::InvalidInput);
                            }
                        }
                    }
                }
                for record in records {
                    if let Some(sequence) = record.local_sequence() {
                        attested_hint = attested_hint.max(sequence);
                    }
                }
            }
            _ => {}
        }
    }
    for (sequence, kind) in dequeued_admitted {
        if !input_attested_admitted
            .iter()
            .any(|(held, attested)| held == sequence && attested == kind)
        {
            return Err(ClientError::InvalidInput);
        }
    }
    for (sequence, _) in dequeued_rejected {
        if !input_attested_rejected.contains(sequence) {
            return Err(ClientError::InvalidInput);
        }
    }

    let admitted_offset = input_count.min(projection.admitted().len());
    let rejected_offset = input_count - admitted_offset;
    let hint = projection
        .sequence_hint()
        .max(attested_hint.saturating_add(1));
    let mut staged = InputProjectionState::try_new(hint).expect("checked input projection");
    for (sequence, kind) in &projection.admitted()[admitted_offset..] {
        staged.record_admitted(*sequence, *kind);
    }
    for (sequence, class) in &projection.rejected()[rejected_offset..] {
        staged.record_rejected(*sequence, *class);
    }
    staged.stage_local_cues(&projection.pending_local_cues()[consume.local_cues()..]);

    let staged_audio = stage_audio(owners.audio, &audio, limits)?;
    let mut reservation = PublicationReservation::try_new(Arc::new(candidate), audio, consume)?
        .with_staged_input(staged);
    reservation.staged_audio = staged_audio;
    Ok(reservation)
}

/// Commits a reserved publication by swapping staged state and advancing the visible frame.
pub fn commit_publication(
    owners: &mut PublicationOwners<'_>,
    reservation: PublicationReservation,
) -> Arc<PresentationFrame> {
    *owners.audio = reservation.staged_audio;
    owners.input.projection = reservation.staged_input;
    owners
        .observations
        .drain(..reservation.consume.observations());
    owners
        .lifecycle
        .retire_prefix(reservation.consume.lifecycle_records());
    let frame = Arc::clone(&reservation.frame);
    *owners.visible = reservation.frame;
    frame
}
