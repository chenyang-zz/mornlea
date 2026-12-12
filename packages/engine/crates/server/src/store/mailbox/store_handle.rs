use super::*;

impl<B: DiskBackend> StoreHandle for StoreMailbox<B> {
    fn submit(&mut self, request: SaveRequest) -> Result<SaveTicket, SubmitSaveError> {
        if self.closed {
            return Err(SubmitSaveError {
                error: ServerError::InvalidState {
                    phase: ServerPhase::Closed,
                },
                request,
            });
        }
        let mut reservations = Vec::with_capacity(request.snapshots.len());
        for snapshot in &request.snapshots {
            match Self::reservation(snapshot) {
                Ok(reservation) => reservations.push(reservation),
                Err(error) => return Err(SubmitSaveError { error, request }),
            }
        }
        let occupancy =
            match self
                .limits
                .try_admit_reserved(&self.occupancy, &request, &reservations)
            {
                Ok(occupancy) => occupancy,
                Err(error) => return Err(SubmitSaveError { error, request }),
            };
        let ticket = match self.next_ticket() {
            Ok(ticket) => ticket,
            Err(error) => return Err(SubmitSaveError { error, request }),
        };
        self.occupancy = occupancy;
        self.queue.push_back(Job {
            ticket,
            request: Arc::new(request),
            reservations,
        });
        Ok(ticket)
    }

    fn poll(&mut self, ticket: SaveTicket) -> SavePoll {
        self.collect_ready();
        let Some(position) = self
            .completions
            .iter()
            .position(|stored| stored.ticket == ticket)
        else {
            return SavePoll::Pending;
        };
        let stored = self.completions.remove(position);
        self.release(&stored.completion.snapshots, &stored.reservations);
        SavePoll::Completed(stored.completion)
    }

    fn poll_tick(
        &mut self,
        _tick: u64,
        _budget: SaveBudget,
        authority: &mut dyn SaveAuthority,
    ) -> Result<SaveScheduleReport, ServerError> {
        if self.closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        // Tick-path work is a memory-only handoff; selection cadence and
        // backpressure belong to the scheduler node.
        self.collect_ready();
        self.dispatch();
        let stats = authority.save_stats();
        Ok(SaveScheduleReport {
            urgent: 0,
            autosave: 0,
            retry: 0,
            stats,
            backpressured: false,
        })
    }

    fn cancel_pending(&mut self) -> Result<Vec<OwnedSnapshot>, ServerError> {
        let mut cancelled = Vec::new();
        while let Some(job) = self.queue.pop_front() {
            let Job {
                ticket: _,
                request,
                reservations,
            } = job;
            self.release(&request.snapshots, &reservations);
            cancelled.extend(
                Arc::try_unwrap(request)
                    .expect("unstarted original owner")
                    .snapshots,
            );
        }
        // Worker-held and completed ownership stays store-held until poll;
        // only unstarted snapshots come back here.
        Ok(cancelled)
    }

    fn flush(
        &mut self,
        deadline: Deadline,
        authority: &mut dyn SaveAuthority,
        clock: &dyn Clock,
    ) -> Result<FlushReport, ServerError> {
        if self.closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        let mut report = FlushReport::default();
        if !self.is_background() {
            // Inline doubles keep virtual-clock ordering: all jobs execute
            // before completions are applied, with no host-time wait.
            while !self.queue.is_empty() || self.worker_jobs() > 0 {
                self.check_flush_deadline(deadline, clock)?;
                self.dispatch();
                self.drive_workers();
            }
            self.apply_ready(authority, &mut report);
            return Ok(report);
        }
        loop {
            self.check_flush_deadline(deadline, clock)?;
            self.dispatch();
            self.drive_workers();
            self.apply_ready(authority, &mut report);
            if self.queue.is_empty() && self.worker_jobs() == 0 {
                break;
            }
            self.wait_flush(deadline, clock)?;
        }
        report.outstanding = self.queued_jobs() + self.worker_jobs();
        Ok(report)
    }

    fn sync(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        if self.closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        match &mut self.owner {
            Owner::Inline { backend, .. } => backend.sync(),
            Owner::Background(owner) => owner.lifecycle(LifecycleKind::Sync, deadline),
        }
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        if self.closed {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closed,
            });
        }
        self.loads_frozen = true;
        self.loads.collect();
        if self.loads.retained() {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closing,
            });
        }
        match &mut self.owner {
            Owner::Inline { backend, .. } => backend.close()?,
            Owner::Background(owner) => owner.lifecycle(LifecycleKind::Close, deadline)?,
        }
        self.closed = true;
        Ok(())
    }
}
impl<B: DiskBackend> PlayerLoadPort for StoreMailbox<B> {
    fn start(&mut self, player: PlayerId, deadline: Deadline) -> Result<LoginTicket, ServerError> {
        self.check_load_admission()?;
        self.loads.start_player(player, deadline)
    }
    fn poll(&mut self, ticket: LoginTicket) -> LoadPoll {
        self.loads.poll_player(ticket)
    }
    fn cancel(&mut self, ticket: LoginTicket) -> Result<(), ServerError> {
        self.loads.cancel_player(ticket);
        Ok(())
    }
}
impl<B: DiskBackend> ChunkLoadPort for StoreMailbox<B> {
    fn start_chunk(
        &mut self,
        key: ChunkKey,
        generation: u64,
        deadline: Deadline,
    ) -> Result<ChunkRequestId, ServerError> {
        self.check_load_admission()?;
        self.loads.start_chunk(key, generation, deadline)
    }
    fn poll_chunk(&mut self, request: ChunkRequestId) -> ChunkLoadPoll {
        self.loads.poll_chunk(request)
    }
    fn cancel_chunk(&mut self, request: ChunkRequestId) -> Result<(), ServerError> {
        self.loads.cancel_chunk(request);
        Ok(())
    }
}
