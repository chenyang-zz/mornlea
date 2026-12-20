use super::*;

impl InputAdmissionState {
    /// Publishes the empty owner for one epoch under the frozen limits. The
    /// sequence space starts at one so every sequenced packet's
    /// nonzero-sequence gate holds; the native local cue event sequence
    /// starts at one the same way.
    pub fn try_new(epoch: SessionEpoch, limits: ClientLimits) -> Result<Self, ClientError> {
        Ok(Self {
            limits,
            outbound: Vec::new(),
            outbound_bytes: 0,
            journal: Vec::new(),
            next_sequence: 1,
            overlay: LocalViewValidity::try_new(epoch)?,
            next_local_event_sequence: 1,
            projection: InputAdmissionOwner::try_new(InputProjectionState::try_new(1)?)?,
        })
    }

    /// The frozen limits this owner validates its capacity demands against.
    pub fn limits(&self) -> &ClientLimits {
        &self.limits
    }

    pub fn overlay(&self) -> &LocalViewValidity {
        &self.overlay
    }

    pub fn outbound_records(&self) -> usize {
        self.outbound.len()
    }

    pub fn outbound_bytes(&self) -> usize {
        self.outbound_bytes
    }

    pub fn journal_entries(&self) -> usize {
        self.journal.len()
    }

    pub fn next_sequence(&self) -> u64 {
        self.next_sequence
    }

    pub fn pending_local_cues(&self) -> &[LocalCueSource] {
        self.projection().pending_local_cues()
    }

    /// The input projection state this owner's commit feeds. The read is
    /// non-consuming: admission and publication share this single metadata
    /// and local cue queue until a successful publication drains it.
    pub fn projection(&self) -> &InputProjectionState {
        self.projection.projection()
    }

    /// Lends the single projection owner to the serial publication transaction.
    pub(crate) fn publication_input(&mut self) -> &mut InputAdmissionOwner {
        &mut self.projection
    }

    /// Reuses held admission facts; UI actions never become movement predictions.
    pub(crate) fn pending_control(&self) -> Option<(u64, PlayerControl)> {
        self.journal.iter().find_map(|entry| {
            (!entry.predicted)
                .then_some(entry.control)
                .flatten()
                .map(|control| (entry.sequence, control))
        })
    }

    pub(crate) fn holds_sequence(&self, sequence: u64) -> bool {
        self.journal.iter().any(|entry| entry.sequence == sequence)
    }

    pub(crate) fn pending_acknowledgments(
        &self,
        sequence: u64,
    ) -> impl Iterator<Item = (u64, ClientIntentKind)> + '_ {
        self.journal.iter().filter_map(move |entry| {
            (entry.sequence <= sequence && !entry.confirmed).then_some((entry.sequence, entry.kind))
        })
    }

    pub(crate) fn confirm_placement(&mut self, sequence: u64) -> Option<ClientIntentKind> {
        let entry = self.journal.iter_mut().find(|entry| {
            entry.sequence == sequence
                && entry.kind == ClientIntentKind::PlaceBlock
                && !entry.confirmed
        })?;
        entry.confirmed = true;
        Some(entry.kind)
    }

    /// Only the next pending movement source can be marked after successful advance.
    pub(crate) fn mark_predicted(&mut self, sequence: u64) -> Result<(), ClientError> {
        if self.pending_control().map(|(held, _)| held) != Some(sequence) {
            return Err(ClientError::InvalidInput);
        }
        self.journal
            .iter_mut()
            .find(|entry| entry.sequence == sequence)
            .ok_or(ClientError::InvalidInput)?
            .predicted = true;
        Ok(())
    }

    /// A server acknowledgment retires all admitted kinds, including unpredicted UI actions.
    pub(crate) fn acknowledge(&mut self, sequence: u64) -> Result<(), ClientError> {
        if sequence >= self.next_sequence {
            return Err(ClientError::InvalidInput);
        }
        self.journal.retain(|entry| entry.sequence > sequence);
        Ok(())
    }

    /// Rejection must retain its publication fact before retiring the held journal source.
    pub(crate) fn reject(&mut self, sequence: u64, class: ClientError) -> Result<(), ClientError> {
        let index = self
            .journal
            .iter()
            .position(|entry| entry.sequence == sequence)
            .ok_or(ClientError::InvalidInput)?;
        self.check_metadata_capacity(1)?;
        self.projection
            .projection_mut()
            .record_rejected(sequence, class);
        self.journal.remove(index);
        Ok(())
    }

    pub(super) fn check_metadata_capacity(&self, additional: usize) -> Result<(), ClientError> {
        let projection = self.projection();
        let count = projection
            .admitted()
            .len()
            .checked_add(projection.rejected().len())
            .and_then(|held| held.checked_add(additional))
            .ok_or(ClientError::Capacity)?;
        if count > self.limits.queued_input_events() {
            return Err(ClientError::Capacity);
        }
        Ok(())
    }

    /// Called only after a successful complete send; refusal leaves this FIFO head retryable.
    pub(crate) fn sent_head(&mut self) -> Result<(), ClientError> {
        let bytes = self
            .outbound
            .first()
            .ok_or(ClientError::InvalidState)?
            .frame
            .len();
        let remaining = self
            .outbound_bytes
            .checked_sub(bytes)
            .ok_or(ClientError::InvalidState)?;
        self.outbound.remove(0);
        self.outbound_bytes = remaining;
        Ok(())
    }

    /// The framed bytes of the queue head, for retry after a transport
    /// `Capacity`/`Io` failure. The whole head is retained, never a partial
    /// record.
    pub fn outbound_head_frame(&self) -> Option<&[u8]> {
        self.outbound.first().map(|record| record.frame.as_slice())
    }

    /// Clears every epoch-scoped owner and re-freezes the limits. Reset
    /// calls this; old sequences, journal entries, tombstones and local cue
    /// attributions cannot cross into the new epoch, whose native local cue
    /// sequence restarts at one.
    pub fn reset_epoch(
        &mut self,
        epoch: SessionEpoch,
        limits: ClientLimits,
    ) -> Result<(), ClientError> {
        self.limits = limits;
        self.outbound.clear();
        self.outbound_bytes = 0;
        self.journal.clear();
        self.next_sequence = 1;
        self.overlay = LocalViewValidity::try_new(epoch)?;
        self.next_local_event_sequence = 1;
        self.projection = InputAdmissionOwner::try_new(InputProjectionState::try_new(1)?)?;
        Ok(())
    }
}
