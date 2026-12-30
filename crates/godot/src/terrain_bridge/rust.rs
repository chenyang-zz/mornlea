use super::*;
use crate::abi::boundary::CoreTokenValue;
use crate::quad_decode::{SUB_BOX_QUAD_BYTES, SubBoxQuad};
use crate::terrain_budget::UploadPacing;
use ::client::{
    ClientError, ClientLimits, FamilyOperation, FamilyRecords, PreparedGeometry,
    PreparedResourceKey, PresentationFrame, SessionEpoch, SessionPhase, TerrainKey,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(super) struct Publication {
    owner: CoreTokenValue,
    epoch: SessionEpoch,
    frame: u64,
    pending: HashMap<SectionCoord, u64>,
    pacing: UploadPacing,
}

impl Publication {
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct RustTerrainReport {
    pub(crate) live_sections: usize,
    pub(crate) pending_uploads: usize,
    pub(crate) ingest: TerrainIngestSummary,
    pub(crate) uploads: FrameReport,
}

impl BridgeTerrain {
    pub(crate) fn owner(&self) -> Option<CoreTokenValue> {
        self.rust.as_ref().map(|state| state.owner)
    }

    pub(crate) fn present(
        &mut self,
        owner: CoreTokenValue,
        frame: &PresentationFrame,
        resolve: impl Fn(&PreparedResourceKey) -> Result<Arc<PreparedGeometry>, ClientError>,
    ) -> Result<RustTerrainReport, ClientError> {
        let epoch = frame.session_epoch();
        let revision = frame.frame_index();
        if let Some(state) = &self.rust {
            if state.owner != owner || state.epoch != epoch {
                return Err(ClientError::InvalidState);
            }
            if revision <= state.frame {
                return Err(ClientError::InvalidInput);
            }
        }
        let Some(Batch {
            camera,
            changes,
            bytes,
        }) = Batch::resolve(frame, self, resolve)?
        else {
            self.reset();
            return Ok(RustTerrainReport::default());
        };
        let dimension = camera.dimension;
        if dimension != self.pipeline.camera_dimension {
            self.reset();
            self.pipeline.camera_dimension = dimension;
        }
        if !self.pipeline.deferred.is_empty() {
            let retained = self
                .pipeline
                .deferred
                .iter()
                .filter(|op| !changes.contains_key(&op.coord()));
            let (mut count, mut total) = (changes.len(), bytes);
            for op in retained {
                count += 1;
                total += op.quad_bytes();
            }
            if count > ClientLimits::MAX_FAMILY_RECORDS || total > DEFERRED_QUAD_BYTES {
                return Err(ClientError::Capacity);
            }
            self.pipeline
                .retain_deferred(|coord| !changes.contains_key(&coord));
        }
        let mut ingest = TerrainIngestSummary::default();
        let immediate = self.pipeline.stage.is_software();
        let mut immediate_applied = 0usize;
        let mut immediate_discarded = 0usize;
        let mut immediate_failed = 0usize;
        let mut async_submitted = 0usize;
        let state = self.rust.get_or_insert_with(|| Publication {
            owner,
            epoch,
            frame: revision,
            pending: HashMap::new(),
            pacing: UploadPacing::default(),
        });
        state.frame = revision;
        self.pipeline.replay_deferred(&mut ingest);
        for (coord, batch) in changes {
            let id = SectionId {
                dimension: coord.dimension,
                x: coord.x,
                y: coord.y,
                z: coord.z,
                revision,
            };
            if batch.is_empty() {
                state.pending.remove(&coord);
                self.pipeline.apply_or_defer_drop(id, &mut ingest);
            } else if immediate && immediate_applied < crate::terrain_budget::UPLOAD_BUDGET_SECTIONS
            {
                state.pending.remove(&coord);
                match self.pipeline.stage.upsert_immediate(camera, id, &batch) {
                    crate::terrain_budget::ImmediateOutcome::Applied => {
                        ingest.upserts_submitted += 1;
                        immediate_applied += 1;
                    }
                    crate::terrain_budget::ImmediateOutcome::Discarded => {
                        immediate_discarded += 1;
                    }
                    crate::terrain_budget::ImmediateOutcome::Failed => {
                        immediate_failed += 1;
                    }
                }
            } else {
                let before = ingest.upserts_submitted;
                self.pipeline
                    .submit_or_defer_upsert(id, batch, &mut ingest)
                    .map_err(|word| {
                        if word == abi::STATUS_INVALID_STATE {
                            ClientError::InvalidState
                        } else {
                            ClientError::Capacity
                        }
                    })?;
                if ingest.upserts_submitted > before {
                    async_submitted += 1;
                }
                state.pending.insert(coord, revision);
            }
        }
        ingest.deferred_pending = self.pipeline.deferred.len();
        state
            .pacing
            .submitted(async_submitted + ingest.upserts_replayed);
        let mut uploads = self
            .pipeline
            .stage
            .frame_if(camera, Some(&mut state.pacing), |id| {
                let coord = SectionCoord::of(id);
                if state.pending.get(&coord) != Some(&id.revision) {
                    return false;
                }
                state.pending.remove(&coord);
                true
            });
        uploads.uploads_applied += immediate_applied;
        uploads.uploads_discarded += immediate_discarded;
        uploads.uploads_failed += immediate_failed;
        let pending_uploads = state.pending.len();
        Ok(RustTerrainReport {
            live_sections: self.facts().live_sections,
            pending_uploads,
            ingest,
            uploads,
        })
    }
}

struct Batch {
    camera: CameraSection,
    changes: BTreeMap<SectionCoord, SectionQuadBatch>,
    bytes: usize,
}

impl Batch {
    fn resolve(
        frame: &PresentationFrame,
        terrain: &BridgeTerrain,
        resolve: impl Fn(&PreparedResourceKey) -> Result<Arc<PreparedGeometry>, ClientError>,
    ) -> Result<Option<Self>, ClientError> {
        let epoch = frame.session_epoch();
        let mut dimension = terrain.pipeline.camera_dimension;
        let mut position = [0.0; 3];
        let mut records = &[][..];
        for family in frame.families() {
            match family.records() {
                FamilyRecords::Session(items) => {
                    if items.iter().any(|record| {
                        matches!(
                            record.phase(),
                            SessionPhase::Closing | SessionPhase::Disconnected
                        )
                    }) {
                        return Ok(None);
                    }
                }
                FamilyRecords::PlayerView(items) => {
                    if let Some(view) = items.last() {
                        position = view
                            .predicted_pose()
                            .unwrap_or(view.confirmed_pose())
                            .position();
                    }
                }
                FamilyRecords::Terrain(items) => records = items,
                _ => {}
            }
        }

        let mut changes = BTreeMap::new();
        let mut bytes = 0;

        for record in records {
            let TerrainKey::Section(section) = record.key() else {
                continue;
            };
            let coord = SectionCoord {
                dimension: record.dimension().get().into(),
                x: section.chunk().x(),
                y: section.section().into(),
                z: section.chunk().z(),
            };
            let batch = match (record.header().operation(), record.resource()) {
                (FamilyOperation::Remove, None) => SectionQuadBatch::default(),
                (FamilyOperation::Upsert, Some(key))
                    if key.epoch() == epoch
                        && key.dimension() == record.dimension()
                        && key.key() == record.key()
                        && key.generation() == record.generation()
                        && key.content_revision() == record.content_revision() =>
                {
                    dimension = coord.dimension;
                    let geometry = resolve(key)?;
                    let PreparedGeometry::Near(quads) = geometry.as_ref() else {
                        return Err(ClientError::InvalidInput);
                    };
                    let section_bytes: usize = quads
                        .iter()
                        .map(|quad| {
                            if quad.sub_bounds().is_some() {
                                SUB_BOX_QUAD_BYTES
                            } else {
                                QUAD_BYTES
                            }
                        })
                        .sum();
                    bytes += section_bytes;
                    if bytes > DEFERRED_QUAD_BYTES {
                        return Err(ClientError::Capacity);
                    }
                    let mut out = SectionQuadBatch::default();
                    for quad in quads.iter() {
                        if let Some(bounds) = quad.sub_bounds() {
                            out.sub_boxes.push(SubBoxQuad {
                                x: quad.x(),
                                y: quad.y(),
                                z: quad.z(),
                                face: quad.face(),
                                material: quad.material(),
                                ao: quad.ao(),
                                light: quad.light(),
                                bounds,
                            });
                        } else {
                            out.packed.push(quad.packed());
                        }
                    }
                    out
                }
                _ => return Err(ClientError::InvalidInput),
            };
            if batch.is_empty()
                && !terrain.pipeline.stage.contains_section(coord)
                && !terrain
                    .rust
                    .as_ref()
                    .is_some_and(|state| state.pending.contains_key(&coord))
            {
                changes.remove(&coord);
            } else {
                changes.insert(coord, batch);
            }
        }
        let camera = CameraSection {
            dimension,
            x: (position[0].floor() as i32).div_euclid(16),
            z: (position[2].floor() as i32).div_euclid(16),
        };
        Ok(Some(Self {
            camera,
            changes,
            bytes,
        }))
    }
}
