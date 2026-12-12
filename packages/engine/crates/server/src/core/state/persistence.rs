use super::*;

impl AuthorityState {
    /// Captures the current Ready target without materialization or scheduling.
    /// Call after live commit; physical counter-only slot values remain current
    /// even when they share a durable revision with an earlier capture.
    pub fn capture_chunk_snapshot(
        &self,
        key: ChunkKey,
        urgency: SaveUrgency,
    ) -> Option<OwnedSnapshot> {
        if self.tick_failure.is_some() {
            return None;
        }
        if self.acquisition.enabled()
            && !self.acquisition.facts(key).is_some_and(|f| {
                matches!(f.phase, LiveChunkPhase::Ready | LiveChunkPhase::Unloading)
            })
        {
            return None;
        }
        let chunk = self.residents.ready.get(&key)?;
        // Live captures use the source scheduling metric; mailbox admission
        // independently reserves its compression maximum. Legacy fixtures keep it.
        let estimate = if self.acquisition.enabled() {
            chunk.payload_estimate()?
        } else {
            crate::store::mailbox::CHUNK_MAX_RESERVATION
        };
        let view = chunk.capture(
            self.residents.drops.get(&key),
            self.residents.container_chunks.get(&key),
        );
        OwnedSnapshot::try_new(
            SaveKey::Chunk(key),
            view.revision(),
            estimate,
            urgency,
            SaveValue::ChunkView(view),
        )
        .ok()
    }

    pub fn select(&mut self, mode: SaveMode, budget: SaveBudget) -> Vec<OwnedSnapshot> {
        if self.tick_failure.is_some() || self.phase == ServerPhase::Closed {
            return Vec::new();
        }
        if self.acquisition.enabled() {
            return self.select_live(mode, budget);
        }
        let mut chosen = Vec::new();
        let mut rest = Vec::new();
        let mut bytes = 0usize;
        for snapshot in self.dirty.drain(..) {
            let first = chosen.is_empty();
            let fits_count = chosen.len() < budget.chunks;
            let fits_bytes =
                bytes.saturating_add(snapshot.estimated_bytes) <= budget.estimated_bytes;
            if first || (fits_count && fits_bytes) {
                bytes = bytes.saturating_add(snapshot.estimated_bytes);
                self.in_flight.push(snapshot.clone());
                chosen.push(snapshot);
            } else {
                rest.push(snapshot);
            }
        }
        self.dirty = rest;
        chosen
    }

    // Selection consults only the ordered dirty index and captures admitted keys.
    pub(super) fn select_live_chunks(
        &mut self,
        mode: SaveMode,
        budget: SaveBudget,
    ) -> Vec<OwnedSnapshot> {
        let mut chosen = Vec::new();
        let mut bytes = 0usize;
        while self.acquisition.stats().in_flight < 8 && chosen.len() < 8 {
            let Some((key, estimate, urgency)) = self.acquisition.next_save(mode) else {
                break;
            };
            if !chosen.is_empty()
                && (chosen.len() >= budget.chunks
                    || bytes.saturating_add(estimate) > budget.estimated_bytes)
            {
                break;
            }
            let Some(snapshot) = self.capture_chunk_snapshot(key, urgency) else {
                self.acquisition.save_error(
                    key,
                    ServerError::Internal {
                        invariant: "chunk payload estimate",
                    },
                );
                break;
            };
            if let Err(error) = self.acquisition.selected(snapshot.clone()) {
                self.acquisition.save_error(key, error);
                break;
            }
            bytes = bytes.saturating_add(estimate);
            chosen.push(snapshot);
        }
        chosen
    }

    pub fn return_dirty(&mut self, snapshot: OwnedSnapshot) {
        if self.acquisition.enabled() {
            if self.actor_saves.is_some()
                && !matches!(snapshot.key, SaveKey::Chunk(_) | SaveKey::Metadata)
            {
                self.return_actor_dirty(&snapshot);
                return;
            }
            self.acquisition.release(&snapshot);
            return;
        }
        if let Some(position) = self.in_flight.iter().position(|held| held == &snapshot) {
            self.in_flight.remove(position);
        }
        self.dirty.push(snapshot);
    }

