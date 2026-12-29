use std::collections::BTreeMap;
use std::ops::Bound::Included;
use std::sync::Arc;

use domain::{BLOCKS_PER_SECTION, BlockPos, ChunkPos, Dimension};
use engine::native::contracts::MeshRegistry;

use super::{
    LightSummary, PreparationJob, PreparationPayload, PreparationQueue, PreparedResourceKey,
    SectionKey, TerrainKey,
};
use crate::contracts::{ClientError, ClientLimits, ClientWorkBudget, SessionEpoch};
use crate::presentation::TerrainMaterial;
use crate::presentation::family_terrain::{NearAdmissions, TerrainPublisher};
use crate::session::{MeshNeighborhood, WorldConfirmed};

const PAYLOAD_BYTES: usize = 110592 * 2 + 9 + 9 * 256 * 2 + 4 + 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SectionSummary {
    pub(crate) material: TerrainMaterial,
    pub(crate) light: LightSummary,
}

impl SectionSummary {
    pub(crate) const EMPTY: Self = Self {
        material: TerrainMaterial::Opaque,
        light: LightSummary { sky: 0, block: 0 },
    };

    pub(crate) fn from_block(id: u16, registry: &MeshRegistry) -> Self {
        if id == registry.air() {
            return Self {
                light: LightSummary { sky: 15, block: 0 },
                ..Self::EMPTY
            };
        }
        let Some(entry) = registry.entry(id) else {
            return Self::EMPTY;
        };
        let material = if entry.fluid_height > 0 {
            TerrainMaterial::Water
        } else if !entry.opaque {
            TerrainMaterial::Cutout
        } else {
            TerrainMaterial::Opaque
        };
        Self {
            material,
            light: LightSummary::try_new(0, entry.emission).expect("checked registry emission"),
        }
    }

    pub(crate) fn from_sections(blocks: &[u16], registry: &MeshRegistry) -> Self {
        let mut summary = Self::EMPTY;
        let mut seen = [0u64; 65_536 / 64];
        for section in blocks.chunks_exact(BLOCKS_PER_SECTION) {
            let repeated = [section[0]; 16];
            if section.chunks_exact(16).all(|lane| lane == repeated) {
                summary.merge(Self::from_block(section[0], registry));
                continue;
            }
            for &id in section {
                let word = &mut seen[usize::from(id) / 64];
                let bit = 1u64 << (id % 64);
                if *word & bit == 0 {
                    *word |= bit;
                    summary.merge(Self::from_block(id, registry));
                }
            }
        }
        summary
    }

    pub(crate) fn merge(&mut self, other: Self) {
        if other.material == TerrainMaterial::Water || self.material == TerrainMaterial::Opaque {
            self.material = other.material;
        }
        self.light.sky = self.light.sky.max(other.light.sky);
        self.light.block = self.light.block.max(other.light.block);
    }
}

