//! Capped terrain uploads, out-of-view reclamation, and session reset.
//! The Rust scene additionally limits time spent draining ready meshes.
//!
//! Design decision 5 of the Godot client migration rules the split: "a
//! Rust worker first prepares owned CPU arrays; the main thread submits
//! them under a fixed per-frame upload budget." This module is that
//! budget. One [`TerrainBudgetStage`] owns the whole terrain pipeline —
//! the mesh-prepare worker, the whole-section RID table, and the session
//! epoch — and one `frame` call per Godot frame performs bounded work in
//! a fixed order:
//!
//! 1. Reclamation first: held sections of the camera dimension beyond
//!    the view radius are freed, at most [`DROP_BUDGET_SECTIONS`] per
//!    frame. Drops run strictly before uploads so removals are never
//!    starved by upload pressure, and capacity and memory are freed
//!    before new work adds to them.
//! 2. Upload drain second: at most [`UPLOAD_BUDGET_SECTIONS`] prepared
//!    results leave the worker's completed queue per frame. FIFO is the
//!    worker's contract, so the remainder stays queued in submit order
//!    and the next frame continues where this one stopped. Bounding the
//!    drain matters because a completed result's retained value is
//!    expanded geometry — roughly twenty-five times the packed input,
//!    worst case near a hundred mebibytes at the queue bound — so the
//!    per-frame drain plus the worker's own backpressure keeps that
//!    retention transient instead of resident.
//!
//! Budget unit and values: the whole section is the atomic unit of every
//! stage of this pipeline — one worker result, one renderer upsert, one
//! renderer drop, one reclamation decision — so both budgets are plain,
//! decidable section counts. [`UPLOAD_BUDGET_SECTIONS`] is 64 because 64
//! section-operations per interactive frame is the proven steady-state
//! mesh budget of the client this pilot replaces (the Go application's
//! `SteadyFrameMeshWorkMax`). One maximal section submission — one mesh,
//! at most three surfaces, one instance — is the worst-case unit, and
//! real sections sit far below the frozen per-section quad ceiling.
//! [`DROP_BUDGET_SECTIONS`] is also 64: a drop is two RID frees, orders
//! of magnitude cheaper than an upsert, so an equal count keeps a
//! frame's worst case at 128 whole-section operations while reclamation
//! keeps exact pace with uploads.
//!
//! View policy, pinned to the authoritative streaming truth: the pilot
//! baseline manifest (`testdata/godot-pilot/baseline-manifest.json`)
//! records `view_distance: 32`, and the perfcheck gate validates that
//! field against the same 2..64 domain as the login protocol's
//! view-distance bounds — it is the login-declared view distance, in
//! chunks. The server derives the session subscription radius as
//! declared+1 chunks and keeps a chunk when the absolute delta of both
//! horizontal axes stays at most that radius: a horizontal Chebyshev
//! band with an inclusive boundary. Chunk X/Z equals section X/Z (a
//! chunk is one sixteen-block section column), so the radius translates
//! one-to-one into section units, and the vertical axis carries no
//! distance because the server streams whole chunk columns. Reclamation
//! mirrors exactly that set: a held section of the camera dimension is
//! reclaimed when its horizontal Chebyshev distance in section units
//! exceeds [`VIEW_RADIUS_SECTIONS`] (declared+1); a section exactly at
//! the radius is kept, matching the authoritative inclusive comparison;
//! Y never participates. The old client's own scheduling truth is the
//! same metric with no hysteresis (the LOD scheduler's exact Chebyshev
//! bands), so this pilot has none either.
//!
//! Drain-side staleness filter: a drained result is uploaded only when
//! it belongs to the current session epoch, its section lies inside the
//! camera's view band, and its decode succeeded. Everything else —
//! retired-epoch results, sections beyond the radius, decode failures —
//! is discarded at drain without any renderer call, so stale work never
//! spends upload budget on geometry the same frame's reclamation would
//! remove. Reclamation itself walks only the camera dimension: sections
//! held in other dimensions are session-reset territory (world re-entry
//! drives reset), and the drain filter prevents new cross-dimension
//! buildup because uploads happen only for the camera's dimension.
//!
//! Session reset cancels the worker's queued jobs, drains and discards
//! every already-published completed result (the worker's epoch filter
//! runs at publication, so a cancel alone does not retract results it
//! already published), resets the RID table, and moves the session to a
//! strictly greater epoch. Epochs are never reused after a cancel: every
//! reset allocates the next epoch before any later submit can run, so
//! the forbidden cancel-then-resubmit-under-one-epoch interleaving
//! cannot occur by construction.
//!
//! Metrics: [`TerrainBudgetStage::facts`] reports cumulative
//! session-lifetime accounting — packed input bytes at submit, expanded
//! output bytes and worker-side prepare durations at drain (measured by
//! the worker around its own decode, attributing prepare cost where it
//! happens instead of estimating it on the main thread), and renderer
//! wall time (reclamation frees plus section upserts) measured inside
//! `frame`. Rust upload pacing uses the elapsed drain time within this
//! frame only. The pilot retains its fixed count limit. Live counts come
//! from the RID table at the end of each frame; peak counts are
//! session-lifetime high-water marks and deliberately survive `reset`,
//! because a peak that reset clears would defeat the purpose of a
//! high-water mark. RID counts are the two table-owned RIDs per live
//! section (mesh plus instance); the three borrowed material RIDs and
//! the borrowed scenario are constant construction inputs and are not
//! counted.
//!
//! Node prohibition: the terrain path is section-granular by
//! construction — every renderer operation in this pipeline is a
//! whole-section upsert, drop, or reclaim over exactly one mesh and one
//! instance RID, never a per-block scene-tree node — and the granularity
//! test pins that decidable: a full-block-budget section (the mesher
//! worst case of six quads per block across all 4096 blocks of a
//! section) costs exactly the same two table-owned RIDs as a one-quad
//! section.

