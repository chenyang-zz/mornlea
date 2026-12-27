use super::*;

pub struct InputTranslator;

impl InputTranslator {
    /// Read-only whole-batch validation over the confirmed mirror.
    ///
    /// A zero-action batch is valid and commits as `Noop`.
    pub fn validate_batch(
        batch: &InputBatch,
        mirror: &ConfirmedMirror,
        limits: &ClientLimits,
    ) -> Result<ValidatedInputBatch, ClientError> {
        if mirror.phase() != &crate::contracts::SessionPhase::Admitted {
            return Err(ClientError::InvalidState);
        }
        if mirror.epoch() != batch.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if batch.actions().len() > limits.queued_input_events() {
            return Err(ClientError::Capacity);
        }
        let mut required_encoded_bytes = 0usize;
        let mut sequenced_count = 0u16;
        let mut chat_count = 0u16;
        let mut scratch = Vec::new();
        for action in batch.actions() {
            check_token_relevance(action)?;
            match &action.intent {
                ClientIntent::Chat(_) => {
                    chat_count = chat_count.checked_add(1).ok_or(ClientError::Capacity)?;
                    let bytes = action.intent.encode_frame(0, &mut scratch)?;
                    required_encoded_bytes = required_encoded_bytes
                        .checked_add(bytes)
                        .ok_or(ClientError::Capacity)?;
                }
                _ => {
                    sequenced_count = sequenced_count
                        .checked_add(1)
                        .ok_or(ClientError::Capacity)?;
                    let bytes = action.intent.encode_frame(1, &mut scratch)?;
                    required_encoded_bytes = required_encoded_bytes
                        .checked_add(bytes)
                        .ok_or(ClientError::Capacity)?;
                }
            }
            check_token_current(action, mirror)?;
        }
        Ok(ValidatedInputBatch {
            epoch: batch.epoch(),
            mirror: mirror.clone(),
            actions: batch.actions().to_vec(),
            required_encoded_bytes,
            sequenced_count,
            chat_count,
            required_journal: sequenced_count as usize,
        })
    }

    pub fn commit(
        batch: ValidatedInputBatch,
        admission: &mut InputAdmissionState,
    ) -> Result<InputReceipt, ClientError> {
        Self::commit_with_reserved(batch, admission, 0, 0)
    }

    pub(crate) fn commit_with_reserved(
        batch: ValidatedInputBatch,
        admission: &mut InputAdmissionState,
        reserved_records: usize,
        reserved_bytes: usize,
    ) -> Result<InputReceipt, ClientError> {
        if batch.mirror().phase() != &crate::contracts::SessionPhase::Admitted {
            return Err(ClientError::InvalidState);
        }
        if batch.mirror().epoch() != batch.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if admission.overlay.epoch != batch.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if batch.actions().is_empty() {
            return Ok(InputReceipt::Noop);
        }
        admission.check_metadata_capacity(usize::from(batch.sequenced_count()))?;
        let limits = admission.limits();
        let new_records = usize::from(batch.sequenced_count()) + usize::from(batch.chat_count());
        if admission.outbound.len() + new_records
            > limits.outbound_commands().saturating_sub(reserved_records)
        {
            return Err(ClientError::Capacity);
        }
        let new_bytes = admission
            .outbound_bytes
            .checked_add(batch.required_encoded_bytes())
            .ok_or(ClientError::Capacity)?;
        if new_bytes > limits.outbound_bytes().saturating_sub(reserved_bytes) {
            return Err(ClientError::Capacity);
        }
        if admission.journal.len() + batch.required_journal() > limits.prediction_journal() {
            return Err(ClientError::Capacity);
        }
        let new_cues = batch
            .actions()
            .iter()
            .filter(|action| is_local_cue_source(&action.intent))
            .count();
        if admission.pending_local_cues().len() + new_cues > limits.queued_input_events() {
            return Err(ClientError::Capacity);
        }
        let sequenced = u64::from(batch.sequenced_count());
        let sequence_end = admission
            .next_sequence
            .checked_add(sequenced)
            .ok_or(ClientError::Capacity)?;
        let first_sequence = (sequenced > 0).then_some(admission.next_sequence);

        let mut simulated = admission.overlay.clone();
        simulated.retire_confirmed(batch.mirror());
        for action in batch.actions() {
            simulate_local_close(action, &mut simulated)?;
        }

        let mut records = Vec::with_capacity(new_records);
        let mut entries = Vec::with_capacity(batch.required_journal());
        let mut cues = Vec::with_capacity(new_cues);
        let mut sequence = admission.next_sequence;
        let mut next_cue = admission.next_local_event_sequence;
        let mut actual_bytes = 0usize;
        let mut scratch = Vec::new();
        for action in batch.actions() {
            match &action.intent {
                ClientIntent::Chat(_) => {
                    let mut frame = Vec::new();
                    let bytes = action.intent.encode_frame(0, &mut scratch)?;
                    frame.extend_from_slice(&scratch[..bytes]);
                    actual_bytes = actual_bytes
                        .checked_add(bytes)
                        .ok_or(ClientError::Capacity)?;
                    records.push(OutboundRecord {
                        sequence: None,
                        frame,
                    });
                }
                _ => {
                    let mut frame = Vec::new();
                    let bytes = action.intent.encode_frame(sequence, &mut scratch)?;
                    frame.extend_from_slice(&scratch[..bytes]);
                    actual_bytes = actual_bytes
                        .checked_add(bytes)
                        .ok_or(ClientError::Capacity)?;
                    records.push(OutboundRecord {
                        sequence: Some(sequence),
                        frame,
                    });
                    entries.push(JournalEntry {
                        epoch: batch.epoch(),
                        sequence,
                        kind: action.intent.kind(),
                        control: match &action.intent {
                            ClientIntent::PlayerInput(control) => Some(*control),
                            _ => None,
                        },
                        predicted: false,
                        confirmed: false,
                    });
                    if is_local_cue_source(&action.intent) {
                        cues.push(LocalCueSource {
                            local_event_sequence: next_cue,
                            kind: action.intent.kind(),
                        });
                        next_cue = next_cue.checked_add(1).ok_or(ClientError::Capacity)?;
                    }
                    sequence += 1;
                }
            }
        }
        let final_bytes = admission
            .outbound_bytes
            .checked_add(actual_bytes)
            .ok_or(ClientError::Capacity)?;
        if final_bytes > limits.outbound_bytes().saturating_sub(reserved_bytes) {
            return Err(ClientError::Capacity);
        }
        admission.outbound.extend(records);
        admission.outbound_bytes = final_bytes;
        for entry in &entries {
            admission
                .projection
                .projection_mut()
                .record_admitted(entry.sequence, entry.kind);
        }
        admission.journal.extend(entries);
        admission.next_sequence = sequence_end;
        admission.overlay = simulated;
        admission.next_local_event_sequence = next_cue;
        admission
            .projection
            .projection_mut()
            .stage_local_cues(&cues);
        Ok(InputReceipt::Queued {
            epoch: batch.epoch(),
            first_sequence,
            sequenced_count: batch.sequenced_count(),
            chat_count: batch.chat_count(),
        })
    }
}

