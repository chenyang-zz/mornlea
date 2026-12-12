//! Reusable FFI-side pull buffers for the client-core two-phase capacity
//! protocol.
//!
//! The bridge holds one [`PullBuffer`] per pull family per session
//! ([`PullBufferSet`]); every pull queries the required size, grows the
//! family's aligned backing to exactly the declared requirement (word
//! granularity, never beyond the family's contract limit), and lets the
//! producer perform its one exact write into the reused backing. The record
//! handed to Godot is still an owned copy; reuse removes the per-pull buffer
//! allocation on the FFI side, which the contract's frozen maximums make
//! meaningful (a maximal world batch alone is 4,325,408 bytes). The
//! never-shrink bound applies per bridge session: each live bridge node owns
//! one buffer set, so the pilot's worst-case retention is one maximal world
//! backing per session.
//!
//! Growth policy: grow to the declared required size exactly, never beyond
//! the family's contract limit — a required size above the limit is a
//! producer contract violation that fails closed with the internal status
//! before any allocation — and never shrink, because the largest record ever
//! served defines the steady-state footprint and shrinking would reintroduce
//! allocation churn at exactly the boundary the contract bounds.
//!
//! Stale-epoch ruling: the world and frame frozen headers carry a publication
//! identity (a monotonic epoch plus a monotonic revision). Each buffer
//! remembers the newest identity it served and refuses a strictly older
//! record with the internal status instead of re-serving old bytes as fresh,
//! mirroring the producer's ruling that pulls always serve the latest
//! completed step. An equal identity remains legal because frame and status
//! pulls are non-consuming and repeat identical bytes between steps, and the
//! consuming world family also legitimately repeats an equal identity with
//! different content: every batch inside one mesh epoch shares the same
//! (epoch, atlas_revision) pair. Status
//! and identity records carry no publication epoch, so those families track
//! nothing; the bridge resets the tracked identities whenever a new producer
//! session is created, because a fresh session's epoch space legitimately
//! restarts.
//!
//! Boundary note: this module holds no unsafe code. The aligned byte views
//! handed to the producer are constructed by the client-core FFI module, the
//! crate's single sanctioned home of unsafe code.

use core::mem::offset_of;

use crate::abi;
use crate::client_core::{AlignedBytes, ClientHandle, CoreCalls, PullFamily, PullOutcome};

/// Fixed wire size of one world operation record. The frozen header owns the
/// `MCW1` header, the counts, and the limits; the body record layout is
/// producer-side wire vocabulary pinned against the Go producer's
/// `WorldOperationBytes` by the source test below.
const WORLD_OPERATION_BYTES: usize = 32;

/// Wire size of one packed quad: the engine's 8-byte packed face.
const WORLD_PACKED_QUAD_BYTES: usize = 8;

/// Fixed wire sizes of the frame family's body records (camera, HUD,
/// environment, entity-batch tick, per-entity, target, phase/error), pinned
/// against the Go producer's `Frame*RecordBytes` declarations by the source
/// test below.
const FRAME_CAMERA_RECORD_BYTES: usize = 40;
const FRAME_HUD_RECORD_BYTES: usize = 16;
const FRAME_ENVIRONMENT_RECORD_BYTES: usize = 48;
const FRAME_ENTITY_TICK_RECORD_BYTES: usize = 8;
const FRAME_ENTITY_RECORD_BYTES: usize = 48;
const FRAME_TARGET_RECORD_BYTES: usize = 16;
const FRAME_PHASE_ERROR_RECORD_BYTES: usize = 8;

/// Fixed wire size of every status record, pinned against the producer's
/// `StatusRecordBytes`. Shared with the Rust-side status decode (see
/// `status_decode`), which consumes the same record-set vocabulary.
pub(crate) const STATUS_RECORD_BYTES: usize = 16;

/// Records in the pilot status record set (phase, terminal cause, steps
/// completed, messages processed), pinned against the producer's
/// `metricsWireBytes(4)` call.
const STATUS_PILOT_RECORDS: usize = 4;

