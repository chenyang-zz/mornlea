use std::collections::{BTreeMap, HashMap, HashSet};

use super::*;
use crate::preparation::TilePos;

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
            && held_revision(view, dimension, section.chunk()) == Some(key.content_revision())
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

fn keep_shell(
    view: &ProjectionView<'_>,
    selection: &LodSelection,
    tile: TilePos,
    covered: u16,
) -> bool {
    if selection.tracks(tile) {
        return true;
    }
    selection.inside_near_square(tile)
        && covered != u16::MAX
        && (covered != 0
            || (0..16).any(|i| {
                let chunk = ChunkPos::new(tile.x() * 4 + i % 4, tile.z() * 4 + i / 4);
                held_revision(view, selection.dimension(), chunk).is_some()
            }))
}

impl TerrainPublisher {
    /// Resolve both directions against this proposal, not the previous
    /// frame. A completed mesh elsewhere cannot end a wait for this tile.
    pub(super) fn stage_replacements(
        &mut self,
        view: &ProjectionView<'_>,
        selection: &mut LodSelection,
        queue: &mut PreparationQueue,
    ) -> Result<(Vec<PreparedResourceKey>, Vec<PreparedResourceKey>), ClientError> {
        let incoming: HashSet<_> = self.retry.iter().map(|(key, _)| *key.key()).collect();
        let mut kept = Vec::new();
        let mut retire = Vec::new();
        let mut shells = Vec::new();
        for &key in &self.published {
            if key.epoch() != view.frame_epoch()
                || key.dimension() != selection.dimension()
                || incoming.contains(key.key())
            {
                retire.push(key);
                continue;
            }
            match *key.key() {
                TerrainKey::Section(section) => {
                    let chunk = section.chunk();
                    let revision = held_revision(view, key.dimension(), chunk);
                    let tile = lod::tile_from_chunk(chunk);
                    let waiting = revision.is_none() && selection.waiting_for_shell(tile);
                    if revision == Some(key.content_revision()) || waiting {
                        kept.push(key);
                    } else {
                        retire.push(key);
                    }
                }
                TerrainKey::LodTile(tile) if key.generation() == selection.generation() => {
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
        let previous: BTreeMap<_, _> = queue.cutouts().collect();
        let mut index = 0;
        while index < self.retry.len() {
            let (key, _) = self.retry[index];
            if let TerrainKey::LodTile(tile) = *key.key() {
                let mask = masks.get(&tile).copied().unwrap_or_default();
                if !keep_shell(view, selection, tile, mask) {
                    queue.forget(&key)?;
                    self.retry.remove(index);
                    continue;
                }
                if previous.get(&key).copied().unwrap_or_default() != mask {
                    let next = selection.cutout_key(tile)?;
                    queue.stage_cutout(key, next, mask, false)?;
                    self.retry[index].0 = next;
                }
            }
            index += 1;
        }
        for (key, tile) in shells {
            let mask = masks.get(&tile).copied().unwrap_or_default();
            if !keep_shell(view, selection, tile, mask) {
                retire.push(key);
            } else if previous.get(&key).copied().unwrap_or_default() == mask {
                kept.push(key);
            } else {
                let next = selection.cutout_key(tile)?;
                queue.stage_cutout(key, next, mask, true)?;
                self.retry.push((next, far_shell_summary()));
                retire.push(key);
            }
        }
        Ok((kept, retire))
    }
}
