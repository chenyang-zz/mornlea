use super::*;

/// The C1 validator and committer. All methods are associated functions over
/// checked inputs; neither path invents a sequence, revives a closed view or
/// publishes a partial admission.
pub struct InputTranslator;

impl InputTranslator {
    /// Read-only whole-batch validation over the confirmed mirror.
    ///
    /// Checks session phase and epoch, the action-count bound, every finite
    /// and ranged control value (the payload constructors already checked
    /// them), every current container/crafting token and revision, and every
    /// token relevance rule. It precomputes the encoded byte demand, the
    /// sequenced/chat counts and the journal demand without mutating any
    /// owner. A zero-action batch is valid and commits as `Noop`.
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
                    // The exact sequence value is assigned at commit; encoding
                    // here only measures the byte demand with a placeholder.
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

    /// The single-owner atomic commit, in the frozen two-argument form.
    ///
    /// The validated batch carries the mirror snapshot it was validated
    /// against and the admission owner carries its frozen limits, so no other
    /// argument exists on this surface. Commit re-checks the snapshot's epoch
    /// and phase, then re-checks the owner's own current epoch against the
    /// batch's, rechecks every capacity (outbound records and bytes, journal,
    /// pending local cue sources, checked contiguous sequence range),
    /// simulates the local view-validity overlay over a temporary copy,
    /// encodes all actions into owned reserved temporary buffers, and only
    /// then appends records, journal entries and local cue metadata, advances
    /// the sequence and swaps the overlay in one critical section, feeding
    /// the projection input's pending local cue events in the same section.
    /// Any earlier failure leaves every owner unchanged.
    pub fn commit(
        batch: ValidatedInputBatch,
        admission: &mut InputAdmissionState,
    ) -> Result<InputReceipt, ClientError> {
        Self::commit_with_reserved(batch, admission, 0, 0)
    }

    /// Session control frames share capacity with admitted input without moving either owner.
    pub(crate) fn commit_with_reserved(
        batch: ValidatedInputBatch,
        admission: &mut InputAdmissionState,
        reserved_records: usize,
        reserved_bytes: usize,
    ) -> Result<InputReceipt, ClientError> {
        // The admission owner re-checks epoch and phase against the
        // validate-time snapshot before any owner changes.
        if batch.mirror().phase() != &crate::contracts::SessionPhase::Admitted {
            return Err(ClientError::InvalidState);
        }
        if batch.mirror().epoch() != batch.epoch() {
            return Err(ClientError::StaleEpoch);
        }
        // The owner's CURRENT epoch governs, not the validate-time
        // snapshot's: a batch validated in a previous epoch must never enter
        // an owner a reset moved to a new epoch, or its journal entries would
        // ride the new epoch's restarted sequence space.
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
        // The pending local cue-source queue is an input-side pending-event
        // owner, bounded by the measured per-batch input-event ceiling: the
        // bound admits that many unconsumed cue events and rejects the next
        // whole batch with `Capacity` before any sequence advance. A
        // successful publication consumes the queue.
        let new_cues = batch
            .actions()
            .iter()
            .filter(|action| is_local_cue_source(&action.intent))
            .count();
        if admission.pending_local_cues().len() + new_cues > limits.queued_input_events() {
            return Err(ClientError::Capacity);
        }
        // The sequence span is checked as one contiguous range whose end must
        // not wrap: an exhausted sequence space rejects the whole batch with
        // `Capacity` instead of issuing a zero or reused sequence.
        let sequenced = u64::from(batch.sequenced_count());
        let sequence_end = admission
            .next_sequence
            .checked_add(sequenced)
            .ok_or(ClientError::Capacity)?;
        let first_sequence = (sequenced > 0).then_some(admission.next_sequence);

        // The temporary overlay simulation: a locally closed external view
        // rejects any later external-view action in this batch, and an
        // already-committed close rejects every subsequent batch until the
        // confirmed close/reopen retires it. The validated mirror snapshot is
        // read-only here and is never mutated.
        let mut simulated = admission.overlay.clone();
        simulated.retire_confirmed(batch.mirror());
        for action in batch.actions() {
            simulate_local_close(action, &mut simulated)?;
        }

        // Tentative encode into reserved temporary buffers; an encoding
        // failure here publishes nothing and reserves nothing. The real
        // encoded sizes are recomputed because the assigned sequence values
        // (not the validator's placeholder) are part of the frame.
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
        // The critical section: all owners change together or not at all.
        // Admission and publication share one metadata and local cue owner;
        // the serial publication transaction alone consumes those facts.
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

/// Token relevance rules: a token is required for `MoveContainer` and
/// `CloseContainer` and for the partial/quick/drop intents whose accepted
/// source region is the current external container; inventory-only and
/// crafting operations require both token fields `None`. Supplying either
/// irrelevant token rejects the batch.
fn check_token_relevance(action: &InputAction) -> Result<(), ClientError> {
    let container_required = matches!(
        action.intent,
        ClientIntent::MoveContainer(_) | ClientIntent::CloseContainer
    );
    let crafting_required = matches!(
        action.intent,
        ClientIntent::MoveCrafting(_) | ClientIntent::TakeCraftingOutput
    );
    let container_region =
        matches!(
            action.intent,
            ClientIntent::MovePartial(_) | ClientIntent::QuickMove(_) | ClientIntent::DropStack(_)
        ) && matches!(container_region_of(action), Some(StackView::Container(_)));
    let crafting_region = matches!(
        action.intent,
        ClientIntent::MovePartial(_) | ClientIntent::QuickMove(_) | ClientIntent::DropStack(_)
    ) && matches!(container_region_of(action), Some(StackView::Crafting));
    if action.container.is_some() && !(container_required || container_region) {
        return Err(ClientError::InvalidInput);
    }
    if action.crafting.is_some() && !(crafting_required || crafting_region) {
        return Err(ClientError::InvalidInput);
    }
    if (container_required || container_region) && action.container.is_none() {
        return Err(ClientError::InvalidInput);
    }
    if (crafting_required || crafting_region) && action.crafting.is_none() {
        return Err(ClientError::InvalidInput);
    }
    // Crafting moves never name an external container reference, so a
    // crafting intent with a container token would fabricate a workbench
    // reference.
    if matches!(action.intent, ClientIntent::MoveCrafting(_)) && action.container.is_some() {
        return Err(ClientError::InvalidInput);
    }
    Ok(())
}

/// The stack view a partial/quick/drop intent addresses.
fn container_region_of(action: &InputAction) -> Option<StackView> {
    match &action.intent {
        ClientIntent::MovePartial(partial) => Some(partial.view()),
        ClientIntent::QuickMove(source) => Some(source.view()),
        ClientIntent::DropStack(source) => Some(source.view()),
        _ => None,
    }
}

/// Current-token checks against the confirmed mirror: the token's epoch and
/// reference must equal the F1 payload reference and the mirror's current
/// attribution, and the crafting token must match the current confirmed
/// crafting view. Wrong epoch is stale; a reference the mirror does not
/// confirm or a stale revision is stale too; a mismatched payload reference
/// is an invalid shape.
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
        if mirror.crafting_revision(token.size()) != Some(token.confirmed_revision()) {
            return Err(ClientError::StaleEpoch);
        }
    }
    Ok(())
}

