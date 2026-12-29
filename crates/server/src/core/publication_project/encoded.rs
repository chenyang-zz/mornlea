use std::collections::VecDeque;

use super::terrain::snapshot_candidates;
use super::*;
use crate::core::chunk_encoding::{
    ChunkEncodeRequestId, EncodedChunkSnapshot, MAX_CHUNK_ENCODE_REQUESTS,
};
use crate::core::publication::PreparedSourcePublication;
use crate::core::source_encoding::SourceSnapshotEncoding;
use crate::core::world::ChunkSaveView;

const MAX_POLL_SCAN_ATTEMPTS: usize = 16;

struct PendingEncode {
    request: ChunkEncodeRequestId,
    capture: ChunkSaveView,
    completed: Option<Result<EncodedChunkSnapshot, ServerError>>,
}

struct EncodedRecipient {
    session: SessionKey,
    candidates: Vec<ChunkKey>,
    cursor: usize,
    bytes: usize,
    pending: VecDeque<PendingEncode>,
    outputs: Vec<(ChunkSaveView, EncodedChunkSnapshot)>,
    stopped: bool,
    refused: bool,
}

pub(crate) struct EncodedSourceProjectionWork {
    projection: SourceProjectionWork,
    rows: Vec<EncodedRecipient>,
}

impl EncodedSourceProjectionWork {
    pub(crate) fn prepare(
        state: &mut AuthorityState,
        tick: u64,
        outcome: &TickOutcome,
    ) -> Result<Self, ServerError> {
        let projection = SourceProjectionWork::prepare(state, tick, outcome)?;
        let rows = projection
            .observers
            .iter()
            .zip(&projection.view_list)
            .map(|(observer, view)| EncodedRecipient {
                session: observer.session,
                candidates: snapshot_candidates(observer, view),
                cursor: 0,
                bytes: 0,
                pending: VecDeque::new(),
                outputs: Vec::new(),
                stopped: projection.refused_sessions.contains(&observer.session)
                    || state.limits().snapshot_chunks() == 0,
                refused: false,
            })
            .collect();
        Ok(Self { projection, rows })
    }

