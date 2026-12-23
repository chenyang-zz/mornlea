use super::*;

impl TerrainBudgetStage {
    /// Assemble the stage over one renderer (whose backend may be the
    /// production `RenderingServer` backend or a test script) and a
    /// freshly started production decode worker. The only failure is
    /// worker-thread spawn failure, surfaced as the worker's stable
    /// internal word.
    pub(crate) fn new(renderer: TerrainRenderer) -> Result<Self, u32> {
        let worker = MeshWorker::new()?;
        Ok(Self::from_parts(worker, renderer))
    }

    /// Test seam: assemble the stage over an injected worker (for
    /// example a gated or slowed decode worker) and renderer, so
    /// determinism-sensitive tests control in-flight timing without
    /// sleeps. Production always goes through [`TerrainBudgetStage::new`].
    #[cfg(test)]
    pub(crate) fn with_worker(worker: MeshWorker, renderer: TerrainRenderer) -> Self {
        Self::from_parts(worker, renderer)
    }

    fn from_parts(worker: MeshWorker, renderer: TerrainRenderer) -> Self {
        Self {
            worker,
            renderer,
            epoch: FIRST_EPOCH,
            frames: 0,
            resets: 0,
            packed_input_bytes: 0,
            expanded_output_bytes: 0,
            prepare_duration: Duration::ZERO,
            upload_duration: Duration::ZERO,
            uploads_applied: 0,
            uploads_failed: 0,
            uploads_discarded: 0,
            reclaimed_sections: 0,
            producer_drops_applied: 0,
            peak_sections: 0,
            peak_surfaces: 0,
            peak_rids: 0,
        }
    }

    /// Submit one section upsert for preparation under the current
    /// session epoch. A pass-through of the worker's try-style contract:
    /// `Full` hands the payload back for a later retry (retry policy is
    /// the caller's), and packed bytes are counted only on `Queued`,
    /// because a rejected payload returns unspent. No view filter runs
    /// here — the producer streams what the server streams; staleness is
    /// filtered at drain.
    pub(crate) fn submit(&mut self, id: SectionId, packed: Vec<u64>) -> Submit {
        let packed_bytes = (packed.len() * QUAD_BYTES) as u64;
        match self.worker.try_submit(self.epoch, id, packed) {
            Submit::Queued => {
                self.packed_input_bytes += packed_bytes;
                Submit::Queued
            }
            rejected => rejected,
        }
    }

    pub(crate) fn contains_section(&self, coord: SectionCoord) -> bool {
        self.renderer.contains_section(coord)
    }

    /// Apply one producer-driven section drop through the RID table's
    /// revision-disciplined drop. The world-batch drop path of the
    /// presentation contract lands here; reclamation is a separate,
    /// owner-side mechanism that needs no revision.
    pub(crate) fn drop_section(&mut self, id: SectionId) -> Result<(), u32> {
        let applied = self.renderer.drop_section(id);
        if applied.is_ok() {
            self.producer_drops_applied += 1;
        }
        applied
    }

    /// Drive one frame: reclaim out-of-view sections under the drop
    /// budget, then drain prepared results under the upload budget.
    /// Both budgets are fixed; leftover work stays queued (FIFO for
    /// uploads, coordinate order for reclamation) and the next frame
    /// continues. Never blocks on the worker, never allocates
    /// proportionally to held sections (reclamation collects at most one
    /// candidate beyond the drop budget).
    #[cfg(test)]
    pub(crate) fn frame(&mut self, camera: CameraSection) -> FrameReport {
        self.frame_if(camera, None, |_| true)
    }

