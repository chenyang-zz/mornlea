//! Bounded source routing over separately owned actual snapshot codec threads.

use super::chunk_encoding::{
    ChunkEncodePoll, ChunkEncodePort, ChunkEncodeRequestId, EncodedChunkSnapshot,
    MAX_CHUNK_ENCODE_REQUESTS,
};
use super::contracts::{ChunkKey, Deadline, ServerError, ServerPhase, SessionKey, WorkerLifecycle};
use super::encoding_worker::ChunkEncodingPool;
use super::world::ChunkSaveView;

struct SourceEncodeRequest {
    session: SessionKey,
    request: ChunkEncodeRequestId,
    capture: ChunkSaveView,
}

/// Owns source routing separately from authority and codec CPU lifecycle.
pub struct SourceSnapshotEncoding {
    pool: ChunkEncodingPool,
    requests: Vec<SourceEncodeRequest>,
    stopping: bool,
    closed: bool,
}

/// Transfers one original routing identity and its whole actual result.
pub struct SourceEncodeResult {
    session: SessionKey,
    request: ChunkEncodeRequestId,
    capture: ChunkSaveView,
    result: Result<EncodedChunkSnapshot, ServerError>,
}
impl SourceEncodeResult {
    pub fn session(&self) -> SessionKey {
        self.session
    }
    pub fn request(&self) -> ChunkEncodeRequestId {
        self.request
    }
    pub fn capture(&self) -> &ChunkSaveView {
        &self.capture
    }
    pub fn result(&self) -> &Result<EncodedChunkSnapshot, ServerError> {
        &self.result
    }
    pub fn into_parts(
        self,
    ) -> (
        SessionKey,
        ChunkEncodeRequestId,
        ChunkSaveView,
        Result<EncodedChunkSnapshot, ServerError>,
    ) {
        (self.session, self.request, self.capture, self.result)
    }
}
impl SourceSnapshotEncoding {
    /// A new pass requires idle, live codec ownership before any provider is driven.
    pub(crate) fn check_source_pass(&self) -> Result<(), ServerError> {
        if self.closed || self.stopping {
            return Err(ServerError::InvalidState {
                phase: if self.closed {
                    ServerPhase::Closed
                } else {
                    ServerPhase::Closing
                },
            });
        }
        if self.retained_requests() != 0 || self.charged_requests() != 0 {
            return Err(ServerError::InvalidInput {
                field: "source_chunk_encode",
            });
        }
        Ok(())
    }
    /// Builds one or two actual codec CPU owners off the authoritative tick.
    pub fn try_new(workers: usize) -> Result<Self, ServerError> {
        Ok(Self {
            pool: ChunkEncodingPool::try_new(workers)?,
            requests: Vec::with_capacity(MAX_CHUNK_ENCODE_REQUESTS),
            stopping: false,
            closed: false,
        })
    }
    pub fn request(
        &mut self,
        session: SessionKey,
        capture: ChunkSaveView,
    ) -> Result<ChunkEncodeRequestId, ServerError> {
        // Relevance never replaces a capture: duplicate keys require explicit
        // cancellation, and refused admissions consume no provider identity.
        if self.closed || self.stopping {
            return Err(ServerError::InvalidState {
                phase: if self.closed {
                    ServerPhase::Closed
                } else {
                    ServerPhase::Closing
                },
            });
        }
        if capture.generation() == 0 || capture.revision() == 0 {
            return Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            });
        }
        if self.contains(session, capture.key()) {
            return Err(ServerError::InvalidInput {
                field: "source_chunk_encode",
            });
        }
        let expected = capture.clone();
        let request = self.pool.start_encode(capture)?;
        self.requests.push(SourceEncodeRequest {
            session,
            request,
            capture: expected,
        });
        Ok(request)
    }
    pub fn contains(&self, session: SessionKey, key: ChunkKey) -> bool {
        self.requests
            .iter()
            .any(|r| r.session == session && r.capture.key() == key)
    }
    pub fn retained_requests(&self) -> usize {
        self.requests.len()
    }
    /// Includes cancelled started work until the actual pool collects its reply.
    pub fn charged_requests(&self) -> usize {
        self.pool.owned_jobs()
    }
    /// Cancels obsolete routing using bounded, nonblocking caller scalar facts.
    /// The caller owns live session, Wanted and world-version validation.
    pub fn retain_current(
        &mut self,
        mut is_current: impl FnMut(SessionKey, ChunkKey, u64, u64) -> bool,
    ) -> Result<usize, ServerError> {
        let mut cancelled = 0;
        let mut index = 0;
        while index < self.requests.len() {
            let record = &self.requests[index];
            if is_current(
                record.session,
                record.capture.key(),
                record.capture.generation(),
                record.capture.revision(),
            ) {
                index += 1;
                continue;
            }
            // Do not drive first: a cancelled started request keeps its real
            // provider charge until its actual reply is collected.
            self.pool.cancel_encode(record.request)?;
            self.requests.remove(index);
            cancelled += 1;
        }
        Ok(cancelled)
    }
    /// Moves actual completed results in retained admission order, skipping Pending.
    /// Also collects cancelled replies when the routing book is empty.
    pub fn collect_ready(&mut self) -> Vec<SourceEncodeResult> {
        self.pool.drive();
        let mut results = Vec::new();
        let mut index = 0;
        while index < self.requests.len() {
            let result = match self.pool.poll_encode(self.requests[index].request) {
                ChunkEncodePoll::Pending => {
                    index += 1;
                    continue;
                }
                ChunkEncodePoll::Ready(result) => {
                    if result.capture() == &self.requests[index].capture {
                        Ok(result)
                    } else {
                        Err(ServerError::Internal {
                            invariant: "source chunk encode result",
                        })
                    }
                }
                ChunkEncodePoll::Failed(error) => Err(error),
            };
            let record = self.requests.remove(index);
            results.push(SourceEncodeResult {
                session: record.session,
                request: record.request,
                capture: record.capture,
                result,
            });
        }
        results
    }
}
impl WorkerLifecycle for SourceSnapshotEncoding {
    fn stop_new(&mut self) -> Result<(), ServerError> {
        self.pool.stop_new()?;
        self.stopping = true;
        Ok(())
    }
    fn cancel(&mut self) -> Result<(), ServerError> {
        self.pool.cancel()?;
        self.requests.clear();
        Ok(())
    }
    fn wait(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.pool.wait(deadline)
    }
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.stop_new()?;
        // Pool close cancels outstanding results. On refusal, retain this same
        // shutdown owner for close retry, without promising result recovery.
        self.pool.close(deadline)?;
        self.requests.clear();
        self.closed = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
