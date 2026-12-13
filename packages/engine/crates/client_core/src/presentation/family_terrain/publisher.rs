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
    /// Near and far replacements enter the same proposal. The previous
    /// output stays readable until the whole frame has been accepted.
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
        selection.set_frame_center(lod::tile_from_chunk(center), &self.published);
        let mut processed_meshes = queue.work(budget);
        let (drained, dispatch_error, queue_full) = {
            let mut probe = PortProbe {
                queue,
                drained: Vec::new(),
                remaining: far_jobs.min(budget.meshes()),
                failure: None,
                queue_full: false,
            };
            let outcome = selection.dispatch_frame(&mut probe, params);
            let drained = probe.drained;
            (drained, probe.failure.or(outcome.err()), probe.queue_full)
        };

        for (key, summary) in std::mem::take(&mut self.retry) {
            if self.retry_current(view, selection, queue, &key) {
                if let TerrainKey::LodTile(tile) = *key.key()
                    && let Some(source) = queue.replacement_source(&key)
                    && let TerrainKey::Section(section) = source.key()
                    && held_revision(view, source.dimension(), section.chunk())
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
        let (mut kept, retire) = self.stage_replacements(view, selection, queue)?;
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

    fn current_result(
        &self,
        view: &ProjectionView<'_>,
        selection: &LodSelection,
        key: &PreparedResourceKey,
    ) -> Option<SectionSummary> {
        if key.epoch() != view.frame_epoch() || key.dimension() != selection.dimension() {
            return None;
        }
        match key.key() {
            TerrainKey::Section(section)
                if held_revision(view, key.dimension(), section.chunk())
                    == Some(key.content_revision()) =>
            {
                self.summaries
                    .iter()
                    .find(|(held, _)| held == key)
                    .map(|(_, summary)| *summary)
            }
            TerrainKey::LodTile(tile) if selection.accepted(*tile, key) => {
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
                key.generation() == selection.generation()
                    && (selection.tracks(*tile)
                        || selection.inside_near_square(*tile)
                            && self.published.iter().any(|old| {
                                old.key() == key.key() && old.generation() == key.generation()
                            }))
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
