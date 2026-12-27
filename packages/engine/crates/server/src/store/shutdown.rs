use std::cell::{RefCell, RefMut};

use crate::core::contracts::{
    ActorPersistence, Clock, Deadline, DiskBackend, FlushReport, OwnedSnapshot, SaveAuthority,
    SaveBudget, SaveKey, SavePoll, SaveRequest, SaveScheduleReport, SaveTicket, ServerError,
    StoreHandle, SubmitSaveError,
};
use crate::core::state::AuthorityState;
use crate::store::scheduler::AutosaveScheduler;

const REENTERED: ServerError = ServerError::Internal {
    invariant: "shutdown store port reentered",
};

/// One autosave scheduler shared by the shutdown actor and store ports.
pub struct SharedScheduler<B: DiskBackend> {
    scheduler: RefCell<AutosaveScheduler<B>>,
}

impl<B: DiskBackend> SharedScheduler<B> {
    pub fn new(scheduler: AutosaveScheduler<B>) -> Self {
        Self {
            scheduler: RefCell::new(scheduler),
        }
    }

    pub fn into_inner(self) -> AutosaveScheduler<B> {
        self.scheduler.into_inner()
    }

    pub fn actors<'a>(&'a self, clock: &'a dyn Clock) -> SchedulerActors<'a, B> {
        SchedulerActors {
            scheduler: &self.scheduler,
            clock,
        }
    }

    pub fn store(&self) -> SchedulerStore<'_, B> {
        SchedulerStore {
            scheduler: &self.scheduler,
        }
    }
}

fn borrow<B: DiskBackend>(
    scheduler: &RefCell<AutosaveScheduler<B>>,
) -> Result<RefMut<'_, AutosaveScheduler<B>>, ServerError> {
    scheduler.try_borrow_mut().map_err(|_| REENTERED)
}

pub struct SchedulerActors<'a, B: DiskBackend> {
    scheduler: &'a RefCell<AutosaveScheduler<B>>,
    clock: &'a dyn Clock,
}

impl<B: DiskBackend> ActorPersistence for SchedulerActors<'_, B> {
    fn flush(&mut self, _family: SaveKey, _deadline: Deadline) -> Result<FlushReport, ServerError> {
        Err(ServerError::Internal {
            invariant: "actor flush requires the authority",
        })
    }

    fn flush_authority(
        &mut self,
        authority: &mut AuthorityState,
        family: SaveKey,
        deadline: Deadline,
    ) -> Result<FlushReport, ServerError> {
        borrow(self.scheduler)?.flush_family(deadline, authority, &family, self.clock)
    }
}

pub struct SchedulerStore<'a, B: DiskBackend> {
    scheduler: &'a RefCell<AutosaveScheduler<B>>,
}

impl<B: DiskBackend> StoreHandle for SchedulerStore<'_, B> {
    fn submit(&mut self, request: SaveRequest) -> Result<SaveTicket, SubmitSaveError> {
        match self.scheduler.try_borrow_mut() {
            Ok(mut scheduler) => scheduler.submit(request),
            Err(_) => Err(SubmitSaveError {
                error: REENTERED,
                request,
            }),
        }
    }

    fn poll(&mut self, ticket: SaveTicket) -> SavePoll {
        match self.scheduler.try_borrow_mut() {
            Ok(mut scheduler) => scheduler.poll(ticket),
            Err(_) => SavePoll::Pending,
        }
    }

    fn poll_tick(
        &mut self,
        tick: u64,
        budget: SaveBudget,
        authority: &mut dyn SaveAuthority,
    ) -> Result<SaveScheduleReport, ServerError> {
        borrow(self.scheduler)?.poll_tick(tick, budget, authority)
    }

    fn cancel_pending(&mut self) -> Result<Vec<OwnedSnapshot>, ServerError> {
        borrow(self.scheduler)?.cancel_pending()
    }

    fn flush(
        &mut self,
        deadline: Deadline,
        authority: &mut dyn SaveAuthority,
        clock: &dyn Clock,
    ) -> Result<FlushReport, ServerError> {
        borrow(self.scheduler)?.flush(deadline, authority, clock)
    }

    fn sync(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        borrow(self.scheduler)?.sync(deadline)
    }

    fn close(&mut self, deadline: Deadline) -> Result<(), ServerError> {
        borrow(self.scheduler)?.close(deadline)
    }
}