    pub(crate) fn poll(
        &mut self,
        state: &AuthorityState,
        encoding: &mut SourceSnapshotEncoding,
    ) -> Result<bool, ServerError> {
        let limits = state.limits();
        for result in encoding.collect_ready() {
            let (session, request, capture, result) = result.into_parts();
            let row = self
                .rows
                .iter_mut()
                .find(|row| row.session == session)
                .ok_or(ServerError::Internal {
                    invariant: "source snapshot recipient correlation",
                })?;
            let pending = row
                .pending
                .iter_mut()
                .find(|entry| entry.request == request)
                .ok_or(ServerError::Internal {
                    invariant: "source snapshot pending correlation",
                })?;
            if pending.completed.is_some()
                || capture != pending.capture
                || state.source_snapshot_identity(capture.key())?
                    != Some((capture.generation(), capture.revision()))
            {
                return Err(ServerError::Internal {
                    invariant: "source snapshot current correlation",
                });
            }
            pending.completed = Some(result);
        }
        for row in &mut self.rows {
            while row
                .pending
                .front()
                .is_some_and(|entry| entry.completed.is_some())
            {
                let entry = row.pending.pop_front().expect("completed front entry");
                let result = entry.completed.expect("completed front result");
                match result {
                    Ok(encoded) => {
                        let charge = encoded.section_payload_bytes();
                        if encoded.capture() != &entry.capture {
                            return Err(ServerError::Internal {
                                invariant: "source snapshot encoded capture",
                            });
                        }
                        if !row.outputs.is_empty() && row.bytes + charge > limits.snapshot_bytes() {
                            row.stopped = true;
                        } else {
                            row.bytes += charge;
                            row.outputs.push((entry.capture, encoded));
                            if row.outputs.len() >= limits.snapshot_chunks() {
                                row.stopped = true;
                            }
                        }
                    }
                    Err(ServerError::InvalidInput {
                        field: "chunk_network_snapshot",
                    }) => {
                        row.refused = true;
                        row.stopped = true;
                    }
                    Err(error) => return Err(error),
                }
                if row.stopped {
                    if !row.pending.is_empty() {
                        let session = row.session;
                        encoding.retain_current(|s, _, _, _| s != session)?;
                        row.pending.clear();
                    }
                    break;
                }
            }
        }
        let mut attempts = 0;
        loop {
            let mut submitted = false;
            for (index, row) in self.rows.iter_mut().enumerate() {
                if attempts >= MAX_POLL_SCAN_ATTEMPTS
                    || encoding.charged_requests() == MAX_CHUNK_ENCODE_REQUESTS
                {
                    break;
                }
                if row.stopped || row.outputs.len() + row.pending.len() >= limits.snapshot_chunks()
                {
                    continue;
                }
                while attempts < MAX_POLL_SCAN_ATTEMPTS {
                    let Some(&key) = row.candidates.get(row.cursor) else {
                        break;
                    };
                    row.cursor += 1;
                    attempts += 1;
                    let Some(capture) = state.capture_source_snapshot(key)? else {
                        if let Some(entry) = self.projection.view_list[index].chunks.get_mut(&key) {
                            entry.resync_queued = false;
                        }
                        continue;
                    };
                    let request = encoding.request(row.session, capture.clone())?;
                    row.pending.push_back(PendingEncode {
                        request,
                        capture,
                        completed: None,
                    });
                    submitted = true;
                    break;
                }
            }
            if !submitted
                || attempts >= MAX_POLL_SCAN_ATTEMPTS
                || encoding.charged_requests() == MAX_CHUNK_ENCODE_REQUESTS
            {
                break;
            }
        }
        for row in &mut self.rows {
            if row.pending.is_empty() && row.cursor == row.candidates.len() {
                row.stopped = true;
            }
        }
        Ok(self
            .rows
            .iter()
            .all(|row| row.stopped && row.pending.is_empty())
            && encoding.charged_requests() == 0)
    }

    pub(crate) fn restore(self, state: &mut AuthorityState) {
        self.projection.restore(state);
    }

    pub(crate) fn finish(
        self,
        state: &mut AuthorityState,
        outcome: &TickOutcome,
    ) -> EncodedSourceProjection {
        let Self {
            mut projection,
            rows,
        } = self;
        let selected = rows
            .iter()
            .flat_map(|row| {
                row.outputs
                    .iter()
                    .map(move |(capture, _)| (row.session, capture.key()))
            })
            .collect();
        let early = std::mem::take(&mut projection.early);
        let refused_sessions = projection.refused_sessions.clone();
        let mut late = Vec::new();
        projection.finish_tail(state, outcome, &selected, &mut late);
        EncodedSourceProjection {
            early,
            rows,
            late,
            refused_sessions,
        }
    }
}

pub(crate) struct EncodedSourceProjection {
    early: Vec<RoutedEvent>,
    rows: Vec<EncodedRecipient>,
    late: Vec<RoutedEvent>,
    refused_sessions: Vec<SessionKey>,
}
impl EncodedSourceProjection {
    pub(crate) fn append_to(
        self,
        batch: &mut PreparedSourcePublication,
    ) -> Result<(usize, Vec<SessionKey>), ServerError> {
        for event in self.early {
            batch.append_event(event);
        }
        let before_snapshots = batch.publication().events.len();
        for row in self.rows {
            for (capture, encoded) in row.outputs {
                batch.append_encoded_snapshot(row.session, &capture, encoded)?;
            }
            if row.refused {
                batch.append_source_refusal(row.session)?;
            }
        }
        for event in self.late {
            batch.append_event(event);
        }
        Ok((before_snapshots, self.refused_sessions))
    }
}
