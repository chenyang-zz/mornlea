use std::collections::{BTreeMap, BTreeSet};

use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use ::client::{PreparedResourceKey, TerrainKey, TerrainVisibility, TilePos};
use domain::Dimension;

use crate::terrain_resources::FarTileId;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct FarTileKey {
    pub(crate) dimension: Dimension,
    pub(crate) tile: TilePos,
}

impl FarTileKey {
    pub(crate) fn to_id(self) -> FarTileId {
        FarTileId {
            dimension: u32::from(self.dimension.get()),
            x: self.tile.x(),
            z: self.tile.z(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FarTileVersion {
    pub(crate) generation: u64,
    pub(crate) content_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PendingFarUpsert {
    pub(crate) key: FarTileKey,
    pub(crate) version: FarTileVersion,
    pub(crate) resource: PreparedResourceKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FarTerrainAction {
    Remove(FarTileKey),
    Upsert(PendingFarUpsert),
}

pub(crate) fn extract_far_actions(frame: &PresentationFrame) -> Vec<FarTerrainAction> {
    let mut actions = Vec::new();
    let epoch = frame.session_epoch();
    for family in frame.families() {
        let FamilyRecords::Terrain(records) = family.records() else {
            continue;
        };
        for record in records {
            let TerrainKey::LodTile(tile) = *record.key() else {
                continue;
            };
            if *record.visibility() != TerrainVisibility::Far {
                continue;
            }
            let key = FarTileKey {
                dimension: record.dimension(),
                tile,
            };
            match (record.header().operation(), record.resource()) {
                (FamilyOperation::Remove, _) => {
                    actions.push(FarTerrainAction::Remove(key));
                }
                (FamilyOperation::Upsert, Some(resource))
                    if resource.epoch() == epoch
                        && resource.dimension() == record.dimension()
                        && *resource.key() == *record.key()
                        && resource.generation() == record.generation()
                        && resource.content_revision() == record.content_revision() =>
                {
                    actions.push(FarTerrainAction::Upsert(PendingFarUpsert {
                        key,
                        version: FarTileVersion {
                            generation: record.generation(),
                            content_revision: record.content_revision(),
                        },
                        resource: *resource,
                    }));
                }
                _ => {}
            }
        }
    }
    actions
}

#[derive(Default)]
pub(crate) struct FarTileBookkeeping {
    active_dimension: Option<Dimension>,
    versions: BTreeMap<FarTileKey, FarTileVersion>,
    pending: BTreeMap<FarTileKey, PendingFarUpsert>,
    deferred_removes: BTreeSet<FarTileKey>,
}

impl FarTileBookkeeping {
    pub(crate) fn clear(&mut self) -> Vec<FarTileKey> {
        self.active_dimension = None;
        self.pending.clear();
        self.deferred_removes.clear();
        std::mem::take(&mut self.versions).into_keys().collect()
    }

    #[cfg(test)]
    pub(crate) fn active_len(&self) -> usize {
        self.versions.len()
    }

    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    #[cfg(test)]
    pub(crate) fn deferred_remove_len(&self) -> usize {
        self.deferred_removes.len()
    }

    #[cfg(test)]
    pub(crate) fn apply_action(&mut self, action: FarTerrainAction) -> Vec<FarTileKey> {
        self.apply_actions([action], false)
    }

    pub(crate) fn apply_actions(
        &mut self,
        actions: impl IntoIterator<Item = FarTerrainAction>,
        defer_cutouts: bool,
    ) -> Vec<FarTileKey> {
        let mut coalesced = BTreeMap::new();
        for action in actions {
            let key = match action {
                FarTerrainAction::Remove(key) => key,
                FarTerrainAction::Upsert(upsert) => upsert.key,
            };
            coalesced.insert(key, action);
        }

        let mut evicted = Vec::new();
        let next_dim = coalesced.values().find_map(|action| match action {
            FarTerrainAction::Upsert(upsert) => Some(upsert.key.dimension),
            FarTerrainAction::Remove(_) => None,
        });
        if let Some(dim) = next_dim
            && self.active_dimension.is_some_and(|active| active != dim)
        {
            evicted.extend(self.clear());
        }

        for (_, action) in coalesced {
            match action {
                FarTerrainAction::Remove(key) => {
                    self.pending.remove(&key);
                    if self.versions.contains_key(&key) {
                        if defer_cutouts {
                            self.deferred_removes.insert(key);
                        } else {
                            self.deferred_removes.remove(&key);
                            self.versions.remove(&key);
                            evicted.push(key);
                        }
                    }
                }
                FarTerrainAction::Upsert(upsert) => {
                    self.active_dimension = Some(upsert.key.dimension);
                    self.deferred_removes.remove(&upsert.key);
                    if self.versions.get(&upsert.key) == Some(&upsert.version) {
                        self.pending.remove(&upsert.key);
                    } else {
                        self.pending.insert(upsert.key, upsert);
                    }
                }
            }
        }

        if !defer_cutouts && !self.deferred_removes.is_empty() {
            for key in std::mem::take(&mut self.deferred_removes) {
                if self.versions.remove(&key).is_some() {
                    evicted.push(key);
                }
            }
        }
        evicted
    }

    #[cfg(test)]
    pub(crate) fn drain_pending(&mut self) -> Vec<PendingFarUpsert> {
        self.take_ready_pending(false, None)
    }

    pub(crate) fn take_ready_pending(
        &mut self,
        defer_cutouts: bool,
        limit: Option<usize>,
    ) -> Vec<PendingFarUpsert> {
        let max_items = limit.unwrap_or(usize::MAX);
        if max_items == 0 || self.pending.is_empty() {
            return Vec::new();
        }
        let keys: Vec<FarTileKey> = self
            .pending
            .keys()
            .copied()
            .filter(|key| !defer_cutouts || !self.versions.contains_key(key))
            .take(max_items)
            .collect();
        let mut ready = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(item) = self.pending.remove(&key) {
                ready.push(item);
            }
        }
        ready
    }

    pub(crate) fn mark_uploaded(&mut self, key: FarTileKey, version: FarTileVersion) {
        self.deferred_removes.remove(&key);
        self.versions.insert(key, version);
    }

    pub(crate) fn mark_empty(&mut self, key: FarTileKey) -> bool {
        self.deferred_removes.remove(&key);
        self.versions.remove(&key).is_some()
    }
}
