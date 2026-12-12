//! Frozen planning snapshot registry and digest.
//!
//! The registry holds at most four frozen snapshots, mirroring the Go
//! `SnapshotRegistry` in `packages/shared/companion/snapshot_registry.go`.
//! Registration validates identity, deadline, and snapshot shape, encodes the
//! digest outside the owner lock, then rechecks deadline and capacity before
//! inserting. Expiry is `deadline + 5 s`; expiration is observed synchronously
//! at the next registry interaction, which keeps every outcome deterministic
//! under a fake clock. Completing, cancelling, expiring, or closing a record
//! fires its cancellation flag and invalidates the capability; every failed
//! authorization or materialization reports the same unavailable error so no
//! existence detail leaks.
//!
//! The digest is the canonical JSON of the frozen snapshot with sorted keys,
//! compact UTF-8, no trailing newline, and Go-compatible `float32` numeric
//! text, followed by lowercase SHA-256. `source_tick` and any attempt counter
//! stay private correlation and are never serialized.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use domain::registered_block;

use super::json::write_string;
use crate::contracts::{
    Clock, Deadline, NamespaceId, Operation, PlanningSnapshot, Resource, ServerError, SnapshotId,
    SnapshotPort, SnapshotRegistration,
};

mod digest;
use digest::{
    STD_ALPHABET, URL_ALPHABET, base64_encode, base64_url_decode, constant_time_eq, sha256,
};
mod text;
pub(crate) use text::go_float_text;
use text::{go_text_valid, uuid_text};
mod validation;
use validation::validate_snapshot;
mod canonical;
pub use canonical::{canonical_snapshot_digest, canonical_terrain_digest};
mod registry;

/// Maximum number of simultaneously live frozen snapshots.
pub const REGISTRY_CAPACITY: usize = 4;
/// Grace after the run deadline during which an in-flight bounded read may
/// still observe the snapshot.
pub const SNAPSHOT_EXPIRY_GRACE: Duration = Duration::from_secs(5);
/// Exclusive upper bound of the terrain digest JSON: reaching it fails.
pub const MAX_TERRAIN_DIGEST_BYTES: usize = 53 * 1024;
/// Inclusive upper bound of the full snapshot digest JSON: exceeding it fails.
pub const MAX_SNAPSHOT_DIGEST_BYTES: usize = 96 * 1024;

const TERRAIN_DIMENSIONS: [u8; 3] = [33, 17, 33];
const TERRAIN_READY_BYTES: usize = 137;
const TERRAIN_COLUMNS: usize = 1089;
const TERRAIN_BLOCKS: usize = 18_513;
const BLOCK_Y_MIN: i32 = -64;
const BLOCK_Y_MAX: i32 = 320;
const MAX_EXPOSED_BLOCKS: usize = 256;
const MAX_CHUNK_REVISIONS: usize = 9;
/// Planning snapshots list every online player, matching the authority's
/// snapshot constructor bound.
const MAX_ONLINE_PLAYERS: usize = crate::core::contracts::MAX_PLAYERS as usize;
const MAX_INSTRUCTION_BYTES: usize = 1024;
const MAX_STATUS_BYTES: usize = 96;

fn invalid(field: &'static str) -> ServerError {
    ServerError::InvalidInput { field }
}

fn unavailable() -> ServerError {
    ServerError::Agent {
        code: crate::contracts::AgentErrorCode::AgentUnavailable,
        status: crate::contracts::AgentErrorCode::AgentUnavailable.status(),
    }
}

// ---------------------------------------------------------------------------
// Registry.
// ---------------------------------------------------------------------------

/// Entropy source for snapshot UUIDs and the 32 capability bytes. Tests
/// inject a deterministic cycle; production uses operating-system entropy.
pub trait SnapshotEntropy: Send + Sync {
    fn fill(&self, out: &mut [u8; 32]) -> Result<(), ServerError>;
}

