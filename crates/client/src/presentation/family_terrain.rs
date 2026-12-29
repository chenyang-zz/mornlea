use std::sync::Arc;

use domain::{ChunkPos, Dimension};
use engine::native::contracts::world::WorldgenParams;

use crate::contracts::{
    ClientError, ClientWorkBudget, FAMILY_TERRAIN, FamilyOperation, PreparationPort, RecordHeader,
    SessionEpoch,
};
use crate::preparation::lod::LodSelection;
use crate::preparation::near::SectionSummary;
use crate::preparation::{
    InvalidationReport, LightSummary, PreparationJob, PreparationPayload, PreparationQueue,
    PreparationResult, PreparationTicket, PreparedResourceKey, RejectedPreparation, TerrainKey,
    TerrainVisibility, lod,
};
use crate::presentation::ProjectionView;
use crate::presentation::assembly::validate_family_budget;
use crate::presentation::frame::{FamilyRecords, TerrainMaterial, TerrainRecord};

mod coverage;
mod publisher;

use coverage::EvictedShells;
pub(crate) use publisher::{NearAdmissions, TerrainPrepareRequest};

fn far_shell_light() -> LightSummary {
    LightSummary::try_new(15, 0).expect("checked shell summary")
}

fn removal_light() -> LightSummary {
    LightSummary::try_new(0, 0).expect("checked removal summary")
}

fn far_shell_summary() -> SectionSummary {
    SectionSummary {
        material: TerrainMaterial::Opaque,
        light: far_shell_light(),
    }
}

/// Owns published references, exact admission summaries and retry-owned upserts.
/// Mirror, ring and geometry state remain with their existing providers.
pub struct TerrainPublisher {
    published: Vec<PreparedResourceKey>,
    evicted: EvictedShells,
    summaries: Vec<(PreparedResourceKey, SectionSummary)>,
    retry: Vec<(PreparedResourceKey, SectionSummary)>,
}

/// A checked terrain proposal whose references retire only at whole-frame commit.
/// Dropping a proposal leaves newly prepared upserts retry-owned by the publisher.
pub struct TerrainPublication {
    records: Vec<TerrainRecord>,
    published: Vec<PreparedResourceKey>,
    evicted: EvictedShells,
    retire: Vec<PreparedResourceKey>,
    processed_meshes: u16,
}

impl TerrainPublication {
    pub fn processed_meshes(&self) -> u16 {
        self.processed_meshes
    }

    pub fn records(&self) -> &[TerrainRecord] {
        &self.records
    }
}

fn held_revision(view: &ProjectionView<'_>, dimension: Dimension, chunk: ChunkPos) -> Option<u64> {
    view.mirror()
        .world()
        .chunks()
        .get(&(dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())))
        .copied()
}

fn held_section_revision(
    view: &ProjectionView<'_>,
    dimension: Dimension,
    section: crate::preparation::SectionKey,
) -> Option<u64> {
    view.mirror().world().section_revision(dimension, section)
}

fn visibility_of(key: &TerrainKey) -> TerrainVisibility {
    match key {
        TerrainKey::Section(_) => TerrainVisibility::Near,
        TerrainKey::LodTile(_) => TerrainVisibility::Far,
    }
}

fn removal_record(
    view: &ProjectionView<'_>,
    key: PreparedResourceKey,
) -> Result<TerrainRecord, ClientError> {
    let header = RecordHeader::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        None,
        FamilyOperation::Remove,
    )?;
    TerrainRecord::try_new(
        header,
        key.dimension(),
        *key.key(),
        key.content_revision(),
        key.generation(),
        TerrainMaterial::Opaque,
        visibility_of(key.key()),
        removal_light(),
        None,
    )
}

fn upsert_record(
    view: &ProjectionView<'_>,
    key: PreparedResourceKey,
    material: TerrainMaterial,
    light: LightSummary,
) -> Result<TerrainRecord, ClientError> {
    let header = RecordHeader::try_new(
        view.frame_epoch(),
        view.frame_revision(),
        None,
        FamilyOperation::Upsert,
    )?;
    TerrainRecord::try_new(
        header,
        key.dimension(),
        *key.key(),
        key.content_revision(),
        key.generation(),
        material,
        visibility_of(key.key()),
        light,
        Some(key),
    )
}

struct PortProbe<'a> {
    queue: &'a mut PreparationQueue,
    drained: Vec<(PreparedResourceKey, bool)>,
    remaining: u16,
    failure: Option<ClientError>,
    queue_full: bool,
}

impl PreparationPort for PortProbe<'_> {
    fn try_submit(
        &mut self,
        job: PreparationJob,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        if self.remaining == 0 {
            return Err(RejectedPreparation::try_new(ClientError::Capacity, job)
                .expect("bounded rejection"));
        }
        let ticket = self.queue.try_submit(job).inspect_err(|rejected| {
            self.queue_full = rejected.error() == ClientError::Capacity;
        })?;
        self.remaining -= 1;
        Ok(ticket)
    }

    fn poll_ready(&mut self) -> Option<PreparationResult> {
        let result = self.queue.poll_ready()?;
        let key = *result.key();
        let delivered = result.outcome().is_ok();
        if let Err(error) = result.outcome() {
            self.failure.get_or_insert(*error);
        }
        self.drained.push((key, delivered));
        Some(result)
    }

    fn invalidate(&mut self, epoch: SessionEpoch) -> InvalidationReport {
        self.queue.invalidate(epoch)
    }
}
