use super::*;

impl<B: DiskBackend> StoreHandle for AutosaveScheduler<B> {
    fn submit(&mut self, request: SaveRequest) -> Result<SaveTicket, SubmitSaveError> {
        // Direct submissions bypass the scheduling layer: the caller owns the
        // ticket and polls it, exactly as with the mailbox itself.
        self.store.submit(request)
    }

    fn poll(&mut self, ticket: SaveTicket) -> SavePoll {
        self.store.poll(ticket)
    }

    fn poll_tick(
        &mut self,
        tick: u64,
        budget: SaveBudget,
        authority: &mut dyn SaveAuthority,
    ) -> Result<SaveScheduleReport, ServerError> {
        let mut urgent = 0usize;
        let mut autosave = 0usize;
        // Completions settle at the next tick start, before any new dispatch.
        let mut durable = 0usize;
        let mut failed = 0usize;
        let _ = self.drain_ready(authority, tick, &mut durable, &mut failed);
        let retry = self.dispatch_due_retries(tick);
        urgent += self.submit_fresh(authority.select(SaveMode::Urgent, budget), authority);
        if tick.is_multiple_of(self.config.autosave_interval) {
            self.autosave_active = true;
        }
        if self.autosave_active {
            autosave += self.submit_fresh(authority.select(SaveMode::All, budget), authority);
            let stats = authority.save_stats();
            if stats.dirty == 0 && stats.in_flight == 0 {
                self.autosave_active = false;
            }
        }
        self.schedule_metadata(tick, authority)?;
        // Hand queued jobs to idle slots without waiting for the background owner.
        self.store.poll_tick(tick, budget, authority)?;
        let stats = authority.save_stats();
        self.backpressured = next_backpressure(
            self.backpressured,
            stats.estimated_unsaved_bytes,
            self.config.unsaved_byte_ceiling,
        );
        Ok(SaveScheduleReport {
            urgent,
            autosave,
            retry,
            stats,
            backpressured: self.backpressured,
        })
    }

    fn cancel_pending(&mut self) -> Result<Vec<OwnedSnapshot>, ServerError> {
        // Only unstarted mailbox snapshots return here; scheduler cohorts and
        // tracked tickets stay owned until their completions drain.
        self.store.cancel_pending()
    }

    fn flush(
        &mut self,
        deadline: Deadline,
        authority: &mut dyn SaveAuthority,
        clock: &dyn Clock,
    ) -> Result<FlushReport, ServerError> {
        let mut report = FlushReport::default();
        let mut last_refusal: Option<ServerError> = None;
        // Dirty, pending and retry work drains first, in that order.
        loop {
            self.store.check_flush_deadline(deadline, clock)?;
            let selected = authority.select(SaveMode::All, SaveBudget::default());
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
            if self.dispatch_all_retries() {
                submitted = true;
            }
            // Hand queued jobs to idle worker slots; the tick argument is
            // unused by the mailbox, so the flush passes zero.
            self.store.poll_tick(0, SaveBudget::default(), authority)?;
            self.store.drive_workers();
            let durable_before_drain = report.durable;
            if let Some(error) =
                self.drain_ready(authority, 0, &mut report.durable, &mut report.failed)
            {
                return Err(error);
            }
            if self.tracked.is_empty() && self.pending.is_empty() {
                let stats = authority.save_stats();
                if stats.dirty == 0 && stats.in_flight == 0 {
                    break;
                }
                // A qualified ACK can make a newer dirty target eligible;
                // that progress permits another selection before a stall check.
                if !submitted && report.durable == durable_before_drain {
                    // The store refuses everything while nothing is in
                    // flight, so no progress is possible; report the refusal
                    // instead of spinning.
                    return Err(last_refusal.unwrap_or(ServerError::Internal {
                        invariant: "flush stalled",
                    }));
                }
            }
            if self.store.is_background() {
                self.store.wait_flush(deadline, clock)?;
            }
        }
        // The final metadata barrier runs after chunk work drains.
        self.flush_metadata(deadline, authority, clock, &mut report)?;
        report.outstanding = self.tracked.len() + self.pending.len();
        Ok(report)
    }

    fn sync(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.store.sync(deadline)
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        self.store.close(deadline)
    }
}