    /// A removal or a replacement may arrive while the worker is expanding a section.
    pub(crate) fn frame_if(
        &mut self,
        camera: CameraSection,
        mut pacing: Option<&mut UploadPacing>,
        mut current: impl FnMut(SectionId) -> bool,
    ) -> FrameReport {
        self.frames += 1;
        let mut report = FrameReport::default();

        // A settled camera cannot gain out-of-view meshes: the drain filters
        // them before every upsert. Resume an unfinished sweep even at rest.
        if pacing
            .as_ref()
            .is_none_or(|pace| pace.settled_view != Some(camera))
        {
            self.reclaim(camera, &mut report);
            if let Some(pace) = pacing.as_deref_mut() {
                pace.settled_view = (!report.reclamation_pending).then_some(camera);
            }
        }
        let mut drain_budget = UPLOAD_BUDGET_SECTIONS;
        if let Some(pace) = pacing.as_ref() {
            if pace.outstanding == 0 {
                return report;
            }
            drain_budget = drain_budget.min(pace.outstanding);
        }

        // Phase two, the bounded upload drain. Drained is not equal to
        // submitted: the epoch, view, and decode filters below discard
        // stale results without a renderer call, and every discard still
        // spends drain budget — taking stale work off the queue is real
        // work and keeps queue retention transient.
        let upload_started = Instant::now();
        let slice = pacing.as_ref().map(|pace| pace.slice());
        while drain_budget > 0 {
            // Check before taking the next result. A partially submitted
            // section is never put back or split across frames.
            if report.drained_results > 0
                && slice.is_some_and(|budget| upload_started.elapsed() >= budget)
            {
                break;
            }
            let prepared = match self.worker.try_take() {
                Take::Output(prepared) => prepared,
                // Empty: nothing ready this frame; Closed: the worker is
                // torn down and no result will ever follow. Either way
                // the drain stops without waiting.
                Take::Empty | Take::Closed => break,
            };
            drain_budget -= 1;
            report.drained_results += 1;
            let crate::mesh_worker::PreparedSection {
                epoch,
                id,
                input_quads: _,
                prepare_duration,
                outcome,
            } = prepared;
            self.prepare_duration += prepare_duration;
            if let Ok(geometry) = &outcome {
                self.expanded_output_bytes += expanded_section_bytes(geometry) as u64;
            }
            let fresh = epoch == self.epoch && current(id);
            match outcome {
                Ok(geometry) => {
                    if !fresh || !section_in_view(camera, SectionCoord::of(id)) {
                        self.uploads_discarded += 1;
                        report.uploads_discarded += 1;
                        continue;
                    }
                    match self.renderer.upsert_section(id, &geometry) {
                        Ok(()) => {
                            self.uploads_applied += 1;
                            report.uploads_applied += 1;
                        }
                        Err(_) => {
                            // The renderer preserved the old section and
                            // recorded no revision for the failed
                            // attempt; the stage advances no bookkeeping
                            // either, so a producer resend of this exact
                            // revision stays legal. The expanded payload
                            // is dropped here — retaining it for retry
                            // would rebuild the unbounded expanded-memory
                            // retention this budget exists to prevent.
                            self.uploads_failed += 1;
                            report.uploads_failed += 1;
                        }
                    }
                }
                // A decode failure produced no geometry; the producer's
                // own batch validation is the authority on retrying it.
                Err(_) => {
                    self.uploads_discarded += 1;
                    report.uploads_discarded += 1;
                }
            }
        }
        self.upload_duration += upload_started.elapsed();
        if let Some(pace) = pacing {
            pace.outstanding -= report.drained_results;
        }

        // Live counts and peaks once, at frame end: producer drops and
        // both frame phases have all settled by this point.
        let renderer_facts = self.renderer.facts();
        self.peak_sections = self.peak_sections.max(renderer_facts.sections);
        self.peak_surfaces = self.peak_surfaces.max(renderer_facts.surfaces);
        self.peak_rids = self
            .peak_rids
            .max(renderer_facts.sections * RIDS_PER_SECTION);
        report
    }

