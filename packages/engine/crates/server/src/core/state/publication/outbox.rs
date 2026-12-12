use super::*;

impl AuthorityState {
    /// Admits an immutable Play owner; the receipt certifies queue admission only.
    /// Legacy control publication keeps its existing permissive phase policy.
    pub fn enqueue_prepared(
        &mut self,
        session: SessionKey,
        frame: PreparedFrame,
    ) -> Result<EnqueueOutcome, ServerError> {
        let key = frame.packet_key();
        if key.direction != Direction::ServerToClient || key.state != State::Play {
            return Err(ServerError::InvalidInput { field: "packet" });
        }
        let record = self
            .sessions
            .get(&session)
            .ok_or(ServerError::StaleSession { session })?;
        if record.phase != SessionPhase::Active || record.outbox_closed {
            return Ok(EnqueueOutcome::Closed);
        }
        match self.append_frame(session, frame) {
            AppendOutcome::Queued => Ok(EnqueueOutcome::Queued),
            AppendOutcome::Closed => Ok(EnqueueOutcome::Closed),
            AppendOutcome::Saturated => {
                if self.is_trusted_observer(session) {
                    self.detach_trusted_observer_unchecked(session)?;
                } else {
                    self.retire(session, CloseReason::SlowReceiver)?;
                }
                Ok(EnqueueOutcome::Closed)
            }
        }
    }

    /// Admits a correlated CPU result into an existing wanted publication context.
    /// Exact capture identity precedes session errors; numeric identities cannot
    /// substitute for it. The caller owns selection, cancellation and current
    /// generation/revision relevance. This method neither encodes nor creates
    /// interest; only Queued applies the frame's scalar snapshot mirror.
    pub fn enqueue_encoded_snapshot(
        &mut self,
        session: SessionKey,
        expected: &super::super::super::world::ChunkSaveView,
        encoded: super::super::super::chunk_encoding::EncodedChunkSnapshot,
    ) -> Result<EnqueueOutcome, ServerError> {
        if encoded.capture() != expected {
            return Err(ServerError::InvalidInput {
                field: "chunk_encode_capture",
            });
        }
        let record = self
            .sessions
            .get(&session)
            .ok_or(ServerError::StaleSession { session })?;
        if record.phase != SessionPhase::Active || record.outbox_closed {
            return Ok(EnqueueOutcome::Closed);
        }
        let key = expected.key();
        if !self
            .session_views
            .get(&session)
            .is_some_and(|view| view.wanted.contains(&key) && view.chunks.contains_key(&key))
        {
            return Err(ServerError::InvalidInput {
                field: "chunk_snapshot_publication",
            });
        }
        let revision = expected.revision();
        let receipt = self.enqueue_prepared(session, encoded.into_frame())?;
        if receipt == EnqueueOutcome::Queued {
            self.accept_publication_mirror(
                session,
                QueuedPublicationMirror::ChunkSnapshot { key, revision },
            );
        }
        Ok(receipt)
    }

    /// Moves whole immutable owners from the one FIFO, including retained prefixes.
    /// The first frame is exempt from the byte budget; later nonfits stay queued.
    pub fn take_prepared_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<PreparedFrame>, ServerError> {
        let record = self
            .sessions
            .get_mut(&session)
            .ok_or(ServerError::StaleSession { session })?;
        let mut taken = Vec::new();
        let mut bytes = 0usize;
        while taken.len() < max_frames.min(512) {
            let Some(frame) = record.outbox.front() else {
                break;
            };
            let next = bytes.saturating_add(frame.byte_len());
            if !taken.is_empty() && next > max_bytes {
                break;
            }
            bytes = next;
            taken.push(record.outbox.pop_front().expect("inspected FIFO head"));
        }
        Ok(taken)
    }

    /// Legacy byte observation converts the same FIFO owners off tick.
    pub fn take_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError> {
        self.take_prepared_outbox(session, max_frames, max_bytes)
            .map(|frames| {
                frames
                    .into_iter()
                    .map(PreparedFrame::into_legacy_bytes)
                    .collect()
            })
    }

    pub fn close_outbox(&mut self, session: SessionKey, _reason: CloseReason) {
        if let Some(record) = self.sessions.get_mut(&session) {
            record.outbox_closed = true;
        }
    }
}
