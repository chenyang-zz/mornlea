use super::*;

impl TerrainBudgetStage {
    pub(crate) fn new(renderer: TerrainRenderer) -> Result<Self, u32> {
        let worker = MeshWorker::new()?;
        Ok(Self::from_parts(worker, renderer))
    }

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

    pub(crate) fn submit(
        &mut self,
        id: SectionId,
        batch: impl Into<crate::quad_decode::SectionQuadBatch>,
    ) -> Submit {
        let batch = batch.into();
        let packed_bytes = batch.byte_len() as u64;
        match self.worker.try_submit(self.epoch, id, batch) {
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

    pub(crate) fn drop_section(&mut self, id: SectionId) -> Result<(), u32> {
        let applied = self.renderer.drop_section(id);
        if applied.is_ok() {
            self.producer_drops_applied += 1;
        }
        applied
    }

    pub(crate) fn upsert_immediate(
        &mut self,
        camera: CameraSection,
        id: SectionId,
        batch: &crate::quad_decode::SectionQuadBatch,
    ) -> ImmediateOutcome {
        if !section_in_view(camera, SectionCoord::of(id)) {
            self.uploads_discarded += 1;
            return ImmediateOutcome::Discarded;
        }
        self.packed_input_bytes += batch.byte_len() as u64;
        let started = Instant::now();
        let decoded = crate::quad_decode::decode_section_batch(batch);
        self.prepare_duration += started.elapsed();
        let Ok(geometry) = decoded else {
            self.uploads_discarded += 1;
            return ImmediateOutcome::Discarded;
        };
        self.expanded_output_bytes += expanded_section_bytes(&geometry) as u64;
        let upload_started = Instant::now();
        let result = self.renderer.upsert_section(id, &geometry);
        self.upload_duration += upload_started.elapsed();
        match result {
            Ok(()) => {
                self.uploads_applied += 1;
                let facts = self.renderer.facts();
                self.peak_sections = self.peak_sections.max(facts.sections);
                self.peak_surfaces = self.peak_surfaces.max(facts.surfaces);
                self.peak_rids = self.peak_rids.max(facts.sections * RIDS_PER_SECTION);
                ImmediateOutcome::Applied
            }
            Err(_) => {
                self.uploads_failed += 1;
                ImmediateOutcome::Failed
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn frame(&mut self, camera: CameraSection) -> FrameReport {
        self.frame_if(camera, None, |_| true)
    }

    pub(crate) fn frame_if(
        &mut self,
        camera: CameraSection,
        mut pacing: Option<&mut UploadPacing>,
        mut current: impl FnMut(SectionId) -> bool,
    ) -> FrameReport {
        self.frames += 1;
        let mut report = FrameReport::default();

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

        let upload_started = Instant::now();
        let software_terrain = self.renderer.is_software();
        let slice = pacing.as_ref().map(|pace| pace.slice_for(software_terrain));
        while drain_budget > 0 {
            if report.drained_results > 0
                && slice.is_some_and(|budget| upload_started.elapsed() >= budget)
            {
                break;
            }
            let prepared = match self.worker.try_take() {
                Take::Output(prepared) => prepared,
                Take::Empty | Take::Closed => break,
            };
            drain_budget -= 1;
            report.drained_results += 1;
            let crate::mesh_worker::PreparedSection {
                epoch,
                id,
                #[cfg(test)]
                    input_quads: _,
                input_bytes: _,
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
                            self.uploads_failed += 1;
                            report.uploads_failed += 1;
                        }
                    }
                }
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

        let renderer_facts = self.renderer.facts();
        self.peak_sections = self.peak_sections.max(renderer_facts.sections);
        self.peak_surfaces = self.peak_surfaces.max(renderer_facts.surfaces);
        self.peak_rids = self
            .peak_rids
            .max(renderer_facts.sections * RIDS_PER_SECTION);
        report
    }

    fn reclaim(&mut self, camera: CameraSection, report: &mut FrameReport) {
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

    pub(crate) fn reset(&mut self) {
        let retired = self.epoch;
        self.epoch = self
            .epoch
            .checked_add(1)
            .expect("terrain epoch space exhausted");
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

    #[cfg(test)]
    pub(crate) fn section_summaries(&self) -> Vec<crate::terrain_resources::SectionSummary> {
        self.renderer.section_summaries()
    }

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

    #[cfg(test)]
    pub(crate) fn worker_facts(&self) -> crate::mesh_worker::WorkerFacts {
        self.worker.facts()
    }
}
