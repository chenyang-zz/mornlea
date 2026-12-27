use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::sync::Arc;

use domain::{ChunkPos, Dimension};
use engine::native::contracts::mesh::{MeshQuad, MeshRegistry, MeshView};
use engine::native::contracts::world::{LodQuad, LodRequest, WorldgenParams};
use engine::native::lod::LodCoverage;
use protocol::MIN_Y;

use crate::contracts::{
    ClientError, ClientLimits, ClientWorkBudget, PreparationPort, SessionEpoch,
};

mod jobs;
pub mod lod;
mod native;
pub(crate) mod near;
mod queue;
pub use jobs::*;
pub use queue::PreparationQueue;

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum LodStep {
    Two,
    Four,
    Eight,
}

impl LodStep {
    pub fn value(self) -> u8 {
        match self {
            LodStep::Two => 2,
            LodStep::Four => 4,
            LodStep::Eight => 8,
        }
    }

    pub fn try_new(value: u8) -> Result<Self, ClientError> {
        match value {
            2 => Ok(LodStep::Two),
            4 => Ok(LodStep::Four),
            8 => Ok(LodStep::Eight),
            _ => Err(ClientError::InvalidInput),
        }
    }

    pub(crate) fn to_native(self) -> engine::native::contracts::world::LodStep {
        match self {
            LodStep::Two => engine::native::contracts::world::LodStep::Two,
            LodStep::Four => engine::native::contracts::world::LodStep::Four,
            LodStep::Eight => engine::native::contracts::world::LodStep::Eight,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LodConfig {
    enabled: bool,
    view_distance: u8,
    far_multiplier: u8,
    step: LodStep,
    bytes_per_frame: u32,
}

impl LodConfig {
    pub const VIEW_DISTANCE_MIN: u8 = 2;
    pub const VIEW_DISTANCE_MAX: u8 = 64;
    pub const FAR_MULTIPLIER_MIN: u8 = 2;
    pub const FAR_MULTIPLIER_MAX: u8 = 8;
    pub const DEFAULT_FAR_MULTIPLIER: u8 = 3;

    pub fn try_new(
        enabled: bool,
        view_distance: u8,
        far_multiplier: u8,
        step: LodStep,
        bytes_per_frame: u32,
    ) -> Result<Self, ClientError> {
        if !(Self::VIEW_DISTANCE_MIN..=Self::VIEW_DISTANCE_MAX).contains(&view_distance) {
            return Err(ClientError::InvalidInput);
        }
        if !(Self::FAR_MULTIPLIER_MIN..=Self::FAR_MULTIPLIER_MAX).contains(&far_multiplier) {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            enabled,
            view_distance,
            far_multiplier,
            step,
            bytes_per_frame,
        })
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn view_distance(&self) -> u8 {
        self.view_distance
    }

    pub fn far_multiplier(&self) -> u8 {
        self.far_multiplier
    }

    pub fn step(&self) -> LodStep {
        self.step
    }

    pub fn bytes_per_frame(&self) -> u32 {
        self.bytes_per_frame
    }
}

/// A near-terrain section key: one chunk column and the section index inside
/// it. The section is below the fixed 24-section world height.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SectionKey {
    chunk: ChunkPos,
    section: u8,
}

impl SectionKey {
    pub const SECTIONS_PER_CHUNK: u8 = 24;

    pub fn try_new(chunk: ChunkPos, section: u8) -> Result<Self, ClientError> {
        if section >= Self::SECTIONS_PER_CHUNK {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { chunk, section })
    }

    pub fn chunk(&self) -> ChunkPos {
        self.chunk
    }

    pub fn section(&self) -> u8 {
        self.section
    }
}

/// A far-LOD tile position: checked i32 coordinates in 64-block tile units,
/// not chunk units. Negative tiles are legal world geometry.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TilePos {
    x: i32,
    z: i32,
}

impl TilePos {
    pub fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    pub fn x(&self) -> i32 {
        self.x
    }

    pub fn z(&self) -> i32 {
        self.z
    }
}

/// The closed terrain key union. A far tile is never published under a fake
/// section identity, and every ordered removal names the full key.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TerrainKey {
    Section(SectionKey),
    LodTile(TilePos),
}

/// The visibility class of one terrain key; it must match the key tag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerrainVisibility {
    Near,
    Far,
}

/// The checked sky and block light summary; both channels are at most 15.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightSummary {
    sky: u8,
    block: u8,
}

impl LightSummary {
    pub fn try_new(sky: u8, block: u8) -> Result<Self, ClientError> {
        if sky > 15 || block > 15 {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { sky, block })
    }

    pub fn sky(&self) -> u8 {
        self.sky
    }

    pub fn block(&self) -> u8 {
        self.block
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PreparedResourceKey {
    epoch: SessionEpoch,
    dimension: Dimension,
    key: TerrainKey,
    generation: u64,
    content_revision: u64,
    job_id: NonZeroU64,
}

impl PreparedResourceKey {
    pub fn try_new(
        epoch: SessionEpoch,
        dimension: Dimension,
        key: TerrainKey,
        generation: u64,
        content_revision: u64,
        job_id: u64,
    ) -> Result<Self, ClientError> {
        let job_id = NonZeroU64::try_from(job_id).map_err(|_| ClientError::InvalidInput)?;
        Ok(Self {
            epoch,
            dimension,
            key,
            generation,
            content_revision,
            job_id,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub fn key(&self) -> &TerrainKey {
        &self.key
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn content_revision(&self) -> u64 {
        self.content_revision
    }

    pub fn job_id(&self) -> NonZeroU64 {
        self.job_id
    }
}

struct PendingUnit {
    cancelled: std::sync::atomic::AtomicBool,
    frame_near: bool,
    ticket: PreparationTicket,
    job: PreparationJob,
    charge: usize,
    references: Vec<usize>,
}

struct CompletedUnit {
    surface_sections: u32,
    result: PreparationResult,
    charge: usize,
}

struct RetainedSlot {
    current: RetainedUnit,
    proposed: Option<RetainedUnit>,
}

pub(crate) enum CutoutSource {
    Published,
    Candidate,
}

struct RetainedUnit {
    key: PreparedResourceKey,
    geometry: Arc<PreparedGeometry>,
    surface_sections: u32,
    cutout: Option<(LodCoverage, Arc<PreparedGeometry>)>,
}

struct HighWaterMark {
    dimension: Dimension,
    terrain: TerrainKey,
    epoch: u64,
    generation: u64,
    content: u64,
    job_id: u64,
    delivered: bool,
}

impl HighWaterMark {
    fn identity(&self) -> (u64, u64, u64, u64) {
        (self.epoch, self.generation, self.content, self.job_id)
    }
}

fn registry_allocation(registry: &MeshRegistry) -> usize {
    std::mem::size_of_val(registry.entries()) + registry.visibility().len() * 8 + 4
}

fn geometry_allocation(geometry: &PreparedGeometry) -> usize {
    1 + match geometry {
        PreparedGeometry::Near(quads) => std::mem::size_of::<MeshQuad>() * quads.capacity(),
        PreparedGeometry::Far(quads) => std::mem::size_of::<LodQuad>() * quads.capacity(),
    }
}

#[cfg(test)]
#[path = "preparation/tests.rs"]
mod tests;