fn check_token_relevance(action: &InputAction) -> Result<(), ClientError> {
    if matches!(action.intent, ClientIntent::CloseContainer) {
        if action.container.is_some() == action.crafting.is_some() {
            return Err(ClientError::InvalidInput);
        }
        return Ok(());
    }
    let (container_required, crafting_required) = match action.intent {
        ClientIntent::MenuClick(click) => match click.target() {
            MenuTarget::Container(_) => (true, false),
            MenuTarget::Workbench => (false, true),
            MenuTarget::Inventory => (false, false),
        },
        _ => (false, false),
    };
    if action.container.is_some() != container_required {
        return Err(ClientError::InvalidInput);
    }
    if action.crafting.is_some() != crafting_required {
        return Err(ClientError::InvalidInput);
    }
    Ok(())
}

fn check_token_current(action: &InputAction, mirror: &ConfirmedMirror) -> Result<(), ClientError> {
    if let Some(token) = &action.container {
        if token.epoch() != mirror.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if let Some(expected) = payload_container_reference(&action.intent)
            && expected != token.reference()
        {
            return Err(ClientError::InvalidInput);
        }
        if mirror.container_revision(&token.reference()) != Some(token.confirmed_revision()) {
            return Err(ClientError::StaleEpoch);
        }
    }
    if let Some(token) = &action.crafting {
        if token.epoch() != mirror.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        if matches!(
            action.intent,
            ClientIntent::MenuClick(click) if matches!(click.target(), MenuTarget::Workbench)
        ) && token.size() != CraftingSize::Workbench
        {
            return Err(ClientError::InvalidInput);
        }
        if mirror.crafting_revision(token.size()) != Some(token.confirmed_revision()) {
            return Err(ClientError::StaleEpoch);
        }
    }
    Ok(())
}

fn payload_container_reference(intent: &ClientIntent) -> Option<ContainerRef> {
    match intent {
        ClientIntent::MenuClick(click) => click.target().container(),
        _ => None,
    }
}

fn simulate_local_close(
    action: &InputAction,
    overlay: &mut LocalViewValidity,
) -> Result<(), ClientError> {
    if let Some(operation) = ContainerOperation::classify(&action.intent) {
        match operation {
            ContainerOperation::Close => {
                if let Some(token) = action.container.as_ref() {
                    overlay.mark_closed(token.reference(), token.confirmed_revision());
                } else if action.crafting.is_none() {
                    return Err(ClientError::InvalidInput);
                }
            }
            ContainerOperation::MenuClick(click) => {
                if let Some(reference) = click.target().container()
                    && overlay.is_closed(&reference)
                {
                    return Err(ClientError::InvalidState);
                }
            }
        }
    }
    Ok(())
}
