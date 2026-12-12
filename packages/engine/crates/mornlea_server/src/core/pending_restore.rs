//! Bounded restoration progress without actor, scheduling or publication ownership.

use super::actor_placement::{
    PlacementWorld, RestoreCandidate, SpawnColumn, SpawnSite, SpawnTier, candidate_chunks,
    scan_spawn_column, spawn_chunk_keys, spawn_columns, validate_restore,
};
use super::contracts::{ChunkKey, ServerError};
use super::publication_project::position_chunk;
use domain::{ChunkPos, Dimension};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreKind {
    Player,
    Companion,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestoreActivation {
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub on_ground: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RestoreProgress {
    Waiting,
    Exhausted,
    Activated(RestoreActivation),
}

/// Retains bounded source scan state only; every world observation is borrowed.
#[derive(Debug)]
pub struct PendingRestore {
    kind: RestoreKind,
    anchor: ChunkPos,
    radius: u8,
    spawn_dimension: Dimension,
    candidates: Vec<RestoreCandidate>,
    next_restore: usize,
    restore_wanted: BTreeSet<ChunkKey>,
    columns: Vec<SpawnColumn>,
    column_chunk_positions: Vec<ChunkPos>,
    next_column: usize,
    spawn_wanted: BTreeSet<ChunkPos>,
    best: Option<SpawnSite>,
    exhausted_revisions: Option<Vec<u64>>,
    completed: bool,
}
impl PendingRestore {
    /// Checks candidate and square bounds before retaining any scan state.
    pub fn try_new(
        kind: RestoreKind,
        spawn_dimension: Dimension,
        anchor: ChunkPos,
        radius: u8,
        candidates: Vec<RestoreCandidate>,
    ) -> Result<Self, ServerError> {
        let maximum = match kind {
            RestoreKind::Player => 2,
            RestoreKind::Companion => 1,
        };
        if candidates.len() > maximum {
            return Err(ServerError::InvalidInput {
                field: "restore_candidates",
            });
        }
        if kind == RestoreKind::Companion && radius != 16 {
            return Err(ServerError::InvalidInput {
                field: "companion_spawn_radius",
            });
        }
        let columns = spawn_columns(anchor, radius)?;
        let keys = spawn_chunk_keys(spawn_dimension, &columns)?;
        // A consuming map can reuse the square-sized key buffer after deduplication.
        // Retain a fresh allocation sized only to the sorted unique positions.
        let mut column_chunk_positions = Vec::with_capacity(keys.len());
        for key in keys {
            column_chunk_positions.push(key.pos);
        }
        // Bound retained allocation independently of the caller's spare capacity.
        let mut owned_candidates = Vec::with_capacity(maximum);
        owned_candidates.extend_from_slice(&candidates);
        Ok(Self {
            kind,
            anchor,
            radius,
            spawn_dimension,
            candidates: owned_candidates,
            next_restore: 0,
            restore_wanted: BTreeSet::new(),
            columns,
            column_chunk_positions,
            next_column: 0,
            spawn_wanted: BTreeSet::from([anchor]),
            best: None,
            exhausted_revisions: None,
            completed: false,
        })
    }

    /// Reinterprets dimensionless spawn retention in the current actor dimension.
    pub fn pending_keys(&self) -> Vec<ChunkKey> {
        if self.completed {
            return Vec::new();
        }
        let mut keys = self.restore_wanted.clone();
        keys.extend(self.spawn_wanted.iter().map(|pos| ChunkKey {
            dimension: self.spawn_dimension,
            pos: *pos,
        }));
        keys.into_iter().collect()
    }

    /// The exact captured subscription anchor column.
    pub(crate) fn subscription_anchor(&self) -> ChunkPos {
        self.anchor
    }

    /// The column one unconsumed spawn site still waits on: only while the
    /// scan is live, every restore candidate has been consumed and the next
    /// column index stays within the captured spawn columns.
    pub(crate) fn spawn_wait_key(&self) -> Option<ChunkKey> {
        if self.completed
            || self.exhausted_revisions.is_some()
            || self.next_restore < self.candidates.len()
        {
            return None;
        }
        self.columns.get(self.next_column).map(|column| ChunkKey {
            dimension: self.spawn_dimension,
            pos: ChunkPos::new(column.x >> 4, column.z >> 4),
        })
    }

    /// The squared chunk distance for one queried retained key: restore keys
    /// measure to the centers of same-dimension candidates whose footprint
    /// retains the key, spawn keys to the captured anchor in the spawn
    /// dimension. The minimum of both, or none when the key is not retained
    /// or the scan already completed.
    pub(crate) fn pending_distance_squared(&self, key: ChunkKey) -> Option<i64> {
        if self.completed {
            return None;
        }
        let mut best: Option<i64> = None;
        if self.restore_wanted.contains(&key) {
            for candidate in &self.candidates {
                if candidate.dimension != key.dimension {
                    continue;
                }
                let Some(footprint) = candidate_chunks(*candidate).ok() else {
                    continue;
                };
                if !footprint.contains(&key) {
                    continue;
                }
                let center = position_chunk(candidate.dimension, candidate.position);
                let dx = i64::from(key.pos.x()) - i64::from(center.pos.x());
                let dz = i64::from(key.pos.z()) - i64::from(center.pos.z());
                best = Some(best.map_or(dx * dx + dz * dz, |kept| kept.min(dx * dx + dz * dz)));
            }
        }
        if key.dimension == self.spawn_dimension && self.spawn_wanted.contains(&key.pos) {
            let dx = i64::from(key.pos.x()) - i64::from(self.anchor.x());
            let dz = i64::from(key.pos.z()) - i64::from(self.anchor.z());
            let distance = dx * dx + dz * dz;
            best = Some(best.map_or(distance, |kept| kept.min(distance)));
        }
        best
    }

    /// Executes source same-call scan cadence; trusted errors retain prior progress.
    pub fn advance(
        &mut self,
        world: &impl PlacementWorld,
        eye_height: f32,
    ) -> Result<RestoreProgress, ServerError> {
        if self.completed {
            return Err(ServerError::InvalidInput {
                field: "restore_complete",
            });
        }
        while let Some(candidate) = self.candidates.get(self.next_restore).copied() {
            match candidate_chunks(candidate) {
                Ok(keys) => self.restore_wanted.extend(keys),
                // Unrepresentable horizontal geometry is an assessed invalid pose.
                Err(ServerError::InvalidInput {
                    field: "actor_geometry",
                }) => {}
                Err(error) => return Err(error),
            }
            let check = validate_restore(world, candidate)?;
            if !check.ready {
                return Ok(RestoreProgress::Waiting);
            }
            if check.valid {
                return Ok(self.activate(RestoreActivation {
                    dimension: candidate.dimension,
                    position: candidate.position,
                    on_ground: check.on_ground,
                }));
            }
            self.next_restore += 1;
        }
        if self.kind == RestoreKind::Companion {
            self.restore_wanted.clear();
        }
        if let Some(revisions) = &self.exhausted_revisions {
            let changed =
                self.column_chunk_positions
                    .iter()
                    .zip(revisions)
                    .any(|(pos, revision)| {
                        world.ready_revision(ChunkKey {
                            dimension: self.spawn_dimension,
                            pos: *pos,
                        }) != Some(*revision)
                    });
            if !changed {
                return Ok(RestoreProgress::Exhausted);
            }
            self.next_column = 0;
            self.best = None;
            self.exhausted_revisions = None;
        }
        while let Some(column) = self.columns.get(self.next_column).copied() {
            self.spawn_wanted
                .insert(ChunkPos::new(column.x >> 4, column.z >> 4));
            let result = scan_spawn_column(world, self.spawn_dimension, column, eye_height)?;
            if !result.ready {
                return Ok(RestoreProgress::Waiting);
            }
            if let Some(site) = result.site {
                if site.tier == SpawnTier::Dry {
                    return Ok(self.activate(RestoreActivation {
                        dimension: self.spawn_dimension,
                        position: site.position,
                        on_ground: true,
                    }));
                }
                if self
                    .best
                    .is_none_or(|best| tier_rank(site.tier) < tier_rank(best.tier))
                {
                    self.best = Some(site);
                }
            }
            self.next_column += 1;
        }
        // Source keeps the earlier fallback across a Ready gap without revalidation.
        if let Some(best) = self.best {
            return Ok(self.activate(RestoreActivation {
                dimension: self.spawn_dimension,
                position: best.position,
                on_ground: true,
            }));
        }
        let revisions = self
            .column_chunk_positions
            .iter()
            .map(|pos| {
                world
                    .ready_revision(ChunkKey {
                        dimension: self.spawn_dimension,
                        pos: *pos,
                    })
                    .ok_or(ServerError::Internal {
                        invariant: "restore exhausted chunk",
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.exhausted_revisions = Some(revisions);
        Ok(RestoreProgress::Exhausted)
    }

    /// Borrows only the captured anchor of a completed Player scan, without reassessment.
    pub(crate) fn player_reset_anchor(&self) -> Result<ChunkPos, ServerError> {
        if self.kind != RestoreKind::Player || !self.completed {
            return Err(ServerError::InvalidInput {
                field: "restore_restart",
            });
        }
        Ok(self.anchor)
    }

    /// Restarts only a completed player, preserving captured geometry and wanted positions.
    pub fn restart_player(
        &mut self,
        spawn_dimension: Dimension,
        candidates: Vec<RestoreCandidate>,
    ) -> Result<(), ServerError> {
        self.player_reset_anchor()?;
        if candidates.len() > 1 {
            return Err(ServerError::InvalidInput {
                field: "restore_candidates",
            });
        }
        debug_assert_eq!(
            self.columns.len(),
            (usize::from(self.radius) * 2 + 1).pow(2)
        );
        let mut owned_candidates = Vec::with_capacity(1);
        owned_candidates.extend_from_slice(&candidates);
        self.spawn_dimension = spawn_dimension;
        self.candidates = owned_candidates;
        self.next_restore = 0;
        self.restore_wanted.clear();
        self.next_column = 0;
        self.best = None;
        self.exhausted_revisions = None;
        self.completed = false;
        self.spawn_wanted.insert(self.anchor);
        Ok(())
    }

    fn activate(&mut self, activation: RestoreActivation) -> RestoreProgress {
        self.completed = true;
        self.spawn_dimension = activation.dimension;
        self.candidates.clear();
        self.next_restore = 0;
        self.restore_wanted.clear();
        self.best = None;
        self.exhausted_revisions = None;
        RestoreProgress::Activated(activation)
    }
}
fn tier_rank(tier: SpawnTier) -> u8 {
    match tier {
        SpawnTier::Dry => 0,
        SpawnTier::EyeDry => 1,
        SpawnTier::Submerged => 2,
    }
}

#[cfg(test)]
mod tests;
