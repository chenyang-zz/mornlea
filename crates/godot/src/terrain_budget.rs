mod stage;

use std::time::{Duration, Instant};

use crate::mesh_worker::{MeshWorker, SectionId, Submit, Take};
use crate::quad_decode::{ExpandedVertex, SectionGeometry, SurfaceGeometry};
use crate::terrain_resources::{SectionCoord, TerrainRenderer};

#[cfg(test)]
pub(crate) const VIEW_DISTANCE_CHUNKS: i64 = 32;

pub(crate) const VIEW_RADIUS_SECTIONS: i64 = 32 + 1;

pub(crate) const UPLOAD_BUDGET_SECTIONS: usize = 64;

pub(crate) const DROP_BUDGET_SECTIONS: usize = 64;

pub(crate) const RIDS_PER_SECTION: usize = 2;

pub(crate) const FIRST_EPOCH: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CameraSection {
    pub(crate) dimension: u32,
    pub(crate) x: i32,
    pub(crate) z: i32,
}

#[derive(Default)]
pub(crate) struct UploadPacing {
    outstanding: usize,
    settled_view: Option<CameraSection>,
}

impl UploadPacing {
    pub(crate) fn submitted(&mut self, jobs: usize) {
        self.outstanding += jobs;
    }

    #[cfg(test)]
    fn slice(&self) -> Duration {
        self.slice_for(false)
    }

    fn slice_for(&self, software: bool) -> Duration {
        let extra = self.outstanding.saturating_sub(1).min(8);
        if software {
            Duration::from_micros(2_000 + 250 * extra as u64)
        } else {
            Duration::from_micros(1_000 + 125 * extra as u64)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImmediateOutcome {
    Applied,
    Discarded,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameReport {
    pub(crate) reclaimed_sections: usize,
    pub(crate) reclamation_pending: bool,
    pub(crate) drained_results: usize,
    pub(crate) uploads_applied: usize,
    pub(crate) uploads_failed: usize,
    pub(crate) uploads_discarded: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerrainBudgetFacts {
    pub(crate) epoch: u64,
    pub(crate) frames: u64,
    pub(crate) resets: u64,
    pub(crate) packed_input_bytes: u64,
    pub(crate) expanded_output_bytes: u64,
    pub(crate) prepare_duration: Duration,
    pub(crate) upload_duration: Duration,
    pub(crate) uploads_applied: u64,
    pub(crate) uploads_failed: u64,
    pub(crate) uploads_discarded: u64,
    pub(crate) reclaimed_sections: u64,
    pub(crate) producer_drops_applied: u64,
    pub(crate) live_sections: usize,
    pub(crate) live_surfaces: usize,
    pub(crate) live_rids: usize,
    pub(crate) peak_sections: usize,
    pub(crate) peak_surfaces: usize,
    pub(crate) peak_rids: usize,
}

pub(crate) struct TerrainBudgetStage {
    worker: MeshWorker,
    renderer: TerrainRenderer,
    epoch: u64,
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

impl TerrainBudgetStage {
    pub(crate) fn is_software(&self) -> bool {
        self.renderer.is_software()
    }

    pub(crate) fn set_atmosphere(
        &self,
        atmosphere: crate::features::environment::sky::SkyAtmosphere,
    ) {
        self.renderer.set_atmosphere(atmosphere);
    }

    pub(crate) fn upsert_far_tile(
        &self,
        key: crate::terrain_lod::FarTileKey,
        origin: [f32; 3],
        quads: &[crate::terrain_lod::decode::FarQuad],
    ) {
        self.renderer.upsert_far_tile(key, origin, quads);
    }

    pub(crate) fn remove_far_tile(&self, key: crate::terrain_lod::FarTileKey) {
        self.renderer.remove_far_tile(key);
    }

    pub(crate) fn clear_far_tiles(&self) {
        self.renderer.clear_far_tiles();
    }
}

fn chebyshev_sections(camera: CameraSection, coord: SectionCoord) -> i64 {
    let dx = (i64::from(coord.x) - i64::from(camera.x)).abs();
    let dz = (i64::from(coord.z) - i64::from(camera.z)).abs();
    dx.max(dz)
}

fn section_in_view(camera: CameraSection, coord: SectionCoord) -> bool {
    coord.dimension == camera.dimension && chebyshev_sections(camera, coord) <= VIEW_RADIUS_SECTIONS
}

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
mod tests;