/// The contract limit of one pull family: the largest record the producer
/// may ever report as required. Composed from the header-pinned limits and
/// the producer wire vocabulary above, so a size a producer reports beyond
/// its own declared maximum is a contract violation, not a growth request.
fn family_limit_bytes(family: PullFamily) -> usize {
    match family {
        PullFamily::Environment => abi::ENVIRONMENT_BYTES,
        PullFamily::World => {
            abi::WORLD_HEADER_BYTES
                + abi::MAX_WORLD_BATCH_OPERATIONS as usize * WORLD_OPERATION_BYTES
                + abi::MAX_WORLD_BATCH_QUADS as usize * WORLD_PACKED_QUAD_BYTES
        }
        PullFamily::Frame => {
            abi::FRAME_HEADER_BYTES
                + FRAME_CAMERA_RECORD_BYTES
                + FRAME_HUD_RECORD_BYTES
                + FRAME_ENVIRONMENT_RECORD_BYTES
                + FRAME_ENTITY_TICK_RECORD_BYTES
                + abi::MAX_ENTITY_RECORDS as usize * FRAME_ENTITY_RECORD_BYTES
                + FRAME_TARGET_RECORD_BYTES
                + FRAME_PHASE_ERROR_RECORD_BYTES
                + abi::MAX_TARGET_NAME_BYTES as usize
        }
        PullFamily::Status => abi::STATUS_HEADER_BYTES + STATUS_PILOT_RECORDS * STATUS_RECORD_BYTES,
        PullFamily::Identity => {
            abi::IDENTITY_HEADER_BYTES + abi::FAMILY_COUNT as usize * abi::FAMILY_DESCRIPTOR_BYTES
        }
    }
}

/// The publication identity one served record carried: a monotonic epoch
/// plus a monotonic revision inside it. Derived order is lexicographic
/// (epoch first), which is exactly the producer's monotonicity contract for
/// the world (`epoch`, `atlas_revision`) and frame (`epoch`, `revision`)
/// header pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PublicationIdentity {
    epoch: u64,
    revision: u64,
}

/// Read the publication identity out of one completed record's frozen
/// header. The world header carries `epoch` then `atlas_revision`; the frame
/// header carries `revision` then `epoch`; both offsets come from the
/// header-pinned `#[repr(C)]` mirrors, so a layout bump moves them with it.
/// Status and identity records carry no publication epoch and track
/// nothing. A record shorter than its own frozen header cannot carry the
/// identity and fails closed with the internal status.
///
/// Trust boundary: the identity fields are read without re-validating the
/// header magic. In production the only writer of the backing is the
/// producer, whose success status commits a complete frozen header by
/// construction, so a garbage identity can only follow a producer contract
/// violation — and its consequence (later pulls refused with the internal
/// status) still fails closed.
fn publication_identity(
    family: PullFamily,
    backing: &AlignedBytes,
    written: usize,
) -> Result<Option<PublicationIdentity>, u32> {
    match family {
        PullFamily::World => {
            if written < abi::WORLD_HEADER_BYTES {
                return Err(abi::STATUS_INTERNAL);
            }
            Ok(Some(PublicationIdentity {
                epoch: backing.le_u64_at(offset_of!(abi::WorldHeader, epoch)),
                revision: backing.le_u64_at(offset_of!(abi::WorldHeader, atlas_revision)),
            }))
        }
        PullFamily::Frame => {
            if written < abi::FRAME_HEADER_BYTES {
                return Err(abi::STATUS_INTERNAL);
            }
            Ok(Some(PublicationIdentity {
                epoch: backing.le_u64_at(offset_of!(abi::FrameHeader, epoch)),
                revision: backing.le_u64_at(offset_of!(abi::FrameHeader, revision)),
            }))
        }
        PullFamily::Environment => {
            if written != abi::ENVIRONMENT_BYTES {
                return Err(abi::STATUS_INTERNAL);
            }
            Ok(Some(PublicationIdentity {
                epoch: backing.le_u64_at(24),
                revision: backing.le_u64_at(16),
            }))
        }
        PullFamily::Status | PullFamily::Identity => Ok(None),
    }
}

/// One pull family's reusable FFI-side buffer: the aligned backing the
/// two-phase driver writes each record into, plus the served-identity state
/// of the stale-epoch ruling (see the module documentation). The backing
/// starts empty, so a session that never pulls a family never allocates for
/// it; it grows to the declared requirement exactly and never shrinks.
#[derive(Default)]
pub(crate) struct PullBuffer {
    backing: AlignedBytes,
    /// How many times the backing grew; the reuse-accounting observable.
    grow_events: usize,
    /// The newest publication identity served through this buffer.
    served: Option<PublicationIdentity>,
}

