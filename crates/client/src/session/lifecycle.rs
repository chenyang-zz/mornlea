use crate::contracts::{
    ClientError, ClientLimits, CloseReason, ConfirmedRevision, Connector, FamilyOperation,
    PreparationPort, RecordHeader, SessionEpoch, TransportPoll, TransportTicket,
};
use crate::input::InputAdmissionState;
use crate::preparation::InvalidationReport;
use crate::presentation::frame::{LifecycleRecord, LifecycleTransition};
use crate::presentation::{
    AcceptedObservation, AudioProjectionState, LifecycleProjectionState, ResourceKey,
};

fn release_known_transport(
    connector: &dyn Connector,
    ticket: TransportTicket,
) -> Result<(), ClientError> {
    match connector.close(ticket) {
        Err(ClientError::InvalidState)
            if matches!(
                connector.poll(ticket),
                TransportPoll::Closed(ClientError::InvalidState)
            ) =>
        {
            Ok(())
        }
        result => result,
    }
}

/// The core-owned resource keys in release order: consumers before
/// providers.
pub fn core_resource_order() -> Vec<ResourceKey> {
    vec![
        ResourceKey::InputJournal,
        ResourceKey::PreparationQueue,
        ResourceKey::PresentationFrames,
    ]
}

/// The `Open` projection of one fresh epoch: exactly one record at revision
/// zero under the checked core generation, naming the core-owned resource
/// order the epoch takes ownership of.
pub fn open_projection(epoch: SessionEpoch) -> Result<LifecycleRecord, ClientError> {
    let header = RecordHeader::try_new(
        epoch,
        ConfirmedRevision::new(0),
        None,
        FamilyOperation::Upsert,
    )?;
    LifecycleRecord::try_new(
        header,
        LifecycleTransition::Open,
        epoch.get(),
        core_resource_order(),
    )
}

/// The ordered reset projection of one dying epoch: `Reset` marks the epoch
/// turnover itself, then `Invalidate` releases the core-owned resources in
/// consumer-before-provider order.
pub fn reset_projection(
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
) -> Result<Vec<LifecycleRecord>, ClientError> {
    let header = RecordHeader::try_new(epoch, revision, None, FamilyOperation::Upsert)?;
    Ok(vec![
        LifecycleRecord::try_new(header, LifecycleTransition::Reset, epoch.get(), Vec::new())?,
        LifecycleRecord::try_new(
            header,
            LifecycleTransition::Invalidate,
            epoch.get(),
            core_resource_order(),
        )?,
    ])
}

/// The ordered terminal projection of one dying epoch under a local close:
/// `Close` ends the epoch, then `Invalidate` releases the core-owned
/// resources in consumer-before-provider order.
pub fn close_projection(
    epoch: SessionEpoch,
    revision: ConfirmedRevision,
) -> Result<Vec<LifecycleRecord>, ClientError> {
    let header = RecordHeader::try_new(epoch, revision, None, FamilyOperation::Upsert)?;
    Ok(vec![
        LifecycleRecord::try_new(header, LifecycleTransition::Close, epoch.get(), Vec::new())?,
        LifecycleRecord::try_new(
            header,
            LifecycleTransition::Invalidate,
            epoch.get(),
            core_resource_order(),
        )?,
    ])
}

pub struct LifecycleInvalidation<'a> {
    observations: &'a mut Vec<AcceptedObservation>,
    admission: &'a mut InputAdmissionState,
    audio: &'a mut AudioProjectionState,
    lifecycle: &'a mut LifecycleProjectionState,
}

impl<'a> LifecycleInvalidation<'a> {
    pub fn try_new(
        observations: &'a mut Vec<AcceptedObservation>,
        admission: &'a mut InputAdmissionState,
        audio: &'a mut AudioProjectionState,
        lifecycle: &'a mut LifecycleProjectionState,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            observations,
            admission,
            audio,
            lifecycle,
        })
    }
}

pub struct ResetOutcome {
    dying: SessionEpoch,
    records: Vec<LifecycleRecord>,
    preparation: InvalidationReport,
}

impl ResetOutcome {
    fn new(
        dying: SessionEpoch,
        records: Vec<LifecycleRecord>,
        preparation: InvalidationReport,
    ) -> Self {
        Self {
            dying,
            records,
            preparation,
        }
    }

    pub fn dying(&self) -> SessionEpoch {
        self.dying
    }

    pub fn records(&self) -> &[LifecycleRecord] {
        &self.records
    }

    pub fn preparation(&self) -> &InvalidationReport {
        &self.preparation
    }
}

struct Generation {
    epoch: SessionEpoch,
    ticket: Option<TransportTicket>,
    released: bool,
    terminal: Option<CloseReason>,
}

/// The repeatable lifecycle owner: the epoch authority and the reset and
/// local-close projections over the real epoch-scoped consumer owners.
pub struct LifecycleOwner {
    limits: ClientLimits,
    counter: u64,
    live: Option<Generation>,
}

impl LifecycleOwner {
    pub fn try_new(limits: ClientLimits) -> Result<Self, ClientError> {
        Self::try_new_after(0, limits)
    }

    /// Builds the owner naming the last epoch value already issued.
    pub fn try_new_after(counter: u64, limits: ClientLimits) -> Result<Self, ClientError> {
        Ok(Self {
            limits,
            counter,
            live: None,
        })
    }

    /// Checks the next epoch without acquiring or issuing ownership.
    pub fn next_epoch(&self) -> Result<SessionEpoch, ClientError> {
        SessionEpoch::try_new(self.counter.checked_add(1).ok_or(ClientError::Capacity)?)
    }

    pub fn epoch(&self) -> Option<SessionEpoch> {
        self.live.as_ref().map(|generation| generation.epoch)
    }

