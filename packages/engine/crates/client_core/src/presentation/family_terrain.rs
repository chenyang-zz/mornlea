//! Terrain publication over the confirmed mirror and bounded preparation owners.
//!
//! Near admission summaries name exact accepted resource keys. Preparation may
//! advance workers and the far ring, but keeps drained upserts retry-owned and
//! preserves every previously published reference until whole-frame commit.
//! The staged proposal carries ordered records, prebuilt next references and
//! exact retirements; commit releases those keys and moves the prepared state.
//! Rejected admission changes no summary, and rejected publication consumes no
//! previously published resource. Never-published stale results release promptly.

use std::sync::Arc;

use domain::{ChunkPos, Dimension};
use engine::native::contracts::world::WorldgenParams;

use crate::contracts::{
    ClientError, ClientWorkBudget, FAMILY_TERRAIN, FamilyOperation, PreparationPort, RecordHeader,
    SessionEpoch,
};
use crate::preparation::lod::LodSelection;
use crate::preparation::{
    InvalidationReport, LightSummary, OwnedMeshView, PreparationJob, PreparationPayload,
    PreparationQueue, PreparationResult, PreparationTicket, PreparedResourceKey,
    RejectedPreparation, TerrainKey, TerrainVisibility, lod,
};
use crate::presentation::ProjectionView;
use crate::presentation::assembly::validate_family_budget;
use crate::presentation::frame::{FamilyRecords, TerrainMaterial, TerrainRecord};

mod publisher;

/// The far-shell light summary: the procedural shell renders a sky-lit
/// opaque surface, so the sky channel is full and the block channel has no
/// source. Material and light for a near record come from its recorded
/// admission summary instead.
fn far_shell_light() -> LightSummary {
    LightSummary::try_new(15, 0).expect("checked shell summary")
}

/// The empty summary a removal carries: a drop names its full key and no
/// content, so the record's material and light fields are the neutral
/// values the checked constructor admits.
fn removal_light() -> LightSummary {
    LightSummary::try_new(0, 0).expect("checked removal summary")
}

/// The far-shell admission summary: the same neutral class a fresh far
/// upsert carries, kept beside the retry entry so a re-attempt needs no
/// other state.
fn far_shell_summary() -> SectionSummary {
    SectionSummary {
        material: TerrainMaterial::Opaque,
        light: far_shell_light(),
    }
}

/// The material class and light channels of one near payload, recorded once
/// at admission from the real owned mesh view and its shared registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SectionSummary {
    material: TerrainMaterial,
    light: LightSummary,
}

/// Summarizes one owned near payload: a referenced fluid entry publishes
/// `Water`, a referenced cutout entry `Cutout`, and otherwise the section is
/// `Opaque`; the block channel is the brightest referenced emission and the
/// sky channel is full exactly when the section contains air. These are the
/// registry facts the accepted mesh oracles classify; per-quad light and
/// sky occlusion above the section belong to the later native build seam
/// and are deliberately not invented here.
fn summarize_payload(payload: &OwnedMeshView) -> SectionSummary {
    let registry = payload.registry();
    let entries = registry.entries();
    let air = registry.air();
    let mut material = TerrainMaterial::Opaque;
    let mut block = 0u8;
    let mut sky = false;
    // Repeated IDs cannot change the material class or maximum emission.
    // One bit per u16 also covers unknown IDs and sparse custom registries.
    let mut seen = [0u64; 65_536 / 64];
    // Mesh input is laid out in 27 contiguous sections. Check uniform
    // sections in wide lanes instead of looking up 4096 identical IDs.
    let sections = payload.blocks().chunks_exact(domain::BLOCKS_PER_SECTION);
    for &value in sections.flat_map(|section| {
        let repeated = [section[0]; 16];
        if section.chunks_exact(16).all(|lane| lane == repeated) {
            &section[..1]
        } else {
            section
        }
    }) {
        let word = &mut seen[usize::from(value) / 64];
        let bit = 1u64 << (value % 64);
        if *word & bit != 0 {
            continue;
        }
        *word |= bit;
        if value == air {
            sky = true;
            continue;
        }
        let Ok(index) = entries.binary_search_by(|entry| entry.id.cmp(&value)) else {
            continue;
        };
        let entry = &entries[index];
        if entry.fluid_height > 0 {
            material = TerrainMaterial::Water;
        } else if !entry.opaque && material != TerrainMaterial::Water {
            material = TerrainMaterial::Cutout;
        }
        block = block.max(entry.emission);
    }
    // The registry constructor bounds every emission at fifteen, so both
    // channels are always inside the checked light range.
    SectionSummary {
        material,
        light: LightSummary::try_new(if sky { 15 } else { 0 }, block)
            .expect("registry emissions are within the light range"),
    }
}