// This module's `#![allow(dead_code)]` era ended when the bridge terrain
// surface became its production consumer: the bridge session owns one
// stage, submits pulled batches, drives one frame per Godot frame, and
// reports the facts, so every stage surface below is production code.

mod stage;

use std::time::{Duration, Instant};

use crate::mesh_worker::{MeshWorker, SectionId, Submit, Take};
use crate::quad_decode::{ExpandedVertex, QUAD_BYTES, SectionGeometry, SurfaceGeometry};
use crate::terrain_resources::{SectionCoord, TerrainRenderer};

/// The login-declared view distance of the pilot baseline, in chunks.
/// The baseline manifest records `view_distance: 32`, perfcheck
/// validates it against the login protocol's 2..64 domain. The pinned
/// Go core currently declares the login MINIMUM (2) with view-distance
/// configuration deferred, so this constant is the baseline identity,
/// not today's session value — see the radius note below. Only the
/// radius below and the pinning tests read it.
#[cfg(test)]
pub(crate) const VIEW_DISTANCE_CHUNKS: i64 = 32;

/// The view radius reclamation and the drain filter use, in section
/// units: baseline view distance plus one, mirroring the server's
/// subscription-radius derivation (declared+1). The exactness claim is
/// conditional: the keep-band matches the stream radius only while the
/// session declares exactly 32 — today's minimum-declaring pilot makes
/// the band strictly wider (reclamation idles; safe direction), while a
/// future declaration above 32 would stream past the band and churn,
/// so the bridge integration must derive or assert the declared value
/// before reclamation is load-bearing. Chunk and section X/Z are the
/// same coordinate, so no unit conversion applies.
pub(crate) const VIEW_RADIUS_SECTIONS: i64 = 32 + 1;

/// Maximum whole-section upserts one frame may submit. See the module
/// documentation for the derivation against the replaced client's
/// steady-state mesh budget.
pub(crate) const UPLOAD_BUDGET_SECTIONS: usize = 64;

/// Maximum whole-section drops one frame may apply through reclamation.
/// See the module documentation for why the drop budget equals the
/// upload budget in section count while costing far less per unit.
pub(crate) const DROP_BUDGET_SECTIONS: usize = 64;

