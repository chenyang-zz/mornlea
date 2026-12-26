//! Bounded near admission from the one immutable confirmed world owner.

use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Included};
use std::sync::Arc;

use domain::{BLOCKS_PER_SECTION, BlockPos, ChunkPos, Dimension};
use engine::native::contracts::MeshRegistry;

use super::{
    LightSummary, PreparationJob, PreparationPayload, PreparationQueue, PreparedResourceKey,
    SectionKey, TerrainKey,
};
use crate::contracts::{ClientError, ClientLimits, ClientWorkBudget, SessionEpoch};
use crate::presentation::TerrainMaterial;
use crate::presentation::family_terrain::TerrainPublisher;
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

fn touches(section: SectionKey, target: BlockPos) -> bool {
    let adjacent = |coordinate: i32, index: i32| {
        (-1..=16).contains(&(i64::from(coordinate) - i64::from(index) * 16))
    };
    adjacent(target.x(), section.chunk().x())
        && adjacent(target.z(), section.chunk().z())
        && adjacent(target.y() - protocol::MIN_Y, i32::from(section.section()))
}

pub(crate) struct NearScheduler {
    epoch: SessionEpoch,
    limits: ClientLimits,
    admitted: BTreeMap<SectionKey, Admission>,
    cursor: Option<(i32, i32, u8)>,
    next_job_id: u64,
}

impl NearScheduler {
    pub(crate) fn new(epoch: SessionEpoch, limits: ClientLimits) -> Self {
        Self {
            epoch,
            limits,
            admitted: BTreeMap::new(),
            cursor: None,
            next_job_id: 1,
        }
    }

    pub(crate) fn dispatch(
        &mut self,
        world: &WorldConfirmed,
        dimension: Dimension,
        predicted_break: Option<BlockPos>,
        registry: &Arc<MeshRegistry>,
        publisher: &mut TerrainPublisher,
        queue: &mut PreparationQueue,
        budget: ClientWorkBudget,
    ) -> Result<usize, ClientError> {
        let allowance = usize::from(budget.meshes());
        if allowance == 0 && !queue.streaming_near() {
            return Ok(0);
        }
        let target = predicted_break.filter(|&pos| {
            world
                .block_at(dimension, pos)
                .is_some_and(|block| block != registry.air())
        });
        let mut edits = self.changed_sections(world, dimension, queue, target)?;
        let streaming = queue.streaming_near();
        let mut batch = publisher.near_admissions(queue);
        let mut stamps_cache = None;
        let mut admitted = 0;
        let mut first = None;
        for _ in 0..24 * allowance {
            let (section, from_cursor) = if let Some(edit) = edits.pop() {
                (edit, false)
            } else {
                let Some(section) = self.candidate(world, dimension)? else {
                    break;
                };
                if first == Some(section) {
                    break;
                }
                first.get_or_insert(section);
                (section, true)
            };
            let chunk = section.chunk();
            let stamps =
                match cached_stamps(&mut stamps_cache, world, dimension, section, streaming) {
                    Ok(stamps) => stamps,
                    Err(ClientError::InvalidInput) if !has_center(world, dimension, chunk)? => {
                        if from_cursor {
                            self.cursor = Some((chunk.x(), chunk.z(), 24));
                        }
                        continue;
                    }
                    Err(error) => return Err(error),
                };
            // The publisher removes any older center revision on its own.
            // Predicted mining in a non-air section still builds an empty
            // replacement if it removes the last visible block.
            if streaming && world.single_air(dimension, section, registry.air()) {
                if from_cursor {
                    self.advance(section);
                }
                continue;
            }
            let previous = self.admitted.get(&section);
            let predicted_break = target.filter(|&pos| touches(section, pos));
            if previous.is_some_and(|held| {
                held.stamps == stamps && held.predicted_break == predicted_break
            }) {
                if from_cursor {
                    self.advance(section);
                }
                continue;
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
                break;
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
            let (payload, summary) =
                world.mesh_view(dimension, section, predicted_break, registry)?;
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
                    admitted += 1;
                    if from_cursor {
                        self.advance(section);
                    }
                    if admitted == allowance {
                        break;
                    }
                }
                Err(rejected) if rejected.error() == ClientError::Capacity => break,
                Err(rejected) => return Err(rejected.error()),
            }
        }
        Ok(admitted)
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
        // One ordered lookup per admission replaces a full arena scan. The
        // queue may cancel work while these copied identities are inspected.
        let mut owned: Vec<_> = queue.owned_keys().copied().collect();
        owned.sort_unstable();
        let mut stamps_cache = None;
        self.admitted.retain(|&section, held| {
            if owned.binary_search(&held.key).is_err() {
                return false;
            }
            let stamps = cached_stamps(&mut stamps_cache, world, dimension, section, streaming);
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
                edits.push(section);
            }
            // A neighbor or confirmed block edit can invalidate this section
            // immediately. Retire obsolete work and queue the rebuild ahead of
            // the round-robin scan so the published mesh stays live until swap.
            let stamps_changed = stamps != Ok(held.stamps);
            if streaming && (prediction_changed || stamps_changed) {
                if !prediction_changed {
                    edits.push(section);
                }
                queue.cancel_pending(&held.key);
                return false;
            }
            true
        });
        if let Some(pos) = focus {
            let center = SectionKey::try_new(
                ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
                ((pos.y() - protocol::MIN_Y) >> 4) as u8,
            )?;
            if target.is_some() && !self.admitted.contains_key(&center) {
                edits.push(center);
            } else if let Some(index) = edits.iter().position(|&section| section == center) {
                let last = edits.len() - 1;
                edits.swap(index, last);
            }
        }
        Ok(edits)
    }

    fn advance(&mut self, section: SectionKey) {
        self.cursor = Some((
            section.chunk().x(),
            section.chunk().z(),
            section.section() + 1,
        ));
    }

    fn candidate(
        &self,
        world: &WorldConfirmed,
        dimension: Dimension,
    ) -> Result<Option<SectionKey>, ClientError> {
        let upper = Included((dimension.get(), i64::MAX, i64::MAX));
        let lower = self.cursor.map_or(
            Included((dimension.get(), i64::MIN, i64::MIN)),
            |(x, z, si)| {
                let key = (dimension.get(), i64::from(x), i64::from(z));
                if si == 24 {
                    Excluded(key)
                } else {
                    Included(key)
                }
            },
        );
        let candidate = world.chunks().range((lower, upper)).next().or_else(|| {
            world
                .chunks()
                .range((Included((dimension.get(), i64::MIN, i64::MIN)), upper))
                .next()
        });
        let Some((&(_, x, z), _)) = candidate else {
            return Ok(None);
        };
        let x = i32::try_from(x).map_err(|_| ClientError::InvalidInput)?;
        let z = i32::try_from(z).map_err(|_| ClientError::InvalidInput)?;
        let si = self
            .cursor
            .filter(|(cx, cz, si)| *cx == x && *cz == z && *si < 24)
            .map_or(0, |(_, _, si)| si);
        SectionKey::try_new(ChunkPos::new(x, z), si).map(Some)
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
    streaming: bool,
) -> Result<[Option<u64>; 9], ClientError> {
    let chunk = section.chunk();
    if last.as_ref().is_none_or(|(previous, _)| *previous != chunk) {
        *last = Some((chunk, world.mesh_neighborhood(dimension, chunk)?));
    }
    let (_, neighborhood) = last.as_ref().expect("loaded neighborhood");
    Ok(neighborhood.stamps(streaming.then_some(section.section())))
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
