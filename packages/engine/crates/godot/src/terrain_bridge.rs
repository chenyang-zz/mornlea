//! Bridge-owned terrain pipeline between validated `PresentationFrame`
//! publications and the bounded terrain stage.

mod rust;
pub(crate) use rust::RustTerrainReport;

use std::collections::VecDeque;

use crate::abi;
use crate::mesh_worker::{SectionId, Submit};
use crate::quad_decode::QUAD_BYTES;
use crate::terrain_budget::{CameraSection, FrameReport, TerrainBudgetStage};
use crate::terrain_resources::{SectionCoord, SectionSummary};

/// Maximum producer-driven drops one presentation pass applies directly before
/// deferring the remainder to the replay queue.
pub(crate) const INGEST_DROP_LIMIT: usize = crate::terrain_budget::DROP_BUDGET_SECTIONS;

/// Retention bound of the deferred replay queue in packed-quad bytes (one
/// maximal terrain batch).
pub(crate) const DEFERRED_QUAD_BYTES: usize = abi::MAX_WORLD_BATCH_QUADS as usize * QUAD_BYTES;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerrainIngestSummary {
    pub(crate) upserts_submitted: usize,
    pub(crate) upserts_replayed: usize,
    pub(crate) drops_applied: usize,
    pub(crate) drops_refused: usize,
    pub(crate) drops_replayed: usize,
    pub(crate) deferred_pending: usize,
}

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

/// Attach identity for idempotent re-attachment checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerrainInputs {
    pub(crate) opaque: String,
    pub(crate) cutout: String,
    pub(crate) water: String,
    pub(crate) scenario: String,
}

/// Bridge-owned terrain pipeline over one assembled budget stage.
pub(crate) struct BridgeTerrain {
    stage: TerrainBudgetStage,
    pub(crate) inputs: TerrainInputs,
    camera_dimension: u32,
    deferred: VecDeque<DeferredOp>,
    deferred_quad_bytes: usize,
    rust: Option<rust::Publication>,
}

impl BridgeTerrain {
    pub(crate) fn assemble(stage: TerrainBudgetStage, inputs: TerrainInputs) -> Self {
        Self {
            stage,
            inputs,
            camera_dimension: 0,
            deferred: VecDeque::new(),
            deferred_quad_bytes: 0,
            rust: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.stage.reset();
        self.rust = None;
        self.deferred.clear();
        self.deferred_quad_bytes = 0;
        self.camera_dimension = 0;
    }

    pub(crate) fn facts(&self) -> crate::terrain_budget::TerrainBudgetFacts {
        self.stage.facts()
    }

    pub(crate) fn section_summaries(&self) -> Vec<SectionSummary> {
        self.stage.section_summaries()
    }

    pub(crate) fn summary_json(&self) -> String {
        let facts = self.facts();
        let mut json = String::from("{\"status\":0,\"sections\":[");
        for (index, summary) in self.section_summaries().iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"dimension\":{},\"x\":{},\"y\":{},\"z\":{},\"revision\":{},\"surfaces\":{}}}",
                summary.coord.dimension,
                summary.coord.x,
                summary.coord.y,
                summary.coord.z,
                summary.revision,
                summary.surfaces
            ));
        }
        json.push_str(&format!(
            "],\"facts\":{{\"epoch\":{},\"frames\":{},\"resets\":{},\"packed_input_bytes\":{},\
\"expanded_output_bytes\":{},\"prepare_duration_ns\":{},\"upload_duration_ns\":{},\
\"uploads_applied\":{},\"uploads_failed\":{},\"uploads_discarded\":{},\"reclaimed_sections\":{},\
\"producer_drops_applied\":{},\"live_sections\":{},\"live_surfaces\":{},\"live_rids\":{},\
\"peak_sections\":{},\"peak_surfaces\":{},\"peak_rids\":{}}}}}",
            facts.epoch,
            facts.frames,
            facts.resets,
            facts.packed_input_bytes,
            facts.expanded_output_bytes,
            facts.prepare_duration.as_nanos(),
            facts.upload_duration.as_nanos(),
            facts.uploads_applied,
            facts.uploads_failed,
            facts.uploads_discarded,
            facts.reclaimed_sections,
            facts.producer_drops_applied,
            facts.live_sections,
            facts.live_surfaces,
            facts.live_rids,
            facts.peak_sections,
            facts.peak_surfaces,
            facts.peak_rids
        ));
        json
    }

    /// Replay deferred operations in FIFO order; stop on the first refused
    /// upsert or once the per-call drop limit is exhausted.
    fn replay_deferred(&mut self, summary: &mut TerrainIngestSummary) {
        let mut drops = INGEST_DROP_LIMIT;
        while let Some(op) = self.deferred.pop_front() {
            let cost = op.quad_bytes();
            match op {
                DeferredOp::Upsert { id, packed } => match self.stage.submit(id, packed) {
                    Submit::Queued => {
                        self.deferred_quad_bytes -= cost;
                        summary.upserts_replayed += 1;
                    }
                    refused => {
                        let packed = match refused {
                            Submit::Full { packed } | Submit::Closed { packed } => packed,
                            Submit::Queued => unreachable!("matched above"),
                        };
                        self.deferred.push_front(DeferredOp::Upsert { id, packed });
                        break;
                    }
                },
                DeferredOp::Drop { id } => {
                    if drops == 0 {
                        self.deferred.push_front(DeferredOp::Drop { id });
                        break;
                    }
                    drops -= 1;
                    match self.stage.drop_section(id) {
                        Ok(()) => summary.drops_replayed += 1,
                        Err(_) => summary.drops_refused += 1,
                    }
                }
            }
        }
    }

    fn submit_or_defer_upsert(
        &mut self,
        id: SectionId,
        packed: Vec<u64>,
        summary: &mut TerrainIngestSummary,
    ) -> Result<(), u32> {
        let cost = packed.len() * QUAD_BYTES;
        match self.stage.submit(id, packed) {
            Submit::Queued => {
                summary.upserts_submitted += 1;
                Ok(())
            }
            refused => {
                let packed = match refused {
                    Submit::Full { packed } | Submit::Closed { packed } => packed,
                    Submit::Queued => unreachable!("matched above"),
                };
                if self.deferred_quad_bytes + cost > DEFERRED_QUAD_BYTES {
                    return Err(abi::STATUS_INSUFFICIENT_CAPACITY);
                }
                self.deferred_quad_bytes += cost;
                self.deferred.push_back(DeferredOp::Upsert { id, packed });
                Ok(())
            }
        }
    }

    fn apply_or_defer_drop(&mut self, id: SectionId, summary: &mut TerrainIngestSummary) {
        let applied = summary.drops_applied + summary.drops_replayed + summary.drops_refused;
        if applied >= INGEST_DROP_LIMIT {
            self.deferred.push_back(DeferredOp::Drop { id });
            return;
        }
        match self.stage.drop_section(id) {
            Ok(()) => summary.drops_applied += 1,
            Err(_) => summary.drops_refused += 1,
        }
    }

    fn retain_deferred(&mut self, keep: impl Fn(SectionCoord) -> bool) {
        let mut index = 0;
        while index < self.deferred.len() {
            let coord = self.deferred[index].coord();
            if keep(coord) {
                index += 1;
            } else {
                let removed = self.deferred.remove(index);
                self.deferred_quad_bytes -= removed.map(|op| op.quad_bytes()).unwrap_or(0);
            }
        }
    }
}

#[cfg(test)]
mod tests;