    pub fn terminal(&self) -> Option<&CloseReason> {
        self.live
            .as_ref()
            .and_then(|generation| generation.terminal.as_ref())
    }

    pub fn transport_released(&self) -> bool {
        self.live
            .as_ref()
            .is_none_or(|generation| generation.ticket.is_none() || generation.released)
    }

    /// Adopts one already-issued epoch as the live generation without a
    /// transport. The epoch must be strictly newer than everything this owner
    /// issued.
    pub fn adopt(
        &mut self,
        epoch: SessionEpoch,
        terminal: Option<CloseReason>,
    ) -> Result<(), ClientError> {
        if self.live.is_some() {
            return Err(ClientError::InvalidState);
        }
        if epoch.get() <= self.counter {
            return Err(ClientError::StaleEpoch);
        }
        self.counter = epoch.get();
        self.live = Some(Generation {
            epoch,
            ticket: None,
            released: false,
            terminal,
        });
        Ok(())
    }

    /// Opens the next epoch over an acquired transport ticket, rejecting if
    /// the dying epoch's pending lifecycle records are unconsumed.
    pub fn open(
        &mut self,
        ticket: TransportTicket,
        admission: &mut InputAdmissionState,
        lifecycle: &mut LifecycleProjectionState,
    ) -> Result<SessionEpoch, ClientError> {
        if self
            .live
            .as_ref()
            .is_some_and(|generation| generation.terminal.is_none())
        {
            return Err(ClientError::InvalidState);
        }
        if !lifecycle.pending().is_empty() {
            return Err(ClientError::InvalidState);
        }
        let epoch = self.issue()?;
        let open = open_projection(epoch)?;
        admission.reset_epoch(epoch, self.limits)?;
        *lifecycle = LifecycleProjectionState::try_new(epoch.get())?.with_pending(vec![open]);
        self.live = Some(Generation {
            epoch,
            ticket: Some(ticket),
            released: false,
            terminal: None,
        });
        Ok(epoch)
    }

    /// Stages `Reset` and `Invalidate` for the dying epoch, invalidates
    /// consumer owners and preparation work, and releases the transport once.
    pub fn reset(
        &mut self,
        epoch: SessionEpoch,
        connector: &dyn Connector,
        owners: LifecycleInvalidation<'_>,
        preparation: &mut dyn PreparationPort,
    ) -> Result<ResetOutcome, ClientError> {
        let (ticket, already_released) = {
            let generation = self.live.as_ref().ok_or(ClientError::InvalidState)?;
            if generation.epoch != epoch {
                return Err(ClientError::StaleEpoch);
            }
            if generation.terminal.is_some() {
                return Err(ClientError::Disconnected);
            }
            (generation.ticket, generation.released)
        };
        let records = reset_projection(epoch, ConfirmedRevision::new(0))?;
        if let Some(ticket) = ticket.filter(|_| !already_released) {
            release_known_transport(connector, ticket)?;
        }
        if let Some(generation) = self.live.as_mut() {
            generation.released = true;
        }
        self.stage_dying_records(owners, epoch, records.clone());
        let report = preparation.invalidate(epoch);
        self.live = None;
        Ok(ResetOutcome::new(epoch, records, report))
    }

    /// Stages `Close` and `Invalidate`, invalidates consumer owners, releases
    /// the transport once, and marks the generation terminal (idempotent).
    pub fn close(
        &mut self,
        epoch: SessionEpoch,
        connector: &dyn Connector,
        owners: LifecycleInvalidation<'_>,
        preparation: &mut dyn PreparationPort,
    ) -> Result<Vec<LifecycleRecord>, ClientError> {
        self.terminate(
            epoch,
            CloseReason::LocalClose,
            connector,
            owners,
            preparation,
        )
    }

    /// Ends one generation with its actual terminal reason. A refused
    /// transport release leaves the generation and consumer owners retryable.
    pub fn terminate(
        &mut self,
        epoch: SessionEpoch,
        reason: CloseReason,
        connector: &dyn Connector,
        owners: LifecycleInvalidation<'_>,
        preparation: &mut dyn PreparationPort,
    ) -> Result<Vec<LifecycleRecord>, ClientError> {
        let Some(generation) = self.live.as_mut() else {
            return Ok(Vec::new());
        };
        if generation.epoch != epoch {
            return Err(ClientError::StaleEpoch);
        }
        if generation.terminal.is_some() {
            return Ok(Vec::new());
        }
        let records = close_projection(epoch, ConfirmedRevision::new(0))?;
        if let Some(ticket) = generation.ticket.filter(|_| !generation.released) {
            release_known_transport(connector, ticket)?;
            generation.released = true;
        }
        generation.terminal = Some(reason);
        self.stage_dying_records(owners, epoch, records.clone());
        let _ = preparation.invalidate(epoch);
        Ok(records)
    }

    fn issue(&mut self) -> Result<SessionEpoch, ClientError> {
        let epoch = self.next_epoch()?;
        self.counter = epoch.get();
        Ok(epoch)
    }

    fn stage_dying_records(
        &mut self,
        owners: LifecycleInvalidation<'_>,
        epoch: SessionEpoch,
        records: Vec<LifecycleRecord>,
    ) {
        let LifecycleInvalidation {
            observations,
            admission,
            audio,
            lifecycle,
        } = owners;
        observations.clear();
        let _ = admission.reset_epoch(epoch, self.limits);
        *audio = AudioProjectionState::try_new()
            .expect("the fresh audio owner is the checked empty value");
        let generation = lifecycle.generation();
        let mut pending = lifecycle.pending().to_vec();
        pending.extend(records);
        *lifecycle = LifecycleProjectionState::try_new(generation)
            .expect("the checked lifecycle state")
            .with_pending(pending);
    }
}