/// Owns published references, exact admission summaries and retry-owned upserts.
/// Mirror, ring and geometry state remain with their existing providers.
pub struct TerrainPublisher {
    published: Vec<PreparedResourceKey>,
    summaries: Vec<(PreparedResourceKey, SectionSummary)>,
    retry: Vec<(PreparedResourceKey, SectionSummary)>,
}

/// A checked terrain proposal whose references retire only at whole-frame commit.
/// Dropping a proposal leaves newly prepared upserts retry-owned by the publisher.
pub struct TerrainPublication {
    records: Vec<TerrainRecord>,
    published: Vec<PreparedResourceKey>,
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

/// The confirmed content revision of one chunk column, if the mirror holds
/// it. The lookup key is the mirror's own typed triple.
fn held_revision(view: &ProjectionView<'_>, dimension: Dimension, chunk: ChunkPos) -> Option<u64> {
    view.mirror()
        .world()
        .chunks()
        .get(&(dimension.get(), i64::from(chunk.x()), i64::from(chunk.z())))
        .copied()
}

/// The visibility class of one full terrain key; it always matches the key
/// tag, which the checked record constructor enforces again.
fn visibility_of(key: &TerrainKey) -> TerrainVisibility {
    match key {
        TerrainKey::Section(_) => TerrainVisibility::Near,
        TerrainKey::LodTile(_) => TerrainVisibility::Far,
    }
}

/// One ordered removal record: the full key names what leaves publication;
/// the material and light fields carry the neutral summary because a drop
/// has no content.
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

/// One upsert record: the complete prepared-resource reference beside the
/// full key and the identity the resource was built from.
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

/// The latest full key wins the upsert slot for each dimension and terrain identity.
fn push_upsert(near: &mut Vec<TerrainRecord>, far: &mut Vec<TerrainRecord>, record: TerrainRecord) {
    let target = match record.key() {
        TerrainKey::Section(_) => near,
        TerrainKey::LodTile(_) => far,
    };
    if let Some(slot) = target
        .iter_mut()
        .find(|held| held.dimension() == record.dimension() && held.key() == record.key())
    {
        *slot = record;
    } else {
        target.push(record);
    }
}

/// The transparent port probe: a `PreparationPort` adapter over the real
/// bounded queue that records the exact identity of every drained result
/// and whether the real arena delivered a geometry for it.
///
/// `LodSelection::dispatch_frame` drops every result it classifies as
/// stale, untracked or foreign — including any near-section result that
/// shares the port — after the real `poll_ready` already retained its
/// geometry. The probe is the only place those identities survive, which is
/// what lets the publication owner release the dropped geometries instead
/// of leaking them. Admission shares the remaining step allowance; errors
/// retain their actual native class while the queue owns all storage.
struct PortProbe<'a> {
    queue: &'a mut PreparationQueue,
    drained: Vec<(PreparedResourceKey, bool)>,
    remaining: u16,
    failure: Option<ClientError>,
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
        let ticket = self.queue.try_submit(job)?;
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