/// Table-owned RIDs one live section costs: one mesh plus one instance.
/// Surfaces live inside the mesh, and the materials and scenario are
/// borrowed construction inputs, so this is the complete per-section RID
/// cost of the terrain path.
pub(crate) const RIDS_PER_SECTION: usize = 2;

/// The first session epoch. Zero stays invalid for the same reason the
/// RID table rejects zero revisions: an uninitialized counter must never
/// alias a legitimate value.
pub(crate) const FIRST_EPOCH: u64 = 1;

/// The camera's position in section coordinates: the dimension plus the
/// horizontal section X/Z the camera column centers on. Y is absent by
/// design — the authoritative streaming truth subscribes whole chunk
/// columns, so the view band has no vertical extent to consult.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CameraSection {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) z: i32,
}

/// Owned by one Rust publication epoch. Outstanding jobs include superseded
/// work until the worker returns it, even when no live key awaits a result.
#[derive(Default)]
pub(crate) struct UploadPacing {
    outstanding: usize,
    settled_view: Option<CameraSection>,
}

impl UploadPacing {
    pub(crate) fn submitted(&mut self, jobs: usize) {
        self.outstanding += jobs;
    }

    /// Allow a millisecond for a light queue and up to two under pressure.
    /// The first ready result always gets through, even on a slow renderer.
    fn slice(&self) -> Duration {
        let extra = self.outstanding.saturating_sub(1).min(8);
        Duration::from_micros(1_000 + 125 * extra as u64)
    }
}

/// What one `frame` call did, in the same section units the budgets use.
/// Plain data, no Godot types: the bridge forwards it later, tests
/// assert on it now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameReport {
    /// Sections freed by out-of-view reclamation this frame.
    pub(crate) reclaimed_sections: usize,
    /// Reclamation found more candidates than the drop budget allowed;
    /// the next frame continues the sweep in coordinate order.
    pub(crate) reclamation_pending: bool,
    /// Prepared results that left the worker's completed queue this
    /// frame (submitted, discarded, or failed alike).
    pub(crate) drained_results: usize,
    /// Whole-section upserts the renderer accepted this frame.
    pub(crate) uploads_applied: usize,
    /// Upserts the renderer refused this frame; the failed result is
    /// dropped, the old section stays intact, and the stage advances no
    /// revision bookkeeping, so a producer resend of the same revision
    /// remains legal.
    pub(crate) uploads_failed: usize,
    /// Drained results discarded without a renderer call: retired epoch,
    /// out of view, or decode failure.
    pub(crate) uploads_discarded: usize,
}

/// The pilot-report accounting snapshot: cumulative byte and timing
/// totals, live counts, and session-lifetime peaks. Cumulative counters
/// and peaks survive [`TerrainBudgetStage::reset`]; live counts track
/// the current table state. No Godot types — typed consumption is the
/// bridge task's concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerrainBudgetFacts {
    /// Session epoch currently submitted under; strictly monotonic
    /// across resets. No `Default` derive: epoch zero is invalid
    /// (`FIRST_EPOCH` is one).
    pub(crate) epoch: u64,
    /// Frames driven.
    pub(crate) frames: u64,
    /// Session resets performed.
    pub(crate) resets: u64,
    /// Packed payload bytes accepted for prepare (submit-side,
    /// `QUAD_BYTES` per quad; counted on accept, not on reject, because
    /// a rejected payload returns to the caller uncounted and unspent).
    pub(crate) packed_input_bytes: u64,
    /// Expanded geometry bytes drained from the worker: vertex bytes
    /// plus index bytes of every successfully decoded result, counted
    /// at drain wherever the drain happens (frame or reset), including
    /// results later discarded by the view or epoch filter — the worker
    /// really expanded them, and the report must not hide that cost.
    /// Results the worker itself discards at publication (retired or
    /// superseded epochs) are never drained and stay uncounted.
    pub(crate) expanded_output_bytes: u64,
    /// Worker-side decode wall time summed over drained results;
    /// recording only, never consulted by any decision.
    pub(crate) prepare_duration: Duration,
    /// Wall time of the whole in-`frame` render phase — reclamation
    /// (including the table-range scan and candidate collection) plus
    /// section upserts; recording only, never consulted by any decision.
    pub(crate) upload_duration: Duration,
    /// Whole-section upserts the renderer accepted.
    pub(crate) uploads_applied: u64,
    /// Upserts the renderer refused.
    pub(crate) uploads_failed: u64,
    /// Drained results discarded without a renderer call.
    pub(crate) uploads_discarded: u64,
    /// Sections freed by out-of-view reclamation.
    pub(crate) reclaimed_sections: u64,
    /// Producer-driven drops applied through the stage.
    pub(crate) producer_drops_applied: u64,
    /// Live whole sections in the RID table right now.
    pub(crate) live_sections: usize,
    /// Live mesh surfaces across all held sections.
    pub(crate) live_surfaces: usize,
    /// Table-owned RIDs right now: `RIDS_PER_SECTION` per live section.
    pub(crate) live_rids: usize,
    /// Session-lifetime peaks; survive reset.
    pub(crate) peak_sections: usize,
    pub(crate) peak_surfaces: usize,
    pub(crate) peak_rids: usize,
}