    pub fn apply_completion(&mut self, completion: SaveCompletion) -> AckReport {
        if self.acquisition.enabled() {
            return self.apply_live_completion(completion);
        }
        // The scheduler owns ticket correlation; this owner verifies the
        // echoed immutable preimages before touching any selected token.
        let identities_match = completion.submitted.len() == completion.snapshots.len()
            && completion.submitted.iter().zip(&completion.snapshots).all(
                |((key, revision), snapshot)| {
                    key == &snapshot.key && *revision == snapshot.revision
                },
            )
            && completion
                .committed
                .iter()
                .all(|identity| completion.submitted.contains(identity))
            && completion.snapshots.iter().all(|snapshot| {
                // Independent captures can share a revision; only one exact
                // held preimage must match. Unknown identities retain their lanes.
                let mut candidates = self
                    .in_flight
                    .iter()
                    .filter(|held| held.key == snapshot.key && held.revision == snapshot.revision);
                match candidates.next() {
                    None => true,
                    Some(held) => held == snapshot || candidates.any(|held| held == snapshot),
                }
            });
        let mut errors: Vec<_> = completion.error.into_iter().collect();
        if !identities_match {
            errors.push(ServerError::Internal {
                invariant: "save completion identity",
            });
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut acked = 0;
        let mut released = 0;
        let mut retry = Vec::new();
        for snapshot in completion.snapshots {
            let position = self.in_flight.iter().position(|held| held == &snapshot);
            // Metadata has an explicit direct-scheduler lane: unlike actor
            // and chunk saves, metadata_snapshot is submitted without select.
            if position.is_none() && !matches!(snapshot.key, SaveKey::Metadata) {
                continue;
            }
            let listed = completion
                .committed
                .contains(&(snapshot.key.clone(), snapshot.revision));
            if listed {
                acked += 1;
                if let Some(position) = position {
                    self.in_flight.remove(position);
                }
            } else {
                released += 1;
                // Backoff owns a payload copy while this token remains
                // charged; return_dirty or its retry ack releases the token.
                retry.push(snapshot);
            }
        }
        if !retry.is_empty() && errors.is_empty() {
            errors.push(ServerError::Internal {
                invariant: "incomplete save completion",
            });
        }
        AckReport {
            acked,
            released,
            retry,
            errors,
        }
    }

    fn apply_live_completion(&mut self, completion: SaveCompletion) -> AckReport {
        if self.actor_saves.is_some() {
            return self.apply_actor_completion(completion);
        }
        let mut errors: Vec<_> = completion.error.into_iter().collect();
        let observed = completion
            .snapshots
            .len()
            .max(completion.submitted.len())
            .max(completion.committed.len());
        if observed > 8 {
            errors.push(ServerError::Capacity {
                resource: Resource::SaveChunks,
                limit: 8,
                observed,
            });
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut keys = BTreeSet::new();
        let mut committed_keys = BTreeSet::new();
        let identity = completion.committed.iter().all(|(key, _)| match key {
            SaveKey::Chunk(key) => committed_keys.insert(*key),
            _ => true,
        }) && completion.submitted.len() == completion.snapshots.len()
            && completion
                .submitted
                .iter()
                .zip(&completion.snapshots)
                .all(|((key, revision), s)| key == &s.key && *revision == s.revision)
            && completion
                .committed
                .iter()
                .all(|id| completion.submitted.contains(id))
            && completion.snapshots.iter().all(|s| match s.key {
                SaveKey::Chunk(key) => {
                    keys.insert(key)
                        && (!self.acquisition.has_target(key, s.revision)
                            || self.acquisition.matches(s))
                }
                _ => true,
            });
        let validation = if !identity {
            Err(ServerError::Internal {
                invariant: "save completion identity",
            })
        } else {
            completion
                .snapshots
                .iter()
                .try_for_each(|s| self.acquisition.validate_saved(s))
        };
        if let Err(error) = validation {
            errors.push(error);
            return AckReport {
                acked: 0,
                released: 0,
                retry: Vec::new(),
                errors,
            };
        }
        let mut acked = 0;
        let mut released = 0;
        let mut retry = Vec::new();
        for snapshot in completion.snapshots {
            let held = self.acquisition.matches(&snapshot);
            if !held && !matches!(snapshot.key, SaveKey::Metadata) {
                continue;
            }
            if completion
                .committed
                .contains(&(snapshot.key.clone(), snapshot.revision))
            {
                if held {
                    // Whole-batch validation above makes this key-local update infallible.
                    self.acquisition
                        .saved(&snapshot)
                        .expect("validated live save preimage");
                }
                acked += 1;
            } else {
                released += 1;
                // The scheduler retries this exact capture while the flight stays charged.
                retry.push(snapshot);
            }
        }
        if !retry.is_empty() && errors.is_empty() {
            errors.push(ServerError::Internal {
                invariant: "incomplete save completion",
            });
        }
        AckReport {
            acked,
            released,
            retry,
            errors,
        }
    }

    pub fn save_stats(&self) -> SaveStats {
        if self.acquisition.enabled() {
            let mut stats = self.acquisition.stats();
            if let Some(ledger) = &self.actor_saves {
                let actors = ledger.stats();
                stats.dirty = stats.dirty.saturating_add(actors.dirty);
                stats.in_flight = stats.in_flight.saturating_add(actors.in_flight);
                stats.estimated_unsaved_bytes = stats
                    .estimated_unsaved_bytes
                    .saturating_add(actors.estimated_unsaved_bytes);
            }
            return stats;
        }
        let estimated_unsaved_bytes = self
            .dirty
            .iter()
            .chain(self.in_flight.iter())
            .fold(0usize, |sum, snapshot| {
                sum.saturating_add(snapshot.estimated_bytes)
            });
        SaveStats {
            dirty: self.dirty.len(),
            in_flight: self.in_flight.len(),
            estimated_unsaved_bytes,
        }
    }

    /// Captures only committed climate fields; anchors, salt and difficulty
    /// remain the startup configuration. Distinct targets advance one checked
    /// process-local sequence, and refusal leaves the last captured target intact.
    pub fn try_metadata_snapshot(&mut self) -> Result<OwnedSnapshot, ServerError> {
        if let Some(error) = self.tick_failure {
            return Err(error);
        }
        let mut target = self.metadata.clone();
        if let Some(environment) = &self.residents.environment {
            target.world_time_ticks = environment.world_time;
            target.day_phase_offset = u64::from(environment.day_phase_offset);
            target.weather_kind = environment.weather.wire_id();
            target.weather_ticks_remaining = environment.weather_remaining;
        }
        let estimated_bytes = storage::world_metadata_encoded_len(&target)
            .map_err(|_| ServerError::InvalidInput { field: "metadata" })?;
        if target != self.metadata {
            let sequence = self
                .metadata_sequence
                .checked_add(1)
                .ok_or(ServerError::Internal {
                    invariant: "metadata sequence space",
                })?;
            self.metadata = target;
            self.metadata_sequence = sequence;
        }
        Ok(OwnedSnapshot {
            key: SaveKey::Metadata,
            revision: self.metadata_sequence,
            estimated_bytes,
            urgency: SaveUrgency::Autosave,
            value: SaveValue::Metadata(self.metadata.clone()),
        })
    }

    /// Returns the last captured target. Live persistence producers use
    /// `try_metadata_snapshot` so current climate and capture failures reach storage.
    pub fn metadata_snapshot(&self) -> OwnedSnapshot {
        let estimated_bytes = storage::world_metadata_encoded_len(&self.metadata).unwrap_or(0);
        OwnedSnapshot {
            key: SaveKey::Metadata,
            revision: self.metadata_sequence,
            estimated_bytes,
            urgency: SaveUrgency::Autosave,
            value: SaveValue::Metadata(self.metadata.clone()),
        }
    }

    pub fn remember_dirty(&mut self, snapshot: OwnedSnapshot) -> Result<(), ServerError> {
        if self.acquisition.enabled() {
            return Err(ServerError::InvalidInput {
                field: "manual_live_snapshot",
            });
        }
        self.dirty.push(snapshot);
        Ok(())
    }
}