struct Admission {
    key: PreparedResourceKey,
    stamps: [Option<u64>; 9],
    predicted_break: Option<BlockPos>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AdmitOutcome {
    Admitted,
    Skipped,
    MissingCenter,
    Capacity,
}

fn touches(section: SectionKey, target: BlockPos) -> bool {
    let adjacent = |coordinate: i32, index: i32| {
        (-1..=16).contains(&(i64::from(coordinate) - i64::from(index) * 16))
    };
    adjacent(target.x(), section.chunk().x())
        && adjacent(target.z(), section.chunk().z())
        && adjacent(target.y() - protocol::MIN_Y, i32::from(section.section()))
}

fn chunk_distance_sq(chunk: ChunkPos, center: ChunkPos) -> u128 {
    let dx = (i128::from(chunk.x()) - i128::from(center.x())).unsigned_abs();
    let dz = (i128::from(chunk.z()) - i128::from(center.z())).unsigned_abs();
    dx * dx + dz * dz
}

fn ordered_chunks(
    world: &WorldConfirmed,
    dimension: Dimension,
    center: ChunkPos,
) -> Result<Vec<ChunkPos>, ClientError> {
    let lower = Included((dimension.get(), i64::MIN, i64::MIN));
    let upper = Included((dimension.get(), i64::MAX, i64::MAX));
    let mut chunks = Vec::new();
    for (&(_, x, z), _) in world.chunks().range((lower, upper)) {
        let x = i32::try_from(x).map_err(|_| ClientError::InvalidInput)?;
        let z = i32::try_from(z).map_err(|_| ClientError::InvalidInput)?;
        chunks.push(ChunkPos::new(x, z));
    }
    chunks.sort_unstable_by_key(|&chunk| (chunk_distance_sq(chunk, center), chunk.x(), chunk.z()));
    Ok(chunks)
}

fn surface_sections_desc(mask: u32) -> std::iter::Take<std::array::IntoIter<u8, 24>> {
    let mut order = [0u8; 24];
    let mut len = 0usize;
    for si in (0..SectionKey::SECTIONS_PER_CHUNK).rev() {
        if mask & (1u32 << si) != 0 {
            order[len] = si;
            len += 1;
        }
    }
    order.into_iter().take(len)
}

fn remaining_sections(mask: u32) -> std::iter::Take<std::array::IntoIter<u8, 24>> {
    let mut order = [0u8; 24];
    let mut len = 0usize;
    if mask == 0 {
        for si in 0..SectionKey::SECTIONS_PER_CHUNK {
            order[len] = si;
            len += 1;
        }
    } else {
        let max_surface = (31 - mask.leading_zeros()) as u8;
        for si in (0..max_surface).rev() {
            if mask & (1u32 << si) == 0 {
                order[len] = si;
                len += 1;
            }
        }
        for si in (max_surface + 1)..SectionKey::SECTIONS_PER_CHUNK {
            order[len] = si;
            len += 1;
        }
    }
    order.into_iter().take(len)
}

pub(crate) struct NearScheduler {
    epoch: SessionEpoch,
    limits: ClientLimits,
    admitted: BTreeMap<SectionKey, Admission>,
    next_job_id: u64,
}

pub(crate) struct NearDispatch<'a> {
    pub(crate) world: &'a WorldConfirmed,
    pub(crate) dimension: Dimension,
    pub(crate) center: ChunkPos,
    pub(crate) predicted_break: Option<BlockPos>,
    pub(crate) registry: &'a Arc<MeshRegistry>,
    pub(crate) budget: ClientWorkBudget,
}

impl NearScheduler {
    pub(crate) fn new(epoch: SessionEpoch, limits: ClientLimits) -> Self {
        Self {
            epoch,
            limits,
            admitted: BTreeMap::new(),
            next_job_id: 1,
        }
    }

    pub(crate) fn dispatch(
        &mut self,
        request: NearDispatch<'_>,
        publisher: &mut TerrainPublisher,
        queue: &mut PreparationQueue,
    ) -> Result<usize, ClientError> {
        let allowance = usize::from(request.budget.meshes());
        if allowance == 0 && !queue.streaming_near() {
            return Ok(0);
        }
        let target = request.predicted_break.filter(|&pos| {
            request
                .world
                .block_at(request.dimension, pos)
                .is_some_and(|block| block != request.registry.air())
        });
        let mut edits = self.changed_sections(request.world, request.dimension, queue, target)?;
        if allowance == 0 {
            return Ok(0);
        }
        let streaming = queue.streaming_near();
        let mut batch = publisher.near_admissions(queue);
        let mut stamps_cache = None;
        let mut admitted = 0;

        while let Some(section) = edits.pop() {
            match self.try_admit_section(
                section,
                &request,
                target,
                streaming,
                &mut stamps_cache,
                &mut batch,
            )? {
                AdmitOutcome::Admitted => {
                    admitted += 1;
                    if admitted == allowance {
                        return Ok(admitted);
                    }
                }
                AdmitOutcome::Skipped | AdmitOutcome::MissingCenter => {}
                AdmitOutcome::Capacity => return Ok(admitted),
            }
        }

        let chunks = ordered_chunks(request.world, request.dimension, request.center)?;
        for surface_pass in [true, false] {
            for &chunk in &chunks {
                let mask = request.world.surface_sections(request.dimension, chunk);
                if surface_pass && mask == 0 {
                    continue;
                }
                let sections = if surface_pass {
                    surface_sections_desc(mask)
                } else {
                    remaining_sections(mask)
                };
                for si in sections {
                    let section = SectionKey::try_new(chunk, si)?;
                    match self.try_admit_section(
                        section,
                        &request,
                        target,
                        streaming,
                        &mut stamps_cache,
                        &mut batch,
                    )? {
                        AdmitOutcome::Admitted => {
                            admitted += 1;
                            if admitted == allowance {
                                return Ok(admitted);
                            }
                        }
                        AdmitOutcome::Skipped => {}
                        AdmitOutcome::MissingCenter => break,
                        AdmitOutcome::Capacity => return Ok(admitted),
                    }
                }
            }
        }
        Ok(admitted)
    }

