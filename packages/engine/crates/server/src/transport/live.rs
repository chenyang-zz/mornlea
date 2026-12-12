//! Bounded login ownership over borrowed authority and its existing load owner.
//!
//! The runtime retains ticks, shutdown and storage lifecycle. This driver owns
//! only uncommitted login aliases; validated bodies move directly into authority.

use super::common::{MAX_PENDING_LOGINS, TransportAuthority, TransportSessionPort};
use crate::contracts::{
    CloseReason, Deadline, LoadPoll, LoginPoll, LoginTicket, Operation, PlayerLoadPort,
    PublicationPort, Resource, ServerError, ServerPhase, SessionKey, SessionPhase, StorageFailure,
    SubmissionReceipt, TickPublication, TransportKind,
};
use crate::core::publication::{EnqueueOutcome, PreparedFrame, PreparedPublicationPort};
use crate::state::AuthorityState;
use domain::PlayerId;
use protocol::{
    AdmittedLogin, LOGIN_INTERNAL_ERROR, LOGIN_PLAYER_DATA_CORRUPT, LOGIN_STORE_UNAVAILABLE,
    LoginSuccess, PlayIntent, ServerPacket,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum State {
    Loading,
    Ready,
    Cancelled,
}
#[derive(Clone, Copy)]
struct Record {
    session: SessionKey,
    player: PlayerId,
    state: State,
    // Logical login aliases never substitute for a provider load identity.
    load_ticket: Option<LoginTicket>,
}

/// Retains at most sixteen uncommitted aliases, including refused cancellation.
#[derive(Default)]
pub struct LoginDriver {
    records: BTreeMap<LoginTicket, Record>,
    stopped: bool,
    next_owned_ticket: u64,
    last_cancellation_error: Option<ServerError>,
}
impl LoginDriver {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn pending(&self) -> usize {
        self.records.len()
    }
    pub fn stop_new(&mut self) {
        self.stopped = true;
    }
    /// Borrows all three owners for one bounded transport operation.
    pub fn bind<'a>(
        &'a mut self,
        authority: &'a mut AuthorityState,
        loads: &'a mut dyn PlayerLoadPort,
    ) -> LiveEndpoint<'a> {
        LiveEndpoint {
            driver: self,
            authority,
            loads,
        }
    }
    /// Stops admission and visits each original alias once in ticket order.
    /// Independent successes remain removed even when an earlier cancel refuses.
    pub fn cancel_pending(
        &mut self,
        authority: &mut AuthorityState,
        loads: &mut dyn PlayerLoadPort,
    ) -> Result<usize, ServerError> {
        self.stop_new();
        let tickets: Vec<_> = self.records.keys().copied().collect();
        let mut removed = 0;
        let mut first_error = None;
        for ticket in tickets {
            match self.cancel(ticket, authority, loads) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(removed),
        }
    }
    fn cancel(
        &mut self,
        ticket: LoginTicket,
        authority: &mut AuthorityState,
        loads: &mut dyn PlayerLoadPort,
    ) -> Result<bool, ServerError> {
        let Some(record) = self.records.get_mut(&ticket) else {
            return Ok(false);
        };
        // Retirement releases player capacity once; a retained alias still fences
        // a late load result until the same owner accepts cancellation.
        if authority
            .session(record.session)
            .is_some_and(|facts| facts.phase == SessionPhase::Prepared)
        {
            let _ = authority.close_session(record.session, CloseReason::PeerGone);
        }
        record.state = State::Cancelled;
        match record
            .load_ticket
            .map_or(Ok(()), |original| loads.cancel(original))
        {
            Ok(()) => {
                self.records.remove(&ticket);
                Ok(true)
            }
            Err(error) => {
                self.last_cancellation_error = Some(error);
                Err(error)
            }
        }
    }
}

