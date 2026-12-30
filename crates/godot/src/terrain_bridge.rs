mod rust;
pub(crate) use rust::RustTerrainReport;

use std::collections::VecDeque;

use crate::abi;
use crate::mesh_worker::{SectionId, Submit};
use crate::quad_decode::{QUAD_BYTES, SectionQuadBatch};
use crate::terrain_budget::{CameraSection, FrameReport, TerrainBudgetStage};
use crate::terrain_resources::SectionCoord;
#[cfg(test)]
use crate::terrain_resources::SectionSummary;

pub(crate) const INGEST_DROP_LIMIT: usize = crate::terrain_budget::DROP_BUDGET_SECTIONS;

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
    Upsert {
        id: SectionId,
        batch: SectionQuadBatch,
    },
    Drop {
        id: SectionId,
    },
}

impl DeferredOp {
    fn coord(&self) -> SectionCoord {
        SectionCoord::of(match self {
            DeferredOp::Upsert { id, .. } | DeferredOp::Drop { id } => *id,
        })
    }

    fn quad_bytes(&self) -> usize {
        match self {
            DeferredOp::Upsert { batch, .. } => batch.byte_len(),
            DeferredOp::Drop { .. } => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerrainInputs {
    pub(crate) opaque: String,
    pub(crate) cutout: String,
    pub(crate) water: String,
    pub(crate) scenario: String,
}

struct TerrainPipeline {
    stage: TerrainBudgetStage,
    camera_dimension: u32,
    deferred: VecDeque<DeferredOp>,
    deferred_quad_bytes: usize,
}

pub(crate) struct BridgeTerrain {
    pipeline: TerrainPipeline,
    pub(crate) inputs: TerrainInputs,
    rust: Option<rust::Publication>,
}

impl BridgeTerrain {
    pub(crate) fn assemble(stage: TerrainBudgetStage, inputs: TerrainInputs) -> Self {
        Self {
            pipeline: TerrainPipeline {
                stage,
                camera_dimension: 0,
                deferred: VecDeque::new(),
                deferred_quad_bytes: 0,
            },
            inputs,
            rust: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.pipeline.reset();
        self.rust = None;
    }

    pub(crate) fn is_software(&self) -> bool {
        self.pipeline.stage.is_software()
    }

    pub(crate) fn has_pending_near_uploads(&self) -> bool {
        !self.pipeline.deferred.is_empty()
            || self
                .rust
                .as_ref()
                .is_some_and(rust::Publication::has_pending)
    }

    pub(crate) fn set_atmosphere(
        &self,
        atmosphere: crate::features::environment::sky::SkyAtmosphere,
    ) {
        self.pipeline.stage.set_atmosphere(atmosphere);
    }

    pub(crate) fn upsert_far_tile(
        &self,
        key: crate::terrain_lod::FarTileKey,
        origin: [f32; 3],
        quads: &[crate::terrain_lod::decode::FarQuad],
    ) {
        self.pipeline.stage.upsert_far_tile(key, origin, quads);
    }

    pub(crate) fn remove_far_tile(&self, key: crate::terrain_lod::FarTileKey) {
        self.pipeline.stage.remove_far_tile(key);
    }

    pub(crate) fn clear_far_tiles(&self) {
        self.pipeline.stage.clear_far_tiles();
    }

    pub(crate) fn facts(&self) -> crate::terrain_budget::TerrainBudgetFacts {
        self.pipeline.stage.facts()
    }

    #[cfg(test)]
    pub(crate) fn section_summaries(&self) -> Vec<SectionSummary> {
        self.pipeline.stage.section_summaries()
    }
}

impl TerrainPipeline {
    fn reset(&mut self) {
        self.stage.reset();
        self.deferred.clear();
        self.deferred_quad_bytes = 0;
        self.camera_dimension = 0;
    }

    fn replay_deferred(&mut self, summary: &mut TerrainIngestSummary) {
        let mut drops = INGEST_DROP_LIMIT;
        while let Some(op) = self.deferred.pop_front() {
            let cost = op.quad_bytes();
            match op {
                DeferredOp::Upsert { id, batch } => match self.stage.submit(id, batch) {
                    Submit::Queued => {
                        self.deferred_quad_bytes -= cost;
                        summary.upserts_replayed += 1;
                    }
                    Submit::Full { batch } => {
                        self.deferred.push_front(DeferredOp::Upsert { id, batch });
                        break;
                    }
                    Submit::Closed => {
                        self.deferred_quad_bytes -= cost;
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
        batch: SectionQuadBatch,
        summary: &mut TerrainIngestSummary,
    ) -> Result<(), u32> {
        let cost = batch.byte_len();
        match self.stage.submit(id, batch) {
            Submit::Queued => {
                summary.upserts_submitted += 1;
                Ok(())
            }
            Submit::Full { batch } => {
                if self.deferred_quad_bytes + cost > DEFERRED_QUAD_BYTES {
                    return Err(abi::STATUS_INSUFFICIENT_CAPACITY);
                }
                self.deferred_quad_bytes += cost;
                self.deferred.push_back(DeferredOp::Upsert { id, batch });
                Ok(())
            }
            Submit::Closed => Err(abi::STATUS_INVALID_STATE),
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