    fn try_admit_section<'a>(
        &mut self,
        section: SectionKey,
        request: &NearDispatch<'a>,
        target: Option<BlockPos>,
        streaming: bool,
        stamps_cache: &mut Option<(ChunkPos, MeshNeighborhood<'a>)>,
        batch: &mut NearAdmissions<'_>,
    ) -> Result<AdmitOutcome, ClientError> {
        let world = request.world;
        let dimension = request.dimension;
        let registry = request.registry;
        let chunk = section.chunk();
        let stamps = match cached_stamps(stamps_cache, world, dimension, section) {
            Ok(stamps) => stamps,
            Err(ClientError::InvalidInput) if !has_center(world, dimension, chunk)? => {
                return Ok(AdmitOutcome::MissingCenter);
            }
            Err(error) => return Err(error),
        };
        if streaming && world.single_air(dimension, section, registry.air()) {
            return Ok(AdmitOutcome::Skipped);
        }
        let previous = self.admitted.get(&section);
        let predicted_break = target.filter(|&pos| touches(section, pos));
        if previous
            .is_some_and(|held| held.stamps == stamps && held.predicted_break == predicted_break)
        {
            return Ok(AdmitOutcome::Skipped);
        }
        if streaming
            && predicted_break.is_none()
            && previous.is_none()
            && !batch.is_published_section(dimension, section)
            && world.enclosed_uniform_solid(dimension, section, registry)
        {
            return Ok(AdmitOutcome::Skipped);
        }
        if PAYLOAD_BYTES > self.limits.preparation_bytes() {
            return Err(ClientError::Capacity);
        }
        if previous.is_none() && self.admitted.len() >= self.limits.preparation_results()
            || self
                .limits
                .preparation_bytes()
                .saturating_sub(batch.charge())
                < PAYLOAD_BYTES
        {
            return Ok(AdmitOutcome::Capacity);
        }
        let next = self
            .next_job_id
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        let key = PreparedResourceKey::try_new(
            self.epoch,
            dimension,
            TerrainKey::Section(section),
            self.next_job_id,
            stamps[4].ok_or(ClientError::InvalidInput)?,
            self.next_job_id,
        )?;
        let (payload, summary) = world.mesh_view(dimension, section, predicted_break, registry)?;
        let job = PreparationJob::try_new(key, PreparationPayload::Near(payload))?;
        match batch.submit_with_summary(job, Some(summary)) {
            Ok(_) => {
                self.admitted.insert(
                    section,
                    Admission {
                        key,
                        stamps,
                        predicted_break,
                    },
                );
                self.next_job_id = next;
                Ok(AdmitOutcome::Admitted)
            }
            Err(rejected) if rejected.error() == ClientError::Capacity => {
                Ok(AdmitOutcome::Capacity)
            }
            Err(rejected) => Err(rejected.error()),
        }
    }