    fn reclaim(&mut self, camera: CameraSection, report: &mut FrameReport) {
        // Phase one, reclamation, strictly before uploads: removals are
        // never starved by upload pressure and freed capacity precedes
        // new use. The candidate collection is bounded by the budget
        // plus one — one lookahead entry to report whether more
        // candidates remain — never by the held-section count.
        let reclamation_started = Instant::now();
        let candidates: Vec<SectionCoord> = self
            .renderer
            .sections_in_dimension_iter(camera.dimension)
            .filter(|coord| !section_in_view(camera, *coord))
            .take(DROP_BUDGET_SECTIONS + 1)
            .collect();
        let mut drop_budget = DROP_BUDGET_SECTIONS;
        for coord in candidates {
            if drop_budget == 0 {
                report.reclamation_pending = true;
                break;
            }
            if self.renderer.reclaim_section(coord) {
                drop_budget -= 1;
                report.reclaimed_sections += 1;
                self.reclaimed_sections += 1;
            }
        }
        self.upload_duration += reclamation_started.elapsed();
    }

    /// Session reset: cancel every queued worker job of the current
    /// epoch, drain and discard every already-published result (the
    /// worker's epoch filter runs at publication, so already-published
    /// results need this explicit drain), free every held section, and
    /// move to a strictly greater epoch. A closed worker is not an error
    /// here: `close` already discarded its queues, the drain observes
    /// `Closed` immediately, and the renderer reset still runs.
    pub(crate) fn reset(&mut self) {
        let retired = self.epoch;
        // Strictly monotonic epochs, never reused after the cancel
        // below: exhaustion of the u64 epoch space is unreachable by
        // construction (a reset every nanosecond would need centuries),
        // so the overflow panic mirrors the Go runtime's terminal
        // treatment of its epoch overflow rather than silently reusing
        // a cancelled epoch.
        self.epoch = self
            .epoch
            .checked_add(1)
            .expect("terrain epoch space exhausted");
        // Retire the old epoch: queued jobs are discarded now and any
        // in-flight job's result is discarded at publication. This
        // ignores the closed-worker error on purpose (see above).
        let _ = self.worker.cancel_pending(retired);
        while let Take::Output(prepared) = self.worker.try_take() {
            self.prepare_duration += prepared.prepare_duration;
            if let Ok(geometry) = &prepared.outcome {
                self.expanded_output_bytes += expanded_section_bytes(geometry) as u64;
            }
            self.uploads_discarded += 1;
        }
        self.renderer.reset();
        self.resets += 1;
    }

    /// The live section inventory in coordinate order, forwarded to the
    /// bridge's structural summary surface.
    pub(crate) fn section_summaries(&self) -> Vec<crate::terrain_resources::SectionSummary> {
        self.renderer.section_summaries()
    }

    /// The pilot-report accounting snapshot; see [`TerrainBudgetFacts`].
    pub(crate) fn facts(&self) -> TerrainBudgetFacts {
        let renderer_facts = self.renderer.facts();
        TerrainBudgetFacts {
            epoch: self.epoch,
            frames: self.frames,
            resets: self.resets,
            packed_input_bytes: self.packed_input_bytes,
            expanded_output_bytes: self.expanded_output_bytes,
            prepare_duration: self.prepare_duration,
            upload_duration: self.upload_duration,
            uploads_applied: self.uploads_applied,
            uploads_failed: self.uploads_failed,
            uploads_discarded: self.uploads_discarded,
            reclaimed_sections: self.reclaimed_sections,
            producer_drops_applied: self.producer_drops_applied,
            live_sections: renderer_facts.sections,
            live_surfaces: renderer_facts.surfaces,
            live_rids: renderer_facts.sections * RIDS_PER_SECTION,
            peak_sections: self.peak_sections,
            peak_surfaces: self.peak_surfaces,
            peak_rids: self.peak_rids,
        }
    }

    /// Test-only observable of the worker's queue state, so tests poll
    /// for structural facts (a fully drained or exactly-full queue)
    /// instead of timing.
    #[cfg(test)]
    pub(crate) fn worker_facts(&self) -> crate::mesh_worker::WorkerFacts {
        self.worker.facts()
    }
}
