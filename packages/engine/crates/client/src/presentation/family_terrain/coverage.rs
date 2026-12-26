use std::collections::{BTreeMap, HashMap, HashSet};

use engine::native::lod::LodCoverage;

use super::*;
use crate::preparation::{CutoutSource, TilePos};

pub(super) type EvictedShells = BTreeMap<TilePos, (PreparedResourceKey, [u16; 4])>;

#[derive(Default)]
struct Column {
    required: u32,
    ready: u32,
}

fn coverage<'a>(
    view: &ProjectionView<'_>,
    selection: &LodSelection,
    queue: &PreparationQueue,
    candidates: impl Iterator<Item = &'a PreparedResourceKey>,
) -> HashMap<TilePos, u16> {
    let dimension = selection.dimension();
    let mut sections = HashMap::<ChunkPos, Column>::new();
    let surfaces: BTreeMap<_, _> = queue.near_surfaces().collect();
    for key in candidates {
        let TerrainKey::Section(section) = key.key() else {
            continue;
        };
        if let Some(&required) = surfaces.get(key)
            && let Some(current) = held_section_revision(view, queue, dimension, *section)
            && (current == key.content_revision()
                || (queue.streaming_near()
                    && queue.has_in_flight(key.epoch(), dimension, *key.key(), current)))
        {
            let column = sections.entry(section.chunk()).or_default();
            column.required |= required;
            column.ready |= 1 << section.section();
        }
    }
    let mut covered = HashMap::new();
    for (chunk, column) in sections {
        if column.ready & column.required == column.required {
            let bit = chunk.z().rem_euclid(4) * 4 + chunk.x().rem_euclid(4);
            *covered.entry(lod::tile_from_chunk(chunk)).or_default() |= 1 << bit;
        }
    }
    covered
}

fn tile_coverage(masks: &HashMap<TilePos, u16>, tile: TilePos) -> LodCoverage {
    let Some(&covered) = masks.get(&tile) else {
        return LodCoverage::default();
    };
    LodCoverage::new(covered, neighbor_masks(masks, tile))
}

fn neighbor_masks(masks: &HashMap<TilePos, u16>, tile: TilePos) -> [u16; 4] {
    [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(dx, dz)| {
        let neighbor = TilePos::new(tile.x() + dx, tile.z() + dz);
        masks.get(&neighbor).copied().unwrap_or_default()
    })
}

fn exposed(masks: &HashMap<TilePos, u16>, tile: TilePos, edges: [u16; 4]) -> bool {
    match masks.get(&tile) {
        None => false,
        Some(&u16::MAX) => neighbor_masks(masks, tile)
            .into_iter()
            .zip(edges)
            .any(|(covered, edge)| covered & edge != edge),
        Some(_) => true,
    }
}

fn keep_shell(
    view: &ProjectionView<'_>,
    selection: &LodSelection,
    queue: &PreparationQueue,
    key: PreparedResourceKey,
    tile: TilePos,
    mask: LodCoverage,
) -> bool {
    if selection.tracks(tile) {
        return true;
    }
    if !selection.inside_near_square(tile) {
        return false;
    }
    if mask.covered() == u16::MAX {
        return queue.needs_boundary_shell(key, mask);
    }
    mask.covered() != 0
        || (0..16).any(|i| {
            let chunk = ChunkPos::new(tile.x() * 4 + i % 4, tile.z() * 4 + i / 4);
            held_revision(view, selection.dimension(), chunk).is_some()
        })
}

