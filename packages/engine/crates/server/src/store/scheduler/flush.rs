use super::*;

impl<B: DiskBackend> AutosaveScheduler<B> {
    pub(super) fn schedule_metadata(
        &mut self,
        tick: u64,
        authority: &mut dyn SaveAuthority,
    ) -> Result<(), ServerError> {
        if tick.is_multiple_of(self.config.autosave_interval) {
            self.metadata.pending = true;
        }
        if self.metadata.attempts != 0 && tick >= self.metadata.next_retry {
            self.metadata.pending = true;
        }
        if !self.metadata.pending || self.metadata.in_flight {
            return Ok(());
        }
        let snapshot = authority.try_metadata_snapshot().inspect_err(|error| {
            self.last_error = Some(*error);
        })?;
        if snapshot.revision <= self.metadata.committed {
            self.metadata.pending = false;
            return Ok(());
        }
        let sequence = snapshot.revision;
        if let Ok(ticket) = self.store.submit(SaveRequest {
            snapshots: vec![snapshot],
        }) {
            self.metadata.pending = false;
            self.metadata.in_flight = true;
            self.tracked.push(TrackedSubmit {
                ticket,
                kind: TrackedKind::Metadata { sequence },
            });
        }
        Ok(())
    }
    pub(super) fn flush_metadata(
        &mut self,
        deadline: Deadline,
        authority: &mut dyn SaveAuthority,
        clock: &dyn Clock,
        report: &mut FlushReport,
    ) -> Result<(), ServerError> {
        let snapshot = authority.try_metadata_snapshot().inspect_err(|error| {
            self.metadata.pending = true;
            self.last_error = Some(*error);
        })?;
        if snapshot.revision > self.metadata.committed {
            self.store.check_flush_deadline(deadline, clock)?;
            let sequence = snapshot.revision;
            let ticket = match self.store.submit(SaveRequest {
                snapshots: vec![snapshot],
            }) {
                Ok(ticket) => ticket,
                Err(refused) => {
                    self.metadata.pending = true;
                    self.last_error = Some(refused.error);
                    return Err(refused.error);
                }
            };
            self.metadata.in_flight = true;
            self.metadata.pending = false;
            self.tracked.push(TrackedSubmit {
                ticket,
                kind: TrackedKind::Metadata { sequence },
            });
            loop {
                self.store.check_flush_deadline(deadline, clock)?;
                self.store.poll_tick(0, SaveBudget::default(), authority)?;
                self.store.drive_workers();
                if let Some(error) =
                    self.drain_ready(authority, 0, &mut report.durable, &mut report.failed)
                {
                    return Err(error);
                }
                if !self.tracked.iter().any(|tracked| tracked.ticket == ticket) {
                    break;
                }
                self.store.wait_flush(deadline, clock)?;
            }
        }
        Ok(())
    }
    /// Flushes one save key for the shutdown family barrier, splitting mixed retry
    /// cohorts so no later family reaches the backend early. Returns once every
    /// tracked ticket has drained; metadata runs the final metadata barrier instead.
    pub fn flush_family(
        &mut self,
        deadline: Deadline,
        authority: &mut AuthorityState,
        family: &SaveKey,
        clock: &dyn Clock,
    ) -> Result<FlushReport, ServerError> {
        let mut report = FlushReport::default();
        if *family == SaveKey::Metadata {
            self.flush_metadata(deadline, authority, clock, &mut report)?;
            report.outstanding = self.tracked.len() + self.pending.len();
            return Ok(report);
        }
        let phase = flush_phase(family);
        let mut last_refusal: Option<ServerError> = None;
        loop {
            self.store.check_flush_deadline(deadline, clock)?;
            let selected = authority.select_family(family);
            let mut submitted = false;
            if !selected.is_empty() {
                match self.submit_prefix(SaveRequest {
                    snapshots: selected,
                }) {
                    Ok((ticket, tail)) => {
                        self.tracked.push(TrackedSubmit {
                            ticket,
                            kind: TrackedKind::Fresh,
                        });
                        submitted = true;
                        for snapshot in tail {
                            authority.return_dirty(snapshot);
                        }
                    }
                    Err(refused) => {
                        last_refusal = Some(refused.error);
                        for snapshot in refused.request.snapshots {
                            authority.return_dirty(snapshot);
                        }
                    }
                }
            }
            if self.dispatch_phase_retries(phase) {
                submitted = true;
            }
            self.store.poll_tick(0, SaveBudget::default(), authority)?;
            self.store.drive_workers();
            let durable_before_drain = report.durable;
            if let Some(error) =
                self.drain_ready(authority, 0, &mut report.durable, &mut report.failed)
            {
                return Err(error);
            }
            if self.tracked.is_empty() && !self.pending_in_phase(phase) {
                if !authority.has_pending_save(family) {
                    break;
                }
                if !submitted && report.durable == durable_before_drain {
                    return Err(last_refusal.unwrap_or(ServerError::Internal {
                        invariant: "flush stalled",
                    }));
                }
            }
            if self.store.is_background() {
                self.store.wait_flush(deadline, clock)?;
            }
        }
        report.outstanding = self.tracked.len() + self.pending.len();
        Ok(report)
    }
}
