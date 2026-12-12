use super::*;

impl AcquisitionState {
    pub(crate) fn save_error(&mut self, key: ChunkKey, error: ServerError) {
        self.refresh(key, |r| {
            r.estimate = None;
            r.error = Some(error);
        });
    }

    pub(crate) fn next_save(&self, mode: SaveMode) -> Option<(ChunkKey, usize, SaveUrgency)> {
        let &(ready, key) = self.eligible.first()?;
        if mode == SaveMode::Urgent && ready {
            return None;
        }
        Some((
            key,
            self.records.get(&key)?.estimate?,
            if ready {
                SaveUrgency::Autosave
            } else {
                SaveUrgency::Unload
            },
        ))
    }

    /// The save target of one eligible chunk, independently of the eligible
    /// order `next_save` follows; `None` when that chunk has nothing to save.
    pub(crate) fn save_target(&self, key: ChunkKey) -> Option<(usize, SaveUrgency)> {
        let ready = if self.eligible.contains(&(false, key)) {
            false
        } else if self.eligible.contains(&(true, key)) {
            true
        } else {
            return None;
        };
        Some((
            self.records.get(&key)?.estimate?,
            if ready {
                SaveUrgency::Autosave
            } else {
                SaveUrgency::Unload
            },
        ))
    }

    pub(crate) fn selected(&mut self, snapshot: OwnedSnapshot) -> Result<(), ServerError> {
        capacity(Resource::SaveChunks, self.flights.len() + 1, MAX_ATTEMPTS)?;
        let SaveKey::Chunk(key) = snapshot.key else {
            return Err(invalid("chunk_save_target"));
        };
        let Some(r) = self.records.get(&key) else {
            return Err(invalid("chunk_save_target"));
        };
        let ready = r.facts.phase == LiveChunkPhase::Ready;
        let valid_view = matches!(&snapshot.value, SaveValue::ChunkView(v)
            if v.key() == key && v.generation() == r.facts.generation && v.revision() == r.facts.revision);
        if !valid_view
            || snapshot.revision != r.facts.revision
            || Some(snapshot.estimated_bytes) != r.estimate
            || snapshot.urgency
                != if ready {
                    SaveUrgency::Autosave
                } else {
                    SaveUrgency::Unload
                }
            || !self.eligible.contains(&(ready, key))
            || self.flights.contains_key(&key)
        {
            return Err(ServerError::Internal {
                invariant: "chunk save identity",
            });
        }
        #[cfg(test)]
        self.save_work
            .set((self.save_work.get().0 + 1, self.save_work.get().1));
        self.flight_bytes += snapshot.estimated_bytes as u64;
        self.flights.insert(key, snapshot);
        self.retireable.remove(&key);
        self.eligible.remove(&(ready, key));
        Ok(())
    }

    pub(crate) fn has_target(&self, key: ChunkKey, revision: u64) -> bool {
        self.flights
            .get(&key)
            .is_some_and(|s| s.revision == revision)
    }

    pub(crate) fn matches(&self, snapshot: &OwnedSnapshot) -> bool {
        let SaveKey::Chunk(key) = snapshot.key else {
            return false;
        };
        self.flights.get(&key) == Some(snapshot)
    }

    // Validate every exact preimage before a batch mutates any durability fact.
    pub(crate) fn validate_saved(&self, snapshot: &OwnedSnapshot) -> Result<(), ServerError> {
        #[cfg(test)]
        self.save_work
            .set((self.save_work.get().0, self.save_work.get().1 + 1));
        if !self.matches(snapshot) {
            return Ok(());
        }
        let SaveKey::Chunk(key) = snapshot.key else {
            unreachable!();
        };
        let SaveValue::ChunkView(view) = &snapshot.value else {
            unreachable!();
        };
        if !self.records.get(&key).is_some_and(|r| {
            r.facts.generation == view.generation() && snapshot.revision <= r.facts.revision
        }) {
            return Err(ServerError::Internal {
                invariant: "chunk save identity",
            });
        }
        Ok(())
    }

    pub(crate) fn saved(&mut self, snapshot: &OwnedSnapshot) -> Result<bool, ServerError> {
        self.validate_saved(snapshot)?;
        if !self.matches(snapshot) {
            return Ok(false);
        }
        let SaveKey::Chunk(key) = snapshot.key else {
            unreachable!();
        };
        self.release(snapshot);
        self.refresh(key, |r| {
            r.facts.persisted_revision = r.facts.persisted_revision.max(snapshot.revision);
            if snapshot.revision == r.facts.revision {
                r.facts.needs_rewrite = false;
            }
        });
        Ok(true)
    }

    pub(crate) fn release(&mut self, snapshot: &OwnedSnapshot) -> bool {
        if !self.matches(snapshot) {
            return false;
        }
        let SaveKey::Chunk(key) = snapshot.key else {
            unreachable!();
        };
        self.flights.remove(&key);
        self.flight_bytes -= snapshot.estimated_bytes as u64;
        self.refresh(key, |_| {});
        true
    }

    pub(crate) fn stats(&self) -> SaveStats {
        SaveStats {
            dirty: self.dirty.len(),
            in_flight: self.flights.len(),
            estimated_unsaved_bytes: usize::try_from(self.dirty_bytes + self.flight_bytes)
                .unwrap_or(usize::MAX),
        }
    }

    // This explicit enumeration belongs to off-tick freeze, never selection.
    pub(crate) fn save_keys(&self) -> Vec<SaveKey> {
        self.dirty
            .iter()
            .copied()
            .chain(self.flights.keys().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(SaveKey::Chunk)
            .collect()
    }
}
