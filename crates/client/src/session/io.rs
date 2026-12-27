use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use protocol::{MAX_FRAME_BYTES, ProtocolError, read_frame_ref};

use crate::contracts::{
    ClientError, ClientIdentity, ClientLimits, ClientWorkBudget, Connector, Endpoint,
    TransportLaunch, TransportPoll, TransportTicket,
};

mod tcp;
#[cfg(test)]
use tcp::bind_socket;

const MAX_BODY: usize = MAX_FRAME_BYTES as usize;

const RECEIVE_STAGING_MAX: usize = 2 * (5 + MAX_BODY);

const TCP_PARK: Duration = Duration::from_millis(5);

const TCP_READ_CHUNK: usize = 64 * 1024;

enum Scan {
    Complete(usize),
    NeedMore,
    Failed(ClientError),
}

fn scan_complete_frame(buffer: &[u8]) -> Scan {
    match read_frame_ref(buffer) {
        Ok(frame) => Scan::Complete(frame.consumed),
        Err(ProtocolError::Truncated) => Scan::NeedMore,
        Err(ProtocolError::FrameTooLarge) => Scan::Failed(ClientError::Capacity),
        Err(_) => Scan::Failed(ClientError::InvalidInput),
    }
}

struct ConnectionState {
    connected: bool,
    connected_reported: bool,
    inbound: VecDeque<Vec<u8>>,
    inbound_bytes: usize,
    outbound: VecDeque<Vec<u8>>,
    outbound_bytes: usize,
    outbound_cursor: usize,
    receive: Vec<u8>,
    receive_cursor: usize,
    failure: Option<ClientError>,
    closed: bool,
}

impl ConnectionState {
    fn new() -> Self {
        Self {
            connected: false,
            connected_reported: false,
            inbound: VecDeque::new(),
            inbound_bytes: 0,
            outbound: VecDeque::new(),
            outbound_bytes: 0,
            outbound_cursor: 0,
            receive: Vec::new(),
            receive_cursor: 0,
            failure: None,
            closed: false,
        }
    }

    fn staging_room(&self) -> usize {
        RECEIVE_STAGING_MAX - (self.receive.len() - self.receive_cursor)
    }

    fn admit_staged(&mut self, limits: &ClientLimits) -> Result<(), ClientError> {
        while self.receive_cursor < self.receive.len() {
            let unread = &self.receive[self.receive_cursor..];
            match scan_complete_frame(unread) {
                Scan::NeedMore => return Ok(()),
                Scan::Failed(error) => {
                    self.failure = Some(error);
                    return Err(error);
                }
                Scan::Complete(total) => {
                    if self.inbound.len() + 1 > limits.inbound_observations()
                        || self.inbound_bytes + total > limits.inbound_bytes()
                    {
                        return Err(ClientError::Capacity);
                    }
                    self.inbound.push_back(unread[..total].to_vec());
                    self.receive_cursor += total;
                    self.inbound_bytes += total;
                }
            }
        }
        self.receive.clear();
        self.receive_cursor = 0;
        Ok(())
    }

    fn reserve_outbound(&mut self, limits: &ClientLimits, frame: &[u8]) -> Result<(), ClientError> {
        if self.outbound.len() + 1 > limits.outbound_commands()
            || self.outbound_bytes + frame.len() > limits.outbound_bytes()
        {
            return Err(ClientError::Capacity);
        }
        self.outbound_bytes += frame.len();
        self.outbound.push_back(frame.to_vec());
        Ok(())
    }
}

fn feed_receive(
    state: &mut ConnectionState,
    limits: &ClientLimits,
    input: &[u8],
) -> Result<usize, ClientError> {
    if let Some(error) = state.failure {
        return Err(error);
    }
    let staged = state.staging_room().min(input.len());
    if state.receive_cursor != 0
        && state.receive.len() + staged > state.receive.capacity().min(RECEIVE_STAGING_MAX)
    {
        state.receive.drain(..state.receive_cursor);
        state.receive_cursor = 0;
    }
    state.receive.extend_from_slice(&input[..staged]);
    state.admit_staged(limits).map(|()| staged)
}

fn poll_state(state: &mut ConnectionState, limits: ClientLimits) -> TransportPoll {
    let _ = state.admit_staged(&limits);
    if let Some(frame) = state.inbound.pop_front() {
        state.inbound_bytes -= frame.len();
        return TransportPoll::Frame(frame);
    }
    if let Some(error) = state.failure {
        return TransportPoll::Closed(error);
    }
    if state.connected && !state.connected_reported {
        state.connected_reported = true;
        return TransportPoll::Connected;
    }
    TransportPoll::Pending
}

/// Drains at most `work.messages()` complete frames per call, stopping on
/// idle/connected and surfacing a closed transport's typed error.
pub fn drain_frames(
    connector: &dyn Connector,
    ticket: TransportTicket,
    work: ClientWorkBudget,
) -> Result<Vec<Vec<u8>>, ClientError> {
    if usize::from(work.messages()) > usize::from(ClientWorkBudget::MAX_PER_STEP) {
        return Err(ClientError::Capacity);
    }
    let mut drained = Vec::new();
    while drained.len() < usize::from(work.messages()) {
        match connector.poll(ticket) {
            TransportPoll::Frame(bytes) => drained.push(bytes),
            TransportPoll::Pending | TransportPoll::Connected => break,
            TransportPoll::Closed(error) => return Err(error),
        }
    }
    Ok(drained)
}

struct MemoryShared {
    limits: ClientLimits,
    launch: Mutex<TransportLaunch>,
    slots: Mutex<BTreeMap<u64, ConnectionState>>,
    current: Mutex<u64>,
}

