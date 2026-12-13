//! Bridge-owned terrain pipeline between the pulled world/frame records and
//! the terrain budget stage.
//!
//! The bridge node (see `crate::bridge`) owns exactly one
//! [`BridgeTerrain`]. This module is pure data plumbing with no Godot types:
//! it decodes the producer's frozen `MCW1` world-batch record and `MCF1`
//! frame record, feeds section upserts and drops into the stage, derives the
//! camera section for the per-frame drive, and renders the structural
//! summary the headless terrain check asserts against. The resource-loading
//! half of the attach (materials, scenario, atlas texture) lives with the
//! bridge node because it needs the live engine; this module receives the
//! assembled stage instead, which keeps every decision here unit-testable
//! with the scripted backends the terrain suites already use.
//!
//! Ingest ordering and retention: the world pull is a consuming protocol, so
//! an upsert the worker queue refused (`Submit::Full`) must not be lost. The
//! bridge retains the refused remainder as a replay queue with one bound per
//! entry kind: upserts are byte-bounded at [`DEFERRED_QUAD_BYTES`] (one
//! frozen maximal world batch of packed-quad bytes, the same bound the
//! worker's own pending queue enforces; a refused upsert beyond the byte
//! bound fails closed with the capacity word — by then the producer has
//! published more than one undrained maximal batch, a streaming contract
//! violation rather than a state the bridge may silently drop), while
//! payload-less drops carry no bytes and stay bounded by producer batch
//! discipline plus supersession (one producer batch contributes at most its
//! operation count, a newer operation for a section drops its queued
//! predecessor, and every ingest call replays at most
//! [`INGEST_DROP_LIMIT`] deferred drops, so a bounded backlog converges).
//! The replay phase feeds the queue before any newer batch's operations.
//!
//! Producer-drop bounding: the stage's per-frame drop budget covers
//! reclamation only, so producer-driven drops applied through ingestion are
//! bounded here at [`INGEST_DROP_LIMIT`] per ingest call (equal to the
//! stage's drop budget in section count); the remainder defers into the same
//! replay queue and the next call continues in order.
//!
//! Camera derivation: the frame family's camera record carries the camera
//! position but no dimension, so the camera dimension follows the most
//! recently ingested world batch (the producer streams the camera's
//! dimension; Overworld before any batch). The section X/Z uses the server's
//! own rule — floor of the block position, arithmetic shift by four — which
//! `packages/server/server/player_publication.go` states as
//! `int32(math.Floor(position / SectionSize))` and `core.BlockPos.Section`
//! implements as an arithmetic `>> 4`. The identical derivation here keeps
//! the keep-band boundary aligned with the authoritative streaming
//! comparison: an off-by-one section in either direction would drift the
//! inclusive radius boundary by a whole chunk column.

mod ingest;
mod records;
mod rust;
pub(crate) use rust::RustTerrainReport;

use std::collections::VecDeque;

use crate::abi;
use crate::mesh_worker::{SectionId, Submit};
use crate::quad_decode::QUAD_BYTES;
use crate::terrain_budget::{CameraSection, FrameReport, TerrainBudgetStage};
use crate::terrain_resources::{SectionCoord, SectionSummary};

/// Maximum producer-driven drops one ingest call applies through the stage.
/// Reclamation owns the stage's drop budget; batch-driven drops are outside
/// it by the budget contract, so the bridge applies its own equal-count
/// bound and defers the remainder.
pub(crate) const INGEST_DROP_LIMIT: usize = crate::terrain_budget::DROP_BUDGET_SECTIONS;

/// Retention bound of the deferred replay queue in packed-quad bytes: one
/// frozen maximal world batch, mirroring the worker's pending-queue bound.
pub(crate) const DEFERRED_QUAD_BYTES: usize = abi::MAX_WORLD_BATCH_QUADS as usize * QUAD_BYTES;

/// Wire size of one world operation record and of the world header, pinned
/// against the Go producer's `WorldOperationBytes` and the frozen
/// `MornleaClientWorldHeader` (the pull-buffer module pins the same sizes).
const WORLD_OPERATION_BYTES: usize = 32;