impl PullBuffer {
    /// Set the exact-write span to `required` bytes, growing the backing to
    /// the requirement (word granularity) when capacity is insufficient and
    /// counting the growth for reuse accounting.
    fn reserve_span(&mut self, required: usize) {
        if self.backing.reserve_span(required) {
            self.grow_events += 1;
        }
    }
}

/// Test-only reuse accounting: the growth count and the byte capacity of
/// the aligned backing.
#[cfg(test)]
impl PullBuffer {
    fn grow_events(&self) -> usize {
        self.grow_events
    }

    fn capacity_bytes(&self) -> usize {
        self.backing.capacity_bytes()
    }
}

/// The per-session set of reusable pull buffers, one per family. Families
/// differ by four orders of magnitude in their contract limits and carry
/// independent served identities, so each family keeps its own backing; a
/// single world-sized shared buffer would pin the maximal footprint even for
/// sessions that never pull world data.
#[derive(Default)]
pub(crate) struct PullBufferSet {
    environment: PullBuffer,
    world: PullBuffer,
    frame: PullBuffer,
    status: PullBuffer,
    identity: PullBuffer,
}

impl PullBufferSet {
    /// The reusable buffer of one pull family.
    pub(crate) fn for_family(&mut self, family: PullFamily) -> &mut PullBuffer {
        match family {
            PullFamily::Environment => &mut self.environment,
            PullFamily::World => &mut self.world,
            PullFamily::Frame => &mut self.frame,
            PullFamily::Status => &mut self.status,
            PullFamily::Identity => &mut self.identity,
        }
    }

    /// Forget every served publication identity while keeping the backings
    /// for reuse. The bridge calls this whenever a new producer session is
    /// created (and on close): wire epochs are per producer session, so a
    /// fresh session's epoch space legitimately restarts below the retired
    /// session's newest identity.
    pub(crate) fn reset_served_identities(&mut self) {
        self.environment.served = None;
        self.world.served = None;
        self.frame.served = None;
        self.status.served = None;
        self.identity.served = None;
    }
}

/// One exact-write phase against the buffer's current span.
fn exact_write(
    calls: &dyn CoreCalls,
    family: PullFamily,
    handle: ClientHandle,
    buffer: &mut PullBuffer,
) -> PullOutcome {
    buffer
        .backing
        .with_span_view(|view| family.pull(calls, handle, view))
}

/// Drive one pull family through the two-phase capacity protocol into the
/// family's reusable buffer and return the record as an owned byte vector.
///
/// The query phase is a zero-capacity call: the no-record outcome
/// (`STATUS_OK` with size zero) answers with an empty record and touches
/// neither the backing span nor the served identity, so bytes retained from
/// an earlier record can never leak out as a fresh record. A required size
/// beyond the family's contract limit is a producer contract violation that
/// fails closed with the internal status before any allocation. The
/// exact-write phase feeds a span of exactly the declared requirement from
/// the reusable backing; a record that grew between the query and the write
/// allows exactly one retry with the fresh size (the same limit check
/// applies to it). A written length that disagrees with the declared span on
/// the first write fails closed with the internal word; any contradiction
/// after the sanctioned retry, including a disagreeing retry length, fails
/// closed with the capacity word. On every non-OK path the served identity
/// stays untouched and no byte is handed back.
///
/// On a completed write the stale-epoch ruling applies (see the module
/// documentation): the record's publication identity is read from its frozen
/// header, a strictly older identity is refused with the internal status
/// instead of being re-served as fresh, and an equal or newer identity
/// becomes the buffer's served state before the owned copy is returned.
pub(crate) fn pull_via_buffer(
    calls: &dyn CoreCalls,
    family: PullFamily,
    handle: ClientHandle,
    buffer: &mut PullBuffer,
) -> Result<Vec<u8>, u32> {
    let required = match family.pull(calls, handle, &mut []) {
        PullOutcome::Complete { written: 0 } => return Ok(Vec::new()),
        // A completed write into a zero-capacity query contradicts the
        // two-phase protocol; fail closed instead of guessing a length.
        PullOutcome::Complete { .. } => return Err(abi::STATUS_INTERNAL),
        PullOutcome::Capacity { required: 0 } => return Err(abi::STATUS_INTERNAL),
        PullOutcome::Capacity { required } => required as usize,
        PullOutcome::Status(word) => return Err(word),
    };
    let limit = family_limit_bytes(family);
    if required > limit {
        return Err(abi::STATUS_INTERNAL);
    }
    buffer.reserve_span(required);
    let span = match exact_write(calls, family, handle, buffer) {
        PullOutcome::Complete { written } if written as usize == required => required,
        PullOutcome::Complete { .. } => return Err(abi::STATUS_INTERNAL),
        PullOutcome::Capacity { required: fresh } if fresh as usize > required => {
            let fresh = fresh as usize;
            if fresh > limit {
                return Err(abi::STATUS_INTERNAL);
            }
            buffer.reserve_span(fresh);
            match exact_write(calls, family, handle, buffer) {
                PullOutcome::Complete { written } if written as usize == fresh => fresh,
                // A producer that signals capacity twice in a row after the
                // one sanctioned retry is a contradiction.
                _ => return Err(abi::STATUS_INSUFFICIENT_CAPACITY),
            }
        }
        PullOutcome::Capacity { .. } => return Err(abi::STATUS_INSUFFICIENT_CAPACITY),
        PullOutcome::Status(word) => return Err(word),
    };
    let identity = publication_identity(family, &buffer.backing, span)?;
    if let Some(identity) = identity {
        if buffer.served.is_some_and(|served| identity < served) {
            // Discard the stale-epoch record: old bytes must never be
            // re-served as fresh, and the served state must not move.
            return Err(abi::STATUS_INTERNAL);
        }
        buffer.served = Some(identity);
    }
    Ok(buffer.backing.to_owned_prefix(span))
}

