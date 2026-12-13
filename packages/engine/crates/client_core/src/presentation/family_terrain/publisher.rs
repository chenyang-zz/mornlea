use super::*;

impl TerrainPublisher {
    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self {
            published: Vec::new(),
            summaries: Vec::new(),
            retry: Vec::new(),
        })
    }

    /// The complete resource keys the last accepted output referenced, in
    /// publication order. A rejected publication leaves this unchanged.
    pub fn published_resources(&self) -> &[PreparedResourceKey] {
        &self.published
    }

    /// The number of live admission-summary slots. Bounded by the sections
    /// currently published, still in flight, or retry-owned — every other
    /// admission (removed, reset, dead retry, dropped drain) releases its
    /// slot in the same step that releases its geometry.
    pub fn summary_slots(&self) -> usize {
        self.summaries.len()
    }

    /// The number of upserts a rejected frame left retry-owned. Zero after
    /// every accepted publication.
    pub fn retry_owned(&self) -> usize {
        self.retry.len()
    }

    /// Admits one near preparation job through the real queue while
    /// recording the payload's material/light summary under its exact
    /// resource key. The queue stays the owner of storage, work and
    /// retention; a rejected admission returns the complete job unchanged
    /// without changing any accepted summary. Each full key retains its own
    /// summary until its queue, publication and retry ownership ends. Far jobs
    /// belong to the selection's dispatch and carry no near summary.
    pub fn admit_near(
        &mut self,
        queue: &mut PreparationQueue,
        job: PreparationJob,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        self.near_admissions(queue).submit(job)
    }

    pub(crate) fn near_admissions<'a>(
        &'a mut self,
        queue: &'a mut PreparationQueue,
    ) -> NearAdmissions<'a> {
        NearAdmissions {
            publisher: self,
            queue,
            pruned: false,
        }
    }

    /// Publishes one terrain family change vector through the real owners.
    ///
    /// The step order is fixed: far-ring maintenance around the center
    /// tile, removal derivation against the mirror and the ring, the real
    /// work step under the demanded budget, then the real selection frame
    /// drained through the port probe with every drained identity captured
    /// before any error propagates. Results completed by this frame's work
    /// step are therefore drained by the next frame's dispatch, which is
    /// the owners' own pipelined discipline. Retry-owned upserts from a
    /// previously rejected frame re-attempt first, so rejected work never
    /// strands behind fresher work.
    pub fn publish(
        &mut self,
        view: &ProjectionView<'_>,
        queue: &mut PreparationQueue,
        selection: &mut LodSelection,
        center: ChunkPos,
        params: &Arc<WorldgenParams>,
        budget: ClientWorkBudget,
    ) -> Result<Vec<TerrainRecord>, ClientError> {
        let publication = self.prepare(view, queue, selection, center, params, budget)?;
        let records = publication.records.clone();
        self.commit(queue, publication);
        Ok(records)
    }

    /// Advances bounded preparation without retiring previously published resources.
    /// The caller commits this proposal only after complete-frame admission succeeds.
    pub fn prepare(
        &mut self,
        view: &ProjectionView<'_>,
        queue: &mut PreparationQueue,
        selection: &mut LodSelection,
        center: ChunkPos,
        params: &Arc<WorldgenParams>,
        budget: ClientWorkBudget,
    ) -> Result<TerrainPublication, ClientError> {
        self.prepare_with_dispatch_limit(
            view,
            queue,
            selection,
            center,
            params,
            budget,
            budget.meshes(),
        )
    }

    /// Near and far admissions share a step allowance while queued work keeps its full budget.
    pub(crate) fn prepare_with_dispatch_limit(
        &mut self,
        view: &ProjectionView<'_>,
        queue: &mut PreparationQueue,
        selection: &mut LodSelection,
        center: ChunkPos,
        params: &Arc<WorldgenParams>,
        budget: ClientWorkBudget,
        far_jobs: u16,
    ) -> Result<TerrainPublication, ClientError> {
        if selection.epoch() != view.frame_epoch() {
            // A selection of another epoch never feeds this frame; the
            // frame's terrain family must be rebased by its controller.
            return Err(ClientError::StaleEpoch);
        }
        let center_tile = lod::tile_from_chunk(center);
        // Ring maintenance first: release what left the band, then queue
        // what entered it, so membership is exact before anything drains.
        selection.remove_out_of_ring(center_tile);
        selection.queue_ring(center_tile);

        // Removal derivation and release staging. A published key leaves
        // publication through one ordered Remove record when its chunk left
        // the mirror or fell behind the confirmed chunk revision, or when
        // the ring no longer tracks its tile at the current generation. A
        // key of another epoch is the cross-epoch reset: released without
        // a record, because the old frame was dropped wholesale. These
        // releases retire references the prior output still holds, so they
        // apply only on the successful path.
        let mut removes: Vec<TerrainRecord> = Vec::new();
        let mut kept: Vec<PreparedResourceKey> = Vec::new();
        let mut retire: Vec<PreparedResourceKey> = Vec::new();
        for key in &self.published {
            if key.epoch() != view.frame_epoch() {
                retire.push(*key);
                continue;
            }
            let current = key.dimension() == selection.dimension()
                && match key.key() {
                    TerrainKey::Section(section) => {
                        // The committed effect of a forget or a newer snapshot:
                        // the mirror holds the chunk at a different revision.
                        held_revision(view, key.dimension(), section.chunk())
                            == Some(key.content_revision())
                    }
                    TerrainKey::LodTile(tile) => {
                        selection.tracks(*tile) && key.generation() == selection.generation()
                    }
                };
            if current {
                kept.push(*key);
            } else {
                removes.push(removal_record(view, *key)?);
                retire.push(*key);
            }
        }
        // The real work step, then the real selection frame over the same
        // real queue through the recording probe. The drained identities
        // are captured before any dispatch error propagates, so every exit
        // path below handles them.
        let processed_meshes = queue.work(budget);
        let (drained, dispatch_error) = {
            let mut probe = PortProbe {
                queue,
                drained: Vec::new(),
                remaining: far_jobs.min(budget.meshes()),
                failure: None,
            };
            let outcome = selection.dispatch_frame(&mut probe, center_tile, params);
            let drained = probe.drained;
            (drained, probe.failure.or(outcome.err()))
        };

        // Classification shared by every exit path from here on: upserts
        // this frame attempts (retry-owned entries first, then the fresh
        // drain) and the never-published keys that must release.
        let mut near_upserts: Vec<TerrainRecord> = Vec::new();
        let mut far_upserts: Vec<TerrainRecord> = Vec::new();
        let mut attempted: Vec<(PreparedResourceKey, SectionSummary)> = Vec::new();
        let mut dropped: Vec<PreparedResourceKey> = Vec::new();

        // Retry-owned re-attempts: an upsert a previously rejected frame
        // did not publish retries first. It survives only while its
        // identity is still current and the real arena still retains its
        // geometry; anything else releases as never-published.
        let retrying = std::mem::take(&mut self.retry);
        for (key, summary) in retrying {
            if !self.retry_current(view, selection, queue, &key) {
                dropped.push(key);
                continue;
            }
            let record = upsert_record(view, key, summary.material, summary.light)?;
            push_upsert(&mut near_upserts, &mut far_upserts, record);
            attempted.push((key, summary));
        }

        // The fresh drain. A failed build retained nothing; a result of
        // another epoch, a far result of another generation or an untracked
        // tile, a near result that no longer matches the confirmed chunk
        // revision or was never admitted through this publisher, and a
        // result the arena no longer retains never publish — each releases
        // as never-published. The freshest delivery of one full key wins
        // the upsert slot.
        for (key, delivered) in drained {
            if !delivered {
                continue;
            }
            if key.epoch() != view.frame_epoch() || key.dimension() != selection.dimension() {
                dropped.push(key);
                continue;
            }
            let summary = match key.key() {
                TerrainKey::Section(section) => {
                    if held_revision(view, key.dimension(), section.chunk())
                        != Some(key.content_revision())
                    {
                        // A stale mesh resets: it never publishes and its
                        // arena slot returns through the release below.
                        dropped.push(key);
                        continue;
                    }
                    match self.summaries.iter().find(|(held, _)| held == &key) {
                        Some((_, summary)) => *summary,
                        None => {
                            // Only a job this publisher admitted carries the
                            // attribution a record needs.
                            dropped.push(key);
                            continue;
                        }
                    }
                }
                TerrainKey::LodTile(tile) => {
                    if key.generation() != selection.generation() || !selection.tracks(*tile) {
                        dropped.push(key);
                        continue;
                    }
                    far_shell_summary()
                }
            };
            // Explicit retirement owns geometry release; delivery alone cannot remove it.
            if queue.prepared_resource(&key).is_err() {
                dropped.push(key);
                continue;
            }
            let record = upsert_record(view, key, summary.material, summary.light)?;
            push_upsert(&mut near_upserts, &mut far_upserts, record);
            attempted.push((key, summary));
        }

        // A proposal owns only its winning full key for each semantic terrain identity.
        let mut winners = Vec::new();
        for (key, summary) in attempted {
            let winning = near_upserts
                .iter()
                .chain(&far_upserts)
                .any(|record| record.resource() == Some(&key));
            if winning {
                if !winners.iter().any(|(held, _)| *held == key) {
                    winners.push((key, summary));
                }
            } else if !self.published.contains(&key) {
                dropped.push(key);
            }
        }
        let attempted = winners;
        // Replacement retirement is staged even when only the neighbor generation changed.
        for (key, _) in &attempted {
            let mut index = 0;
            while index < kept.len() {
                if kept[index].dimension() == key.dimension()
                    && kept[index].key() == key.key()
                    && kept[index] != *key
                {
                    let old = kept.remove(index);
                    removes.push(removal_record(view, old)?);
                    retire.push(old);
                } else {
                    index += 1;
                }
            }
        }

        // Never-published releases apply on every exit path from here,
        // before any cap decision: the arena retains nothing the prior
        // output does not reference, exactly as the retry-owned model
        // requires — the dropped keys were never referenced. Each death of
        // a never-published admission also drops its summary slot: a
        // dropped key never appears in `leaving` (it was never published)
        // and never drains again (its result was already consumed), so this
        // loop is the only prune that class gets — idempotent for repeated
        // deaths of one key and a no-op for far or foreign keys with no
        // slot.
        for key in dropped {
            let _ = queue.forget(&key);
            self.forget_summary(&key);
        }

        self.prune_summaries(queue);

        if let Some(error) = dispatch_error {
            // The frame failed inside the real selection dispatch after it
            // drained: the attempted upserts stay retry-owned, the dropped
            // geometries released above, and the prior output and its
            // references are untouched.
            self.retry = attempted;
            return Err(error);
        }

        // Assemble and check the complete vector before the reference set
        // commits: the frozen per-family record count, then the measured
        // frame byte bound through the accepted frame validator's own
        // accounting over a minimal terrain-only frame, so a family that
        // could never fit a legal frame rejects here instead of at
        // publication. A rejected vector leaves its upserts retry-owned.
        let mut records = removes;
        records.append(&mut near_upserts);
        records.append(&mut far_upserts);
        let records = match validate_family_budget(
            view.frame_epoch(),
            view.frame_revision(),
            FAMILY_TERRAIN,
            records.len(),
            view.limits(),
            || records,
            |records| FamilyRecords::Terrain(records.to_vec()),
        ) {
            Ok(records) => records,
            Err(error) => {
                self.retry = attempted;
                return Err(error);
            }
        };

        kept.extend(
            records
                .iter()
                .filter_map(|record| record.resource().copied()),
        );
        self.retry = attempted;
        Ok(TerrainPublication {
            records,
            published: kept,
            retire,
            processed_meshes,
        })
    }

    /// Releases exact prior keys and moves prebuilt references after whole-frame validation.
    /// This single-owner commit performs no allocation or fallible work.
    pub fn commit(&mut self, queue: &mut PreparationQueue, publication: TerrainPublication) {
        // Prepare already pruned unowned summaries. Only this retirement
        // list loses its last reference during the allocation-free commit.
        for key in &publication.retire {
            let _ = queue.forget(key);
            self.forget_summary(key);
        }
        self.published = publication.published;
        self.retry.clear();
    }

    fn prune_summaries(&mut self, queue: &PreparationQueue) {
        if self.summaries.is_empty() {
            return;
        }
        let mut held: Vec<_> = queue
            .owned_keys()
            .chain(&self.published)
            .chain(self.retry.iter().map(|(key, _)| key))
            .collect();
        held.sort_unstable();
        self.summaries
            .retain(|(key, _)| held.binary_search(&key).is_ok());
    }

    fn retry_current(
        &self,
        view: &ProjectionView<'_>,
        selection: &LodSelection,
        queue: &PreparationQueue,
        key: &PreparedResourceKey,
    ) -> bool {
        if key.epoch() != view.frame_epoch() || key.dimension() != selection.dimension() {
            return false;
        }
        if queue.prepared_resource(key).is_err() {
            return false;
        }
        match key.key() {
            TerrainKey::Section(section) => {
                held_revision(view, key.dimension(), section.chunk())
                    == Some(key.content_revision())
            }
            TerrainKey::LodTile(tile) => {
                selection.tracks(*tile) && key.generation() == selection.generation()
            }
        }
    }

    /// Drops one exact admission-summary slot whose candidate just left the
    /// publishable set.
    fn forget_summary(&mut self, key: &PreparedResourceKey) {
        self.summaries.retain(|(held, _)| held != key);
    }
}