impl TerrainPublisher {
    pub(super) fn replace_blocked_shell(
        &mut self,
        view: &ProjectionView<'_>,
        selection: &mut LodSelection,
        queue: &mut PreparationQueue,
        params: &Arc<WorldgenParams>,
    ) -> Result<bool, ClientError> {
        for &source in &self.published {
            let TerrainKey::Section(section) = source.key() else {
                continue;
            };
            let tile = lod::tile_from_chunk(section.chunk());
            if source.epoch() == view.frame_epoch()
                && source.dimension() == selection.dimension()
                && held_revision(view, source.dimension(), section.chunk()).is_none()
                && selection.waiting_for_shell(tile)
            {
                let key = selection
                    .replace_waiting(tile, params, |job| queue.replace_near(source, job))?;
                self.retry.push((key, far_shell_summary()));
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn current_evictions(&self, selection: &LodSelection) -> EvictedShells {
        let mut evicted = self.evicted.clone();
        evicted.retain(|&tile, (key, _)| {
            selection.inside_near_square(tile)
                && key.epoch() == selection.epoch()
                && key.dimension() == selection.dimension()
                && key.generation() == selection.generation()
        });
        evicted
    }

    pub(super) fn exposed_boundaries(
        &self,
        view: &ProjectionView<'_>,
        selection: &LodSelection,
        queue: &PreparationQueue,
        evicted: &EvictedShells,
    ) -> Vec<TilePos> {
        let candidates = self
            .published
            .iter()
            .chain(self.retry.iter().map(|(key, _)| key));
        let masks = coverage(view, selection, queue, candidates);
        let mut requests = Vec::new();
        for (&tile, (_, edges)) in evicted {
            if exposed(&masks, tile, *edges)
                && !self
                    .retry
                    .iter()
                    .any(|(key, _)| *key.key() == TerrainKey::LodTile(tile))
            {
                requests.push(tile);
            }
        }
        requests
    }

    pub(super) fn stage_replacements(
        &mut self,
        view: &ProjectionView<'_>,
        selection: &mut LodSelection,
        queue: &mut PreparationQueue,
        evicted: &mut EvictedShells,
    ) -> Result<(Vec<PreparedResourceKey>, Vec<PreparedResourceKey>), ClientError> {
        let mut incoming: HashSet<_> = self.retry.iter().map(|(key, _)| *key.key()).collect();
        let mut kept = Vec::new();
        let mut retire = Vec::new();
        let mut shells = Vec::new();
        for &key in &self.published {
            if key.epoch() != view.frame_epoch() || key.dimension() != selection.dimension() {
                retire.push(key);
                continue;
            }
            match *key.key() {
                TerrainKey::Section(_) if incoming.contains(key.key()) => retire.push(key),
                TerrainKey::Section(section) => {
                    let chunk = section.chunk();
                    let revision = held_section_revision(view, queue, key.dimension(), section);
                    let tile = lod::tile_from_chunk(chunk);
                    let waiting = revision.is_none() && selection.waiting_for_shell(tile);
                    let replacing = queue.streaming_near()
                        && revision.is_some_and(|current| {
                            current != key.content_revision()
                                && queue.has_in_flight(
                                    key.epoch(),
                                    key.dimension(),
                                    *key.key(),
                                    current,
                                )
                        });
                    if revision == Some(key.content_revision()) || waiting || replacing {
                        kept.push(key);
                    } else {
                        retire.push(key);
                    }
                }
                TerrainKey::LodTile(tile)
                    if selection.config().enabled()
                        && key.generation() == selection.generation() =>
                {
                    shells.push((key, tile));
                }
                TerrainKey::LodTile(_) => retire.push(key),
            }
        }
        if !selection.config().enabled() {
            return Ok((kept, retire));
        }
        let candidates = kept.iter().chain(self.retry.iter().map(|(key, _)| key));
        let masks = coverage(view, selection, queue, candidates);
        evicted.retain(|tile, _| masks.contains_key(tile));
        let previous: BTreeMap<_, _> = queue.cutouts().collect();
        let mut index = 0;
        while index < self.retry.len() {
            let (key, _) = self.retry[index];
            if let TerrainKey::LodTile(tile) = *key.key() {
                let mask = tile_coverage(&masks, tile);
                let changed = previous.get(&key).copied().unwrap_or_default() != mask;
                let reverted = changed
                    && queue.replacement_source(&key).is_some_and(|source| {
                        source.key() == key.key()
                            && previous.get(&source).copied().unwrap_or_default() == mask
                    });
                let hidden = evicted
                    .get(&tile)
                    .is_some_and(|(_, edges)| !exposed(&masks, tile, *edges));
                if reverted || hidden || !keep_shell(view, selection, queue, key, tile, mask) {
                    incoming.remove(key.key());
                    queue.forget(&key)?;
                    self.retry.remove(index);
                    continue;
                }
                evicted.remove(&tile);
                if changed {
                    let next = selection.cutout_key(tile)?;
                    queue.stage_cutout(key, next, mask, CutoutSource::Candidate)?;
                    self.retry[index].0 = next;
                }
            }
            index += 1;
        }
        for (key, tile) in shells {
            let mask = tile_coverage(&masks, tile);
            if incoming.contains(key.key()) {
                retire.push(key);
            } else if !keep_shell(view, selection, queue, key, tile, mask) {
                if selection.inside_near_square(tile) && mask.covered() == u16::MAX {
                    let edges = queue.boundary_edges(key);
                    if edges != [0; 4] {
                        evicted.insert(tile, (key, edges));
                    }
                }
                retire.push(key);
            } else if previous.get(&key).copied().unwrap_or_default() == mask {
                kept.push(key);
            } else {
                let next = selection.cutout_key(tile)?;
                queue.stage_cutout(key, next, mask, CutoutSource::Published)?;
                self.retry.push((next, far_shell_summary()));
                retire.push(key);
            }
        }
        Ok((kept, retire))
    }
}