/// The per-frame terrain pipeline stage: mesh-prepare worker plus
/// whole-section RID table under fixed budgets, one session epoch, and
/// the pilot report's accounting. See the module documentation for the
/// ordering, view, reset, and metric contracts.
pub(crate) struct TerrainBudgetStage {
    worker: MeshWorker,
    renderer: TerrainRenderer,
    /// The session epoch every submit currently carries. Strictly
    /// monotonic across resets; never zero; never reused after the
    /// reset that cancelled it.
    epoch: u64,
    // Cumulative counters; see `TerrainBudgetFacts` for meaning. Peaks
    // and totals are session-lifetime and survive reset by design.
    frames: u64,
    resets: u64,
    packed_input_bytes: u64,
    expanded_output_bytes: u64,
    prepare_duration: Duration,
    upload_duration: Duration,
    uploads_applied: u64,
    uploads_failed: u64,
    uploads_discarded: u64,
    reclaimed_sections: u64,
    producer_drops_applied: u64,
    peak_sections: usize,
    peak_surfaces: usize,
    peak_rids: usize,
}

/// Horizontal Chebyshev distance between the camera column and one
/// section, in section units, computed in i64 so extreme section
/// coordinates cannot overflow the per-axis delta. The metric matches
/// the authoritative streaming comparison (per-axis absolute delta,
/// horizontal axes only) and the old client's LOD scheduling truth.
fn chebyshev_sections(camera: CameraSection, coord: SectionCoord) -> i64 {
    let dx = (i64::from(coord.x) - i64::from(camera.x)).abs();
    let dz = (i64::from(coord.z) - i64::from(camera.z)).abs();
    dx.max(dz)
}

/// Whether one section is inside the camera's view band: same dimension
/// and horizontal Chebyshev distance at most the view radius. The
/// boundary is inclusive — the authoritative streaming comparison keeps
/// a chunk exactly at the radius. Y never participates.
fn section_in_view(camera: CameraSection, coord: SectionCoord) -> bool {
    coord.dimension == camera.dimension && chebyshev_sections(camera, coord) <= VIEW_RADIUS_SECTIONS
}

/// Expanded byte cost of one prepared section: vertex bytes plus index
/// bytes across the three surface classes. Error results carry no
/// geometry and contribute nothing.
fn expanded_section_bytes(geometry: &SectionGeometry) -> usize {
    fn surface_bytes(surface: &SurfaceGeometry) -> usize {
        surface.vertices.len() * std::mem::size_of::<ExpandedVertex>()
            + surface.indices.len() * std::mem::size_of::<u32>()
    }
    surface_bytes(&geometry.opaque)
        + surface_bytes(&geometry.cutout)
        + surface_bytes(&geometry.water)
}

#[cfg(test)]
#[cfg(test)]
mod tests;
