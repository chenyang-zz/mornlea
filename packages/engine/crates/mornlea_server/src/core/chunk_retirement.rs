//! Whole detached chunk ownership for bounded off-tick disposal.

use std::{collections::BTreeMap, fmt};

use domain::BlockPos;

use super::{
    container_store::ContainerState,
    contracts::{BlockObservation, ChunkKey, Deadline, ServerError},
    drop_store::DropState,
    world::ReadyChunk,
};

/// Total accepted owners, including queued, started and held completions.
pub const MAX_CHUNK_RETIREMENTS: usize = 8;

/// Physical managed-body identity; revisions do not identify a body.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RetiredChunkId {
    key: ChunkKey,
    generation: u64,
}

impl RetiredChunkId {
    pub fn key(self) -> ChunkKey {
        self.key
    }

    pub fn generation(self) -> u64 {
        self.generation
    }
}

/// Opaque whole owner. Transfer neither clones Ready roots nor visits tree cells.
/// Immutable captures may still share allocations after disposal.
///
/// ```compile_fail
/// use server::core::chunk_retirement::RetiredChunk;
/// fn duplicate(owner: &RetiredChunk) -> RetiredChunk {
///     RetiredChunk::clone(owner)
/// }
/// ```
pub struct RetiredChunk {
    id: RetiredChunkId,
    // The later live consumer supplies production body access without exposing it.
    body: Box<RetiredChunkBody>,
}

struct RetiredChunkBody {
    ready: ReadyChunk,
    drops: DropState,
    containers: ContainerState,
    observations: Option<BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
}

impl RetiredChunk {
    pub fn id(&self) -> RetiredChunkId {
        self.id
    }

    /// Trusted managed preparation supplies a nonzero generation. All existing
    /// owners move into one box; no detached cell traversal runs on the caller.
    pub(crate) fn new(
        ready: ReadyChunk,
        drops: DropState,
        containers: ContainerState,
        observations: Option<BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
    ) -> Self {
        debug_assert_ne!(ready.generation, 0);
        Self {
            id: RetiredChunkId {
                key: ready.key,
                generation: ready.generation,
            },
            body: Box::new(RetiredChunkBody {
                ready,
                drops,
                containers,
                observations,
            }),
        }
    }

    /// Restores all incoming owners on refusal. Only the fixed box allocation
    /// ends on the caller; returned tree nodes remain owned by the caller.
    // The explicit tuple keeps every whole owner visible at the restoration seam.
    #[allow(clippy::type_complexity)]
    pub(crate) fn into_parts(
        self,
    ) -> (
        ReadyChunk,
        DropState,
        ContainerState,
        Option<BTreeMap<(ChunkKey, BlockPos), BlockObservation>>,
    ) {
        let RetiredChunkBody {
            ready,
            drops,
            containers,
            observations,
        } = *self.body;
        (ready, drops, containers, observations)
    }
}

impl fmt::Debug for RetiredChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetiredChunk")
            .field("id", &self.id)
            .finish()
    }
}

/// A refusal returns the exact incoming owner without disposing its body.
pub struct RejectedRetiredChunk {
    pub error: ServerError,
    pub owner: RetiredChunk,
}

impl fmt::Debug for RejectedRetiredChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RejectedRetiredChunk")
            .field("error", &self.error)
            .field("id", &self.owner.id())
            .finish()
    }
}

/// Bounded CPU disposal ownership, separate from authoritative unload policy.
/// Successful admission is irreversible ownership transfer, not destruction
/// acknowledgment. Queued, started and held completions share eight charges;
/// each charge lasts until actual disposal and scalar report collection.
///
/// Providers retain accepted bodies on their worker-side channel: Drop only
/// disconnects and must not destroy queued bodies on the caller or claim joins.
pub trait ChunkRetirementPort {
    /// Full capacity returns Capacity/ChunkRetirements with limit eight and
    /// observed nine. Closing returns InvalidState/Closing; retained duplicate
    /// identity returns InvalidInput/chunk_retirement_identity. Every refusal
    /// preserves the whole incoming owner and changes no charge.
    fn submit(&mut self, owner: RetiredChunk) -> Result<(), RejectedRetiredChunk>;

    /// Moves at most min(max_reports, eight) scalar completions in admission
    /// order, freeing exactly those charges. Zero and repeated empty collection
    /// transfer nothing; no unbounded scan or retained identity history exists.
    fn collect(&mut self, max_reports: usize) -> Result<Vec<RetiredChunkId>, ServerError>;

    fn occupied(&self) -> usize;

    /// Stops admission, finishes every accepted disposal, collects charges,
    /// disconnects and explicitly joins the CPU owner. Timeout/Retire retains
    /// charge and handles for same-owner retry without cancellation or replay.
    /// Teardown panic stays Internal/"chunk retirement worker" and can never
    /// become joined success. A declaration alone proves no actual OS join.
    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError>;
}

#[cfg(test)]
mod tests;
