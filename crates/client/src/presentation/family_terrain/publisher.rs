use super::*;

pub(crate) struct TerrainPrepareRequest<'a> {
    pub(crate) center: ChunkPos,
    pub(crate) params: &'a Arc<WorldgenParams>,
    pub(crate) budget: ClientWorkBudget,
    pub(crate) far_jobs: u16,
}

impl TerrainPublisher {
    pub fn try_new() -> Result<Self, ClientError> {
        Ok(Self {
            published: Vec::new(),
            evicted: EvictedShells::new(),
            summaries: Vec::new(),
            retry: Vec::new(),
        })
    }

    /// The complete resource keys the last accepted output referenced, in
    /// publication order. A rejected publication leaves this unchanged.
    pub fn published_resources(&self) -> &[PreparedResourceKey] {
        &self.published
    }

    pub fn summary_slots(&self) -> usize {
        self.summaries.len()
    }

    pub fn retry_owned(&self) -> usize {
        self.retry.len()
    }

    /// Admits one near preparation job through the real queue while
    /// recording the payload's material/light summary under its exact
    /// resource key.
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
            TerrainPrepareRequest {
                center,
                params,
                budget,
                far_jobs: budget.meshes(),
            },
        )
    }

    pub(crate) fn prepare_with_dispatch_limit(
        &mut self,
        view: &ProjectionView<'_>,
        queue: &mut PreparationQueue,
        selection: &mut LodSelection,
        request: TerrainPrepareRequest<'_>,
    ) -> Result<TerrainPublication, ClientError> {
        let TerrainPrepareRequest {
            center,
            params,
            budget,
            far_jobs,
        } = request;
        if selection.epoch() != view.frame_epoch() {
            return Err(ClientError::StaleEpoch);
        }
        selection.set_frame_center(lod::tile_from_chunk(center), &self.published);
        let mut processed_meshes = queue.work(budget);
        let mut evicted = self.current_evictions(selection);
        let remaining = far_jobs.min(budget.meshes());
        let boundaries = if remaining == 0 || evicted.is_empty() {
            Vec::new()
        } else {
            self.exposed_boundaries(view, selection, queue, &evicted)
        };
        let (drained, dispatch_error, queue_full) = {
            let mut probe = PortProbe {
                queue,
                drained: Vec::new(),
                remaining,
                failure: None,
                queue_full: false,
            };
            let outcome = selection.dispatch_with_boundaries(&mut probe, params, boundaries);
            let drained = probe.drained;
            (drained, probe.failure.or(outcome.err()), probe.queue_full)
        };

        for (key, summary) in std::mem::take(&mut self.retry) {
            if self.retry_current(view, selection, queue, &evicted, &key) {
                if let TerrainKey::LodTile(tile) = *key.key()
                    && let Some(source) = queue.replacement_source(&key)
                    && let TerrainKey::Section(section) = source.key()
                    && held_section_revision(view, source.dimension(), *section)
                        == Some(source.content_revision())
                {
                    selection.cancel_replacement(tile);
                } else {
                    self.retry.push((key, summary));
                    continue;
                }
            }
            queue.forget(&key)?;
            self.forget_summary(&key);
        }
        for (key, delivered) in drained {
            if !delivered {
                continue;
            }
            let Some(summary) = self.current_result(view, selection, &key) else {
                queue.forget(&key)?;
                self.forget_summary(&key);
                continue;
            };
            if let Some(slot) = self
                .retry
                .iter_mut()
                .find(|(old, _)| old.key() == key.key())
            {
                let (old, _) = std::mem::replace(slot, (key, summary));
                queue.forget(&old)?;
                self.forget_summary(&old);
            } else {
                self.retry.push((key, summary));
            }
        }
        self.prune_summaries(queue);
        if let Some(error) = dispatch_error {
            return Err(error);
        }

        if queue_full
            && self.retry.is_empty()
            && processed_meshes == 0
            && queue.pending_jobs() == 0
            && queue.completed_results() == 0
            && self.replace_blocked_shell(view, selection, queue, params)?
        {
            processed_meshes = 1;
        }
        let (mut kept, retire) = self.stage_replacements(view, selection, queue, &mut evicted)?;
        let mut records = Vec::new();
        for &key in &retire {
            if key.epoch() == view.frame_epoch() {
                records.push(removal_record(view, key)?);
            }
        }
        for class in [TerrainVisibility::Near, TerrainVisibility::Far] {
            for &(key, summary) in &self.retry {
                if visibility_of(key.key()) == class {
                    records.push(upsert_record(view, key, summary.material, summary.light)?);
                    kept.push(key);
                }
            }
        }
        let records = validate_family_budget(
            view.frame_epoch(),
            view.frame_revision(),
            FAMILY_TERRAIN,
            records.len(),
            view.limits(),
            || records,
            |records| FamilyRecords::Terrain(records.to_vec()),
        )?;
        Ok(TerrainPublication {
            records,
            published: kept,
            evicted,
            retire,
            processed_meshes,
        })
    }

    /// Releases exact prior keys and moves prebuilt references after whole-frame validation.
    /// This single-owner commit performs no allocation or fallible work.
    pub fn commit(&mut self, queue: &mut PreparationQueue, publication: TerrainPublication) {
        for key in &publication.retire {
            let _ = queue.forget(key);
            self.forget_summary(key);
        }
        self.published = publication.published;
        self.evicted = publication.evicted;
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

    fn current_result(
        &self,
        view: &ProjectionView<'_>,
        selection: &mut LodSelection,
        key: &PreparedResourceKey,
    ) -> Option<SectionSummary> {
        if key.epoch() != view.frame_epoch() || key.dimension() != selection.dimension() {
            return None;
        }
        match key.key() {
            TerrainKey::Section(section)
                if held_section_revision(view, key.dimension(), *section)
                    == Some(key.content_revision()) =>
            {
                self.summaries
                    .iter()
                    .find(|(held, _)| held == key)
                    .map(|(_, summary)| *summary)
            }
            TerrainKey::LodTile(tile) if selection.take_accepted(*tile, key) => {
                Some(far_shell_summary())
            }
            _ => None,
        }
    }

    fn retry_current(
        &self,
        view: &ProjectionView<'_>,
        selection: &LodSelection,
        queue: &PreparationQueue,
        evicted: &EvictedShells,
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
                held_section_revision(view, key.dimension(), *section)
                    == Some(key.content_revision())
            }
            TerrainKey::LodTile(tile) => {
                key.generation() == selection.generation()
                    && (selection.tracks(*tile)
                        || selection.inside_near_square(*tile)
                            && self.published.iter().any(|old| {
                                old.key() == key.key() && old.generation() == key.generation()
                            })
                        || evicted.contains_key(tile))
            }
        }
    }

    fn forget_summary(&mut self, key: &PreparedResourceKey) {
        self.summaries.retain(|(held, _)| held != key);
    }
}

pub(crate) struct NearAdmissions<'a> {
    publisher: &'a mut TerrainPublisher,
    queue: &'a mut PreparationQueue,
    pruned: bool,
}

impl NearAdmissions<'_> {
    pub(crate) fn charge(&self) -> usize {
        self.queue.charge()
    }

    pub(crate) fn is_published_section(
        &self,
        dimension: Dimension,
        section: crate::preparation::SectionKey,
    ) -> bool {
        let target = TerrainKey::Section(section);
        self.publisher
            .published
            .iter()
            .any(|key| key.dimension() == dimension && *key.key() == target)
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
        let ticket = self
            .queue
            .submit_for_frame(job, &self.publisher.published)?;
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