/// Submitting only adds ownership. While both owners are borrowed here,
/// no result can be drained, forgotten or invalidated between submissions.
pub(crate) struct NearAdmissions<'a> {
    publisher: &'a mut TerrainPublisher,
    queue: &'a mut PreparationQueue,
    pruned: bool,
}

impl NearAdmissions<'_> {
    pub(crate) fn charge(&self) -> usize {
        self.queue.charge()
    }

    pub(crate) fn submit(
        &mut self,
        job: PreparationJob,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        let summary = match job.payload() {
            PreparationPayload::Near(payload) => Some(SectionSummary::from_sections(
                payload.blocks(),
                payload.registry(),
            )),
            PreparationPayload::Far(_) => None,
        };
        self.submit_with_summary(job, summary)
    }

    pub(crate) fn submit_with_summary(
        &mut self,
        job: PreparationJob,
        summary: Option<SectionSummary>,
    ) -> Result<PreparationTicket, RejectedPreparation> {
        let key = *job.key();
        let ticket = self.queue.try_submit(job)?;
        if !self.pruned {
            self.publisher.prune_summaries(self.queue);
            self.pruned = true;
        }
        if let Some(summary) = summary {
            if let Some((_, held)) = self
                .publisher
                .summaries
                .iter_mut()
                .find(|(held, _)| held == &key)
            {
                *held = summary;
            } else {
                self.publisher.summaries.push((key, summary));
            }
        }
        Ok(ticket)
    }
}
