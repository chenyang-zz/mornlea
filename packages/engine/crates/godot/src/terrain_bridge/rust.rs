//! Translate only retained native section resources into worker commands.
//! A frame can remove and then replace a section. Keep its final operation
//! and let the existing renderer atomically replace the previous instance.
use super::*;
use crate::abi::boundary::CoreTokenValue;
use crate::terrain_budget::UploadPacing;
use ::client_core::{
    ClientError, ClientLimits, FamilyOperation, FamilyRecords, PreparedGeometry,
    PreparedResourceKey, PresentationFrame, SessionEpoch, SessionPhase, TerrainKey,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(super) struct Publication {
    owner: CoreTokenValue,
    epoch: SessionEpoch,
    frame: u64,
    // At most one entry per pending worker job or deferred upsert. A drop
    // invalidates the entry before an older worker result can become visible.
    pending: HashMap<SectionCoord, u64>,
    pacing: UploadPacing,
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
        if dimension != self.camera_dimension {
            self.reset();
            self.camera_dimension = dimension;
        }
        if !self.deferred.is_empty() {
            let retained = self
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
            self.retain_deferred(|coord| !changes.contains_key(&coord));
        }
        let mut ingest = TerrainIngestSummary {
            operations: changes.len(),
            record_quad_bytes: bytes,
            ..Default::default()
        };
        let mut state = self.rust.take().unwrap_or_else(|| Publication {
            owner,
            epoch,
            frame: revision,
            pending: HashMap::new(),
            pacing: UploadPacing::default(),
        });
        state.frame = revision;
        self.replay_deferred(&mut ingest);
        for (coord, packed) in changes {
            let id = SectionId {
                dimension: coord.dimension,
                x: coord.x,
                y: coord.y,
                z: coord.z,
                revision,
            };
            if packed.is_empty() {
                state.pending.remove(&coord);
                self.apply_or_defer_drop(id, &mut ingest);
            } else {
                state.pending.insert(coord, revision);
                self.submit_or_defer_upsert(id, packed, &mut ingest)
                    .map_err(|_| ClientError::Capacity)?;
            }
        }
        ingest.deferred_pending = self.deferred.len();
        state
            .pacing
            .submitted(ingest.upserts_submitted + ingest.upserts_replayed);
        let uploads = self.stage.frame_if(camera, Some(&mut state.pacing), |id| {
            let coord = SectionCoord::of(id);
            if state.pending.get(&coord) != Some(&id.revision) {
                return false;
            }
            state.pending.remove(&coord);
            true
        });
        let pending_uploads = state.pending.len();
        self.rust = Some(state);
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
    changes: BTreeMap<SectionCoord, Vec<u64>>,
    bytes: usize,
}

impl Batch {
    fn resolve(
        frame: &PresentationFrame,
        terrain: &BridgeTerrain,
        resolve: impl Fn(&PreparedResourceKey) -> Result<Arc<PreparedGeometry>, ClientError>,
    ) -> Result<Option<Self>, ClientError> {
        let epoch = frame.session_epoch();
        let mut dimension = terrain.camera_dimension;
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

        // Resolve the complete change set before mutating worker or RID state.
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
            let packed = match (record.header().operation(), record.resource()) {
                (FamilyOperation::Remove, None) => Vec::new(),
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
                    bytes += quads.len() * QUAD_BYTES;
                    if bytes > DEFERRED_QUAD_BYTES {
                        return Err(ClientError::Capacity);
                    }
                    quads.iter().map(|quad| quad.packed()).collect()
                }
                _ => return Err(ClientError::InvalidInput),
            };
            // Empty sections dominate initial publications. No renderer drop
            // is needed unless this coordinate is live or awaiting upload.
            if packed.is_empty()
                && !terrain.stage.contains_section(coord)
                && !terrain
                    .rust
                    .as_ref()
                    .is_some_and(|state| state.pending.contains_key(&coord))
            {
                changes.remove(&coord);
            } else {
                changes.insert(coord, packed);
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