/// The bounded in-process Memory transport capability.
pub struct MemoryConnector {
    connector_id: NonZeroU64,
    shared: Arc<MemoryShared>,
}

pub struct MemoryPeer {
    shared: Arc<MemoryShared>,
}

impl MemoryConnector {
    /// Builds the capability and its peer under one connector id.
    pub fn pair(limits: ClientLimits, connector_id: NonZeroU64) -> (Arc<Self>, MemoryPeer) {
        let connector = Arc::new(Self {
            connector_id,
            shared: Arc::new(MemoryShared {
                limits,
                launch: Mutex::new(TransportLaunch::new()),
                slots: Mutex::new(BTreeMap::new()),
                current: Mutex::new(0),
            }),
        });
        let peer = MemoryPeer {
            shared: Arc::clone(&connector.shared),
        };
        (connector, peer)
    }

    fn with_state<T>(
        &self,
        ticket: TransportTicket,
        on_state: impl FnOnce(&mut ConnectionState, ClientLimits) -> T,
    ) -> Result<T, ClientError> {
        if ticket.connector_id() != self.connector_id {
            return Err(ClientError::InvalidState);
        }
        let mut slots = self.shared.slots.lock().expect("memory slot mutex");
        let Some(state) = slots.get_mut(&ticket.generation().get()) else {
            return Err(ClientError::InvalidState);
        };
        Ok(on_state(state, self.shared.limits))
    }
}

impl Connector for MemoryConnector {
    fn try_connect(
        &self,
        endpoint: &Endpoint,
        _identity: &ClientIdentity,
    ) -> Result<TransportTicket, ClientError> {
        match endpoint {
            Endpoint::Memory { .. } => {}
            Endpoint::Tcp(_) => return Err(ClientError::InvalidInput),
        }
        let generation = self
            .shared
            .launch
            .lock()
            .expect("memory launch mutex")
            .advance()?;
        let mut state = ConnectionState::new();
        state.connected = true;
        let mut slots = self.shared.slots.lock().expect("memory slot mutex");
        slots.insert(generation.get(), state);
        drop(slots);
        *self.shared.current.lock().expect("memory current mutex") = generation.get();
        TransportTicket::try_new(self.connector_id, generation)
    }

    fn poll(&self, ticket: TransportTicket) -> TransportPoll {
        self.with_state(ticket, poll_state)
            .unwrap_or(TransportPoll::Closed(ClientError::InvalidState))
    }

    fn try_send(&self, ticket: TransportTicket, frame: &[u8]) -> Result<(), ClientError> {
        self.with_state(ticket, |state, limits| {
            if let Some(error) = state.failure {
                return Err(error);
            }
            match scan_complete_frame(frame) {
                Scan::Complete(total) if total == frame.len() => {}
                Scan::Failed(error) => return Err(error),
                Scan::Complete(_) | Scan::NeedMore => return Err(ClientError::InvalidInput),
            }
            state.reserve_outbound(&limits, frame)
        })?
    }

    fn close(&self, ticket: TransportTicket) -> Result<(), ClientError> {
        if ticket.connector_id() != self.connector_id {
            return Err(ClientError::InvalidState);
        }
        self.shared
            .slots
            .lock()
            .expect("memory slot mutex")
            .remove(&ticket.generation().get())
            .ok_or(ClientError::InvalidState)?;
        Ok(())
    }
}

impl MemoryPeer {
    /// Delivers raw receive bytes to the current launch generation. The
    /// return contract is `feed_receive`'s: `Ok(consumed)` with a possible
    /// unconsumed tail at the staging ceiling, `Err(Capacity)` when a
    /// complete frame is retained unadmitted, and any other error as the
    /// sticky receive failure.
    pub fn feed(&self, bytes: &[u8]) -> Result<usize, ClientError> {
        let current = *self.shared.current.lock().expect("memory current mutex");
        let mut slots = self.shared.slots.lock().expect("memory slot mutex");
        let Some(state) = slots.get_mut(&current) else {
            return Err(ClientError::InvalidState);
        };
        let limits = self.shared.limits;
        feed_receive(state, &limits, bytes)
    }

    pub fn sent_depth(&self) -> usize {
        let current = *self.shared.current.lock().expect("memory current mutex");
        let slots = self.shared.slots.lock().expect("memory slot mutex");
        slots.get(&current).map_or(0, |state| state.outbound.len())
    }

    /// Takes every queued outbound record in FIFO order, releasing its charge
    /// the way a far-end socket read does.
    pub fn drain_sent(&self) -> Vec<Vec<u8>> {
        let current = *self.shared.current.lock().expect("memory current mutex");
        let mut slots = self.shared.slots.lock().expect("memory slot mutex");
        let Some(state) = slots.get_mut(&current) else {
            return Vec::new();
        };
        let drained: Vec<Vec<u8>> = state.outbound.drain(..).collect();
        state.outbound_bytes = 0;
        state.outbound_cursor = 0;
        drained
    }
}

struct TcpShared {
    socket: Mutex<Option<Arc<TcpStream>>>,
    state: Mutex<ConnectionState>,
    wake: Condvar,
}

/// The numeric-IP TCP transport capability.
pub struct TcpConnector {
    connector_id: NonZeroU64,
    limits: ClientLimits,
    connect_wait: Duration,
    inner: Mutex<TcpInner>,
    alive: Arc<AtomicBool>,
}

struct TcpInner {
    launch: TransportLaunch,
    connections: BTreeMap<u64, Arc<TcpShared>>,
}

#[cfg(test)]
mod tests;