/// Session/login/publication access without borrowing runtime lifecycle ownership.
pub struct LiveEndpoint<'a> {
    driver: &'a mut LoginDriver,
    authority: &'a mut AuthorityState,
    loads: &'a mut dyn PlayerLoadPort,
}
impl TransportSessionPort for LiveEndpoint<'_> {
    fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        self.authority.submit(session, intent)
    }
    fn close_session(
        &mut self,
        session: SessionKey,
        reason: CloseReason,
    ) -> Result<(), ServerError> {
        self.authority.close_session(session, reason)
    }
}
// Borrowed delivery forwards owners directly; the endpoint retains no queue.
impl PreparedPublicationPort for LiveEndpoint<'_> {
    fn enqueue_prepared(
        &mut self,
        session: SessionKey,
        frame: PreparedFrame,
    ) -> Result<EnqueueOutcome, ServerError> {
        self.authority.enqueue_prepared(session, frame)
    }
    fn take_prepared_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<PreparedFrame>, ServerError> {
        self.authority
            .take_prepared_outbox(session, max_frames, max_bytes)
    }
}
impl PublicationPort for LiveEndpoint<'_> {
    fn publish(&mut self, publication: TickPublication) -> Result<(), ServerError> {
        self.authority.publish(publication)
    }
    fn take_outbox(
        &mut self,
        session: SessionKey,
        max_frames: usize,
        max_bytes: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError> {
        self.authority.take_outbox(session, max_frames, max_bytes)
    }
    fn close_outbox(&mut self, session: SessionKey, reason: CloseReason) {
        self.authority.close_outbox(session, reason)
    }
}
impl TransportAuthority for LiveEndpoint<'_> {
    fn begin_login(
        &mut self,
        login: AdmittedLogin,
        kind: TransportKind,
        deadline: Deadline,
    ) -> Result<LoginTicket, ServerError> {
        if self.driver.stopped {
            return Err(ServerError::InvalidState {
                phase: ServerPhase::Closing,
            });
        }
        if self.driver.pending() == MAX_PENDING_LOGINS {
            return Err(ServerError::Capacity {
                resource: Resource::PendingLogins,
                limit: MAX_PENDING_LOGINS,
                observed: MAX_PENDING_LOGINS + 1,
            });
        }
        let player = login.player_id();
        let logical = if self.authority.player_persistence_enabled() {
            let raw =
                self.driver
                    .next_owned_ticket
                    .checked_add(1)
                    .ok_or(ServerError::Internal {
                        invariant: "logical login ticket space",
                    })?;
            let ticket = LoginTicket::try_from_raw(raw)?;
            if self.driver.records.contains_key(&ticket) {
                return Err(ServerError::Internal {
                    invariant: "logical login ticket identity",
                });
            }
            Some(ticket)
        } else {
            None
        };
        let session = self.authority.prepare(login, kind)?;
        if let Some(ticket) = logical {
            let cached = match self.authority.prepare_player_cache(session) {
                Ok(cached) => cached,
                Err(error) => {
                    let _ = self.authority.close_session(session, CloseReason::PeerGone);
                    return Err(error);
                }
            };
            if cached {
                self.driver.next_owned_ticket = ticket.get();
                self.driver.records.insert(
                    ticket,
                    Record {
                        session,
                        player,
                        state: State::Ready,
                        load_ticket: None,
                    },
                );
                return Ok(ticket);
            }
        }
        let original = match self.loads.start(player, deadline) {
            Ok(ticket) => ticket,
            Err(error) => {
                let _ = self.authority.close_session(session, CloseReason::PeerGone);
                return Err(error);
            }
        };
        if self
            .driver
            .records
            .values()
            .any(|record| record.load_ticket == Some(original))
        {
            // A repeated identity cannot overwrite or cancel the older owner.
            let _ = self.authority.close_session(session, CloseReason::PeerGone);
            return Err(ServerError::Internal {
                invariant: "login load ticket identity",
            });
        }
        let ticket = logical.unwrap_or(original);
        if logical.is_some() {
            self.driver.next_owned_ticket = ticket.get();
        }
        self.driver.records.insert(
            ticket,
            Record {
                session,
                player,
                state: State::Loading,
                load_ticket: Some(original),
            },
        );
        Ok(ticket)
    }
    fn poll_login(&mut self, ticket: LoginTicket) -> LoginPoll {
        let Some(record) = self.driver.records.get(&ticket).copied() else {
            return LoginPoll::Pending;
        };
        match record.state {
            State::Cancelled => {
                let _ = self.driver.cancel(ticket, self.authority, self.loads);
                return LoginPoll::Pending;
            }
            State::Ready => return ready(record, self.world_seed()),
            State::Loading => {}
        }
        let error = match self
            .loads
            .poll(record.load_ticket.expect("loading provider identity"))
        {
            LoadPoll::Pending => return LoginPoll::Pending,
            LoadPoll::Loaded(stored) => match self.authority.install(record.session, stored) {
                Ok(()) => {
                    self.driver
                        .records
                        .get_mut(&ticket)
                        .expect("owned login alias")
                        .state = State::Ready;
                    return ready(record, self.world_seed());
                }
                Err(error) => error,
            },
            LoadPoll::Failed(error) => error,
        };
        self.driver.records.remove(&ticket);
        let _ = self
            .authority
            .close_session(record.session, CloseReason::PeerGone);
        LoginPoll::Failed {
            error,
            reject: reject(error),
        }
    }
    fn commit_login(&mut self, ticket: LoginTicket) -> Result<SessionKey, ServerError> {
        let record = self
            .driver
            .records
            .get(&ticket)
            .filter(|record| matches!(record.state, State::Ready))
            .ok_or(ServerError::InvalidInput {
                field: "login_ticket",
            })?;
        let session = record.session;
        self.authority.activate(session)?;
        self.driver.records.remove(&ticket);
        Ok(session)
    }
    fn cancel_login(&mut self, ticket: LoginTicket) {
        let _ = self.driver.cancel(ticket, self.authority, self.loads);
    }
    fn world_seed(&self) -> i64 {
        self.authority.world_seed()
    }
}
fn ready(record: Record, seed: i64) -> LoginPoll {
    LoginPoll::Ready {
        session: record.session,
        success: ServerPacket::LoginSuccess(LoginSuccess::new(record.player, seed as u64)),
    }
}
fn reject(error: ServerError) -> u8 {
    match error {
        ServerError::Io {
            operation: Operation::Load,
            kind: std::io::ErrorKind::InvalidData,
        }
        | ServerError::InvalidInput { .. }
        | ServerError::Storage {
            family: "player",
            kind: StorageFailure::Corrupt | StorageFailure::FutureVersion,
        } => LOGIN_PLAYER_DATA_CORRUPT,
        ServerError::Timeout {
            operation: Operation::Load,
        }
        | ServerError::Io { .. } => LOGIN_STORE_UNAVAILABLE,
        _ => LOGIN_INTERNAL_ERROR,
    }
}

#[cfg(test)]
mod tests;