/// Operating-system entropy for unguessable snapshot capabilities. Failure
/// refuses registration rather than substituting predictable process state.
pub struct SystemEntropy;

impl SystemEntropy {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SystemEntropy {
    fn default() -> Self {
        Self::new()
    }
}

impl SnapshotEntropy for SystemEntropy {
    fn fill(&self, out: &mut [u8; 32]) -> Result<(), ServerError> {
        getrandom::fill(out).map_err(|_| invalid("entropy"))
    }
}

struct Record {
    capability: [u8; 32],
    bearer: String,
    namespace: NamespaceId,
    companion: domain::CompanionId,
    generation: u64,
    digest: [u8; 32],
    snapshot: PlanningSnapshot,
    deadline: Deadline,
    expires_at: Instant,
    cancelled: Arc<AtomicBool>,
}

struct Core {
    closed: bool,
    by_id: HashMap<[u8; 16], Record>,
    by_bearer: HashMap<String, [u8; 16]>,
}

struct Shared {
    core: Mutex<Core>,
    clock: Arc<dyn Clock + Send + Sync>,
    entropy: Arc<dyn SnapshotEntropy>,
    endpoint: String,
}

/// Frozen snapshot registry implementing the [`SnapshotPort`] contract.
#[derive(Clone)]
pub struct SnapshotRegistry {
    shared: Arc<Shared>,
}

struct SnapshotLeaseFields {
    namespace: NamespaceId,
    companion: domain::CompanionId,
    generation: u64,
    digest: [u8; 32],
    deadline: Deadline,
    expires_at: Instant,
    cancelled: Arc<AtomicBool>,
}

impl SnapshotPort for SnapshotRegistry {
    fn register(
        &mut self,
        namespace: NamespaceId,
        companion: domain::CompanionId,
        generation: u64,
        snapshot: PlanningSnapshot,
        deadline: Deadline,
    ) -> Result<SnapshotRegistration, ServerError> {
        self.register_shared(namespace, companion, generation, snapshot, deadline)
    }

    fn complete(&mut self, id: SnapshotId) -> Result<(), ServerError> {
        self.finish_shared(id)
    }

    fn cancel(&mut self, id: SnapshotId) -> Result<(), ServerError> {
        self.finish_shared(id)
    }

    fn close(&mut self) -> Result<(), ServerError> {
        self.close_shared();
        Ok(())
    }
}

/// Opaque authorization from [`SnapshotRegistry::authorize`]: it names a live
/// record but carries no snapshot data.
#[derive(Clone)]
pub struct SnapshotAuth {
    registry: std::sync::Weak<Shared>,
    id: [u8; 16],
}

/// One MCP handler's deep-copy view of a frozen snapshot. `checkpoint`
/// reports the uniform unavailable error once the record completes, cancels,
/// expires, or the registry closes.
#[derive(Clone)]
pub struct SnapshotLease {
    id: SnapshotId,
    namespace: NamespaceId,
    companion: domain::CompanionId,
    generation: u64,
    digest: [u8; 32],
    snapshot: PlanningSnapshot,
    deadline: Deadline,
    expires_at: Instant,
    cancelled: Arc<AtomicBool>,
}

impl SnapshotLease {
    pub fn checkpoint(&self) -> Result<(), ServerError> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(unavailable());
        }
        Ok(())
    }

    pub fn snapshot_id(&self) -> SnapshotId {
        self.id
    }

    pub fn namespace_id(&self) -> NamespaceId {
        self.namespace
    }

    pub fn companion_id(&self) -> domain::CompanionId {
        self.companion
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub fn digest_hex(&self) -> String {
        self.digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn snapshot(&self) -> &PlanningSnapshot {
        &self.snapshot
    }

    pub fn deadline(&self) -> Deadline {
        self.deadline
    }

    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }
}

#[cfg(test)]
mod planning_tests;

#[cfg(test)]
mod close_tests;