/// Build one world wire record with the frozen `MCW1` header (magic, layout,
/// operation and quad counts, epoch, atlas revision) and a deterministic
/// payload of `operations` 32-byte operation records plus `quads` packed
/// quads. Test-shared fixture: the bridge-level buffer tests reuse it.
#[cfg(test)]
pub(crate) fn test_world_record(
    epoch: u64,
    atlas_revision: u64,
    operations: usize,
    quads: usize,
) -> Vec<u8> {
    let length = abi::WORLD_HEADER_BYTES
        + operations * WORLD_OPERATION_BYTES
        + quads * WORLD_PACKED_QUAD_BYTES;
    let mut record = vec![0u8; length];
    record[0..4].copy_from_slice(&abi::MAGIC_WORLD.to_le_bytes());
    record[4..8].copy_from_slice(&abi::WORLD_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&u32::try_from(operations).unwrap_or(u32::MAX).to_le_bytes());
    record[12..16].copy_from_slice(&u32::try_from(quads).unwrap_or(u32::MAX).to_le_bytes());
    record[16..24].copy_from_slice(&epoch.to_le_bytes());
    record[24..32].copy_from_slice(&atlas_revision.to_le_bytes());
    for (index, byte) in record[abi::WORLD_HEADER_BYTES..].iter_mut().enumerate() {
        *byte = (index % 251) as u8;
    }
    record
}

/// Build one frame wire record with the frozen `MCF1` header (magic, layout,
/// snapshot version, zero entity count, zero name length, revision, epoch)
/// and every fixed body record with a deterministic payload: 176 bytes, the
/// minimum frame record. Test-shared fixture like `test_world_record`.
#[cfg(test)]
pub(crate) fn test_frame_record(epoch: u64, revision: u64) -> Vec<u8> {
    let length = abi::FRAME_HEADER_BYTES
        + FRAME_CAMERA_RECORD_BYTES
        + FRAME_HUD_RECORD_BYTES
        + FRAME_ENVIRONMENT_RECORD_BYTES
        + FRAME_ENTITY_TICK_RECORD_BYTES
        + FRAME_TARGET_RECORD_BYTES
        + FRAME_PHASE_ERROR_RECORD_BYTES;
    let mut record = vec![0u8; length];
    record[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    record[4..8].copy_from_slice(&abi::FRAME_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&abi::FRAME_SNAPSHOT_VERSION.to_le_bytes());
    // Entity count, name length, and the reserved word stay zero.
    record[24..32].copy_from_slice(&revision.to_le_bytes());
    record[32..40].copy_from_slice(&epoch.to_le_bytes());
    for (index, byte) in record[abi::FRAME_HEADER_BYTES..].iter_mut().enumerate() {
        *byte = (index % 241) as u8;
    }
    record
}

#[cfg(test)]
#[path = "pull_buffers_tests.rs"]
mod tests;