/// The container reference the F1 payload itself names, for the intents whose
/// payload carries one. The token reference must equal it.
fn payload_container_reference(intent: &ClientIntent) -> Option<ContainerRef> {
    match intent {
        ClientIntent::MoveContainer(move_) => Some(move_.container()),
        ClientIntent::MovePartial(partial) => partial.view().container(),
        ClientIntent::QuickMove(source) => source.view().container(),
        ClientIntent::DropStack(source) => source.view().container(),
        _ => None,
    }
}

/// One simulated action against the temporary overlay. `CloseContainer`
/// marks the current external token closed; any later external-view action in
/// the same simulated batch fails, and opening a view never revives an old
/// token. Crafting validity changes only through its own confirmed-view
/// lifecycle, so crafting intents never consult the container overlay.
fn simulate_local_close(
    action: &InputAction,
    overlay: &mut LocalViewValidity,
) -> Result<(), ClientError> {
    if let Some(operation) = ContainerOperation::classify(&action.intent) {
        match operation {
            ContainerOperation::Close => {
                let token = action.container.as_ref().ok_or(ClientError::InvalidInput)?;
                overlay.mark_closed(token.reference(), token.confirmed_revision());
            }
            ContainerOperation::Move(move_) => {
                if overlay.is_closed(&move_.container()) {
                    return Err(ClientError::InvalidState);
                }
            }
            ContainerOperation::Partial(partial) => {
                if let Some(reference) = partial.view().container()
                    && overlay.is_closed(&reference)
                {
                    return Err(ClientError::InvalidState);
                }
            }
            ContainerOperation::QuickMove(source) => {
                if let Some(reference) = source.view().container()
                    && overlay.is_closed(&reference)
                {
                    return Err(ClientError::InvalidState);
                }
            }
            ContainerOperation::DropStack(source) => {
                if let Some(reference) = source.view().container()
                    && overlay.is_closed(&reference)
                {
                    return Err(ClientError::InvalidState);
                }
            }
        }
    }
    Ok(())
}