    fn changed_sections(
        &mut self,
        world: &WorldConfirmed,
        dimension: Dimension,
        queue: &mut PreparationQueue,
        target: Option<BlockPos>,
    ) -> Result<Vec<SectionKey>, ClientError> {
        let mut edits = Vec::new();
        let mut focus = target;
        let streaming = queue.streaming_near();
        let mut owned: Vec<_> = queue.owned_keys().copied().collect();
        owned.sort_unstable();
        let mut stamps_cache = None;
        self.admitted.retain(|&section, held| {
            if owned.binary_search(&held.key).is_err() {
                return false;
            }
            let stamps = cached_stamps(&mut stamps_cache, world, dimension, section);
            if held.key.dimension() != dimension || stamps.is_err() {
                if streaming {
                    queue.cancel_pending(&held.key);
                }
                return false;
            }
            let prediction_changed =
                held.predicted_break != target.filter(|&pos| touches(section, pos));
            if prediction_changed {
                focus = focus.or(held.predicted_break);
            }
            let invalidated = streaming && (prediction_changed || stamps != Ok(held.stamps));
            if prediction_changed || invalidated {
                edits.push(section);
            }
            if invalidated {
                queue.cancel_pending(&held.key);
                return false;
            }
            true
        });
        if let Some(pos) = focus {
            let cx = pos.x() >> 4;
            let cz = pos.z() >> 4;
            let sy = (pos.y() - protocol::MIN_Y) >> 4;
            if target.is_some() {
                let lx = pos.x().rem_euclid(16);
                let ly = (pos.y() - protocol::MIN_Y).rem_euclid(16);
                let lz = pos.z().rem_euclid(16);
                for (border, dx, dy, dz) in [
                    (lx == 0, -1, 0, 0),
                    (lx == 15, 1, 0, 0),
                    (ly == 0, 0, -1, 0),
                    (ly == 15, 0, 1, 0),
                    (lz == 0, 0, 0, -1),
                    (lz == 15, 0, 0, 1),
                ] {
                    if !border {
                        continue;
                    }
                    let (Some(nx), Some(nz), Some(nsy)) = (
                        cx.checked_add(dx),
                        cz.checked_add(dz),
                        u8::try_from(sy + dy)
                            .ok()
                            .filter(|&s| s < SectionKey::SECTIONS_PER_CHUNK),
                    ) else {
                        continue;
                    };
                    if !world.chunks().contains_key(&(
                        dimension.get(),
                        i64::from(nx),
                        i64::from(nz),
                    )) {
                        continue;
                    }
                    let neighbor = SectionKey::try_new(ChunkPos::new(nx, nz), nsy)?;
                    if !self.admitted.contains_key(&neighbor) && !edits.contains(&neighbor) {
                        edits.push(neighbor);
                    }
                }
            }
            let center = SectionKey::try_new(ChunkPos::new(cx, cz), sy as u8)?;
            if target.is_some() && !self.admitted.contains_key(&center) {
                edits.push(center);
            } else if let Some(index) = edits.iter().position(|&section| section == center) {
                let last = edits.len() - 1;
                edits.swap(index, last);
            }
        }
        Ok(edits)
    }

    #[cfg(test)]
    fn metadata_count(&self) -> usize {
        self.admitted.len()
    }
}

fn cached_stamps<'a>(
    last: &mut Option<(ChunkPos, MeshNeighborhood<'a>)>,
    world: &'a WorldConfirmed,
    dimension: Dimension,
    section: SectionKey,
) -> Result<[Option<u64>; 9], ClientError> {
    let chunk = section.chunk();
    if last.as_ref().is_none_or(|(previous, _)| *previous != chunk) {
        *last = Some((chunk, world.mesh_neighborhood(dimension, chunk)?));
    }
    let (_, neighborhood) = last.as_ref().expect("loaded neighborhood");
    Ok(neighborhood.stamps(Some(section.section())))
}

fn has_center(
    world: &WorldConfirmed,
    dimension: Dimension,
    chunk: ChunkPos,
) -> Result<bool, ClientError> {
    let x = i32::try_from(i64::from(chunk.x()) * 16).map_err(|_| ClientError::InvalidInput)?;
    let z = i32::try_from(i64::from(chunk.z()) * 16).map_err(|_| ClientError::InvalidInput)?;
    Ok(world
        .block_at(dimension, domain::BlockPos::new(x, protocol::MIN_Y, z))
        .is_some())
}

#[cfg(test)]
#[path = "near_tests.rs"]
mod tests;