/// Operation kind codes of the world family record body.
const WORLD_OP_UPSERT: u32 = 1;
const WORLD_OP_DROP: u32 = 2;

/// Wire offsets of the fixed frame-family records the camera derivation
/// reads: the 40-byte header, then the camera record's ready word and
/// position triple.
const FRAME_CAMERA_READY_OFFSET: usize = abi::FRAME_HEADER_BYTES;
const FRAME_CAMERA_POS_OFFSET: usize = abi::FRAME_HEADER_BYTES + 4;

/// One decoded world operation, routed by its wire kind: the section
/// identity plus the upsert's packed-quad payload slice inside the record
/// (empty for drops, whose kind is the only legal routing signal).
struct DecodedOp<'record> {
    upsert: bool,
    id: SectionId,
    quads: &'record [u8],
}

/// The typed result of one world ingestion, in the same section units the
/// stage uses. Plain data: the bridge forwards it as a typed dictionary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerrainIngestSummary {
    /// Operations the record carried (upserts plus drops).
    pub(crate) operations: usize,
    /// Packed-quad bytes the record carried.
    pub(crate) record_quad_bytes: usize,
    /// Upserts accepted by the worker queue this call.
    pub(crate) upserts_submitted: usize,
    /// Upserts retained in the deferred replay queue this call (queue full).
    pub(crate) upserts_deferred: usize,
    /// Upserts replayed from a previous call's queue this call.
    pub(crate) upserts_replayed: usize,
    /// Producer drops applied through the stage this call.
    pub(crate) drops_applied: usize,
    /// Producer drops the RID table refused (stale or zero revision); the
    /// producer's own revision arbitration makes refusal legal and safe.
    pub(crate) drops_refused: usize,
    /// Drops retained in the deferred replay queue this call (limit reached).
    pub(crate) drops_deferred: usize,
    /// Drops replayed from a previous call's queue this call.
    pub(crate) drops_replayed: usize,
    /// Operations waiting in the deferred replay queue after this call.
    pub(crate) deferred_pending: usize,
}

/// The typed result of one terrain frame drive: the derived camera plus the
/// stage's frame report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerrainFrameSummary {
    pub(crate) camera: CameraSection,
    pub(crate) report: FrameReport,
}

/// One deferred replay operation. Upserts retain their packed payload by
/// value (the worker contract returns refused payloads untouched); drops
/// carry none.
enum DeferredOp {
    Upsert { id: SectionId, packed: Vec<u64> },
    Drop { id: SectionId },
}

impl DeferredOp {
    fn coord(&self) -> SectionCoord {
        SectionCoord::of(match self {
            DeferredOp::Upsert { id, .. } | DeferredOp::Drop { id } => *id,
        })
    }

    fn quad_bytes(&self) -> usize {
        match self {
            DeferredOp::Upsert { packed, .. } => packed.len() * QUAD_BYTES,
            DeferredOp::Drop { .. } => 0,
        }
    }
}

/// The attach identity: the three material resource paths plus the scenario
/// node path, kept so a repeated attach with the same inputs is an
/// idempotent success while a different set fails closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerrainInputs {
    pub(crate) opaque: String,
    pub(crate) cutout: String,
    pub(crate) water: String,
    pub(crate) scenario: String,
}

/// The bridge-owned terrain pipeline over one assembled stage.
pub(crate) struct BridgeTerrain {
    stage: TerrainBudgetStage,
    /// The attach identity for idempotent re-attachment.
    pub(crate) inputs: TerrainInputs,
    /// The camera dimension of the most recently ingested world batch; the
    /// frame family carries no dimension of its own.
    camera_dimension: u32,
    deferred: VecDeque<DeferredOp>,
    deferred_quad_bytes: usize,
    rust: Option<rust::Publication>,
}

#[cfg(test)]
#[path = "terrain_bridge/test_records_tests.rs"]
pub(crate) mod test_records;
/// Test-shared fixtures in the pull-buffer style: one protocol-legal world
/// record and one frame record carrying a chosen camera position, so the
/// bridge-level suites can drive the terrain pipeline with wire bytes
/// instead of internal types.
#[cfg(test)]
#[cfg(test)]
#[cfg(test)]
mod tests;
