use super::*;

impl TcpConnector {
    /// Builds the capability under one connector id with the bounded dial
    /// wait its workers use. The wait bounds each connection attempt; it
    /// never bounds or delays a core step, which sees only the queued state.
    pub fn new(
        connector_id: NonZeroU64,
        limits: ClientLimits,
        connect_wait: Duration,
    ) -> Result<Self, ClientError> {
        if connect_wait.is_zero() {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            connector_id,
            limits,
            connect_wait,
            inner: Mutex::new(TcpInner {
                launch: TransportLaunch::new(),
                connections: BTreeMap::new(),
            }),
            alive: Arc::new(AtomicBool::new(true)),
        })
    }

    /// The shared state of one ticket's launch generation, or the typed
    /// invalid-state rejection for a foreign or released ticket.
    fn lookup(&self, ticket: TransportTicket) -> Result<Arc<TcpShared>, ClientError> {
        if ticket.connector_id() != self.connector_id {
            return Err(ClientError::InvalidState);
        }
        self.inner
            .lock()
            .expect("tcp inner mutex")
            .connections
            .get(&ticket.generation().get())
            .cloned()
            .ok_or(ClientError::InvalidState)
    }
}

impl Connector for TcpConnector {
    fn try_connect(
        &self,
        endpoint: &Endpoint,
        _identity: &ClientIdentity,
    ) -> Result<TransportTicket, ClientError> {
        // Only the resolved numeric-IP endpoint is this capability's
        // transport; a memory endpoint belongs to the registry's memory
        // connector and is refused here rather than misrouted.
        let Endpoint::Tcp(address) = endpoint else {
            return Err(ClientError::InvalidInput);
        };
        let mut inner = self.inner.lock().expect("tcp inner mutex");
        let generation = inner.launch.advance()?;
        let shared = Arc::new(TcpShared {
            socket: Mutex::new(None),
            state: Mutex::new(ConnectionState::new()),
            wake: Condvar::new(),
        });
        inner
            .connections
            .insert(generation.get(), Arc::clone(&shared));
        drop(inner);
        // The worker owns every network wait; the ticket returns before the
        // dial completes, which is the frozen nonblocking connect contract.
        let spawned = thread::Builder::new()
            .name(format!("mornlea-client-tcp-{}", generation.get()))
            .spawn({
                let shared = Arc::clone(&shared);
                let alive = Arc::clone(&self.alive);
                let limits = self.limits;
                let connect_wait = self.connect_wait;
                let address = *address;
                move || tcp_worker(address, shared, limits, connect_wait, alive)
            });
        if spawned.is_err() {
            // A worker that never launched is an internal resource failure:
            // the ticket is withdrawn before it is ever returned.
            self.inner
                .lock()
                .expect("tcp inner mutex")
                .connections
                .remove(&generation.get());
            return Err(ClientError::Internal);
        }
        TransportTicket::try_new(self.connector_id, generation)
    }

    fn poll(&self, ticket: TransportTicket) -> TransportPoll {
        let Ok(shared) = self.lookup(ticket) else {
            return TransportPoll::Closed(ClientError::InvalidState);
        };
        let mut state = shared.state.lock().expect("tcp state mutex");
        if state.closed {
            return TransportPoll::Closed(ClientError::InvalidState);
        }
        poll_state(&mut state, self.limits)
    }

    fn try_send(&self, ticket: TransportTicket, frame: &[u8]) -> Result<(), ClientError> {
        let shared = self.lookup(ticket)?;
        let reserved = {
            let mut state = shared.state.lock().expect("tcp state mutex");
            if state.closed {
                return Err(ClientError::InvalidState);
            }
            if let Some(error) = state.failure {
                return Err(error);
            }
            match scan_complete_frame(frame) {
                Scan::Complete(total) if total == frame.len() => {}
                Scan::Failed(error) => return Err(error),
                Scan::Complete(_) | Scan::NeedMore => return Err(ClientError::InvalidInput),
            }
            state.reserve_outbound(&self.limits, frame)
        };
        // Wake the worker so the queued head is written without waiting out
        // the current bounded park.
        shared.wake.notify_all();
        reserved
    }

    fn close(&self, ticket: TransportTicket) -> Result<(), ClientError> {
        if ticket.connector_id() != self.connector_id {
            return Err(ClientError::InvalidState);
        }
        let mut inner = self.inner.lock().expect("tcp inner mutex");
        let shared = inner
            .connections
            .get(&ticket.generation().get())
            .ok_or(ClientError::InvalidState)?;
        {
            let mut socket = shared.socket.lock().expect("tcp socket mutex");
            let mut state = shared.state.lock().expect("tcp state mutex");
            // Retire the socket before ownership changes; a refused shutdown
            // preserves the ticket, queues and shutdown reference for retry.
            if let Some(stream) = socket.as_ref()
                && let Err(error) = stream.shutdown(Shutdown::Both)
                && error.kind() != ErrorKind::NotConnected
            {
                return Err(ClientError::Io);
            }
            *socket = None;
            *state = ConnectionState::new();
            state.closed = true;
        }
        shared.wake.notify_all();
        inner.connections.remove(&ticket.generation().get());
        Ok(())
    }
}

impl Drop for TcpConnector {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        let inner = self.inner.lock().expect("tcp inner mutex");
        for shared in inner.connections.values() {
            let mut socket = shared.socket.lock().expect("tcp socket mutex");
            let mut state = shared.state.lock().expect("tcp state mutex");
            // Drop has no retry caller; cancel even if shutdown fails, without
            // joining a worker that may still be finishing its bounded dial.
            if let Some(stream) = socket.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            *state = ConnectionState::new();
            state.closed = true;
            shared.wake.notify_all();
        }
    }
}

/// Publishes one socket only while its generation and connector remain live.
/// The Arc shares the same descriptor; only the worker performs blocking I/O.
pub(super) fn bind_socket(
    shared: &TcpShared,
    stream: TcpStream,
    alive: &AtomicBool,
) -> Option<Arc<TcpStream>> {
    let mut socket = shared.socket.lock().expect("tcp socket mutex");
    let mut state = shared.state.lock().expect("tcp state mutex");
    if state.closed || !alive.load(Ordering::Acquire) {
        return None;
    }
    let stream = Arc::new(stream);
    *socket = Some(Arc::clone(&stream));
    state.connected = true;
    Some(stream)
}

/// One TCP worker: dial with the bounded wait, then pace reads, writes and
/// cancellation under the same bounded wait. Its Arc shares the socket with
/// the shutdown owner; blocking reads and writes run outside every mutex.
fn tcp_worker(
    address: SocketAddr,
    shared: Arc<TcpShared>,
    limits: ClientLimits,
    connect_wait: Duration,
    alive: Arc<AtomicBool>,
) {
    let stream = match TcpStream::connect_timeout(&address, connect_wait) {
        Ok(stream) => stream,
        // A refused or unreachable dial is the transport I/O failure; the
        // ticket's polls report it stickily.
        Err(_) => {
            set_failure(&shared, ClientError::Io);
            return;
        }
    };
    let paced = stream
        .set_read_timeout(Some(TCP_PARK))
        .and_then(|()| stream.set_write_timeout(Some(TCP_PARK)))
        .is_ok();
    if !paced {
        set_failure(&shared, ClientError::Io);
        return;
    }
    let Some(stream) = bind_socket(&shared, stream, &alive) else {
        return;
    };
    let mut socket = &*stream;
    let mut chunk = vec![0u8; TCP_READ_CHUNK];
    loop {
        if !alive.load(Ordering::Acquire) {
            return;
        }
        let (writable_head, read_budget) = {
            let state = shared.state.lock().expect("tcp state mutex");
            if state.closed || state.failure.is_some() {
                return;
            }
            // Backpressure: read only while the inbound queue has a record
            // slot and staging has headroom; the peer's kernel buffer holds
            // the rest, exactly as a full socket does.
            let read_budget =
                TCP_READ_CHUNK.min(RECEIVE_STAGING_MAX.saturating_sub(state.receive.len()));
            (
                state
                    .outbound
                    .front()
                    .and_then(|head| head.get(state.outbound_cursor..))
                    .map(<[u8]>::to_vec),
                read_budget,
            )
        };
        // Write the head first so cancellation and inbound backpressure
        // never delay the already-accepted outbound records. The slice is a
        // bounded copy taken outside the lock; the head itself stays queued
        // until its last byte is written, so a refused or failed write
        // retains the complete record.
        let mut progressed = false;
        if let Some(bytes) = writable_head {
            match socket.write(&bytes) {
                Ok(0) => {
                    set_failure(&shared, ClientError::Io);
                    return;
                }
                Ok(written) => {
                    progressed = true;
                    let mut state = shared.state.lock().expect("tcp state mutex");
                    if state.closed {
                        return;
                    }
                    state.outbound_cursor += written;
                    if let Some(head) = state.outbound.front()
                        && state.outbound_cursor >= head.len()
                    {
                        state.outbound_bytes -= head.len();
                        state.outbound.pop_front();
                        state.outbound_cursor = 0;
                    }
                }
                Err(error) if is_pacing(error.kind()) => {}
                Err(_) => {
                    set_failure(&shared, ClientError::Io);
                    return;
                }
            }
        }
        if read_budget > 0 {
            match socket.read(&mut chunk[..read_budget]) {
                // End of file: the peer closed its end; the typed error is
                // the transport disconnect the session maps to a remote
                // disconnect terminal.
                Ok(0) => {
                    set_failure(&shared, ClientError::Disconnected);
                    return;
                }
                Ok(read) => {
                    progressed = true;
                    let mut state = shared.state.lock().expect("tcp state mutex");
                    if state.closed {
                        return;
                    }
                    // A framing-level failure or an at-bound queue keeps the
                    // staged bytes; both surface through poll.
                    let _ = feed_receive(&mut state, &limits, &chunk[..read]);
                }
                Err(error) if is_pacing(error.kind()) => {}
                Err(_) => {
                    set_failure(&shared, ClientError::Io);
                    return;
                }
            }
        }
        if !progressed {
            // Idle iteration: park on the wake signal so a queued head, a
            // close or a connector drop resumes the worker immediately.
            let guard = shared.state.lock().expect("tcp state mutex");
            let _ = shared.wake.wait_timeout(guard, TCP_PARK);
        }
    }
}

/// The pacing error kinds: a bounded wait elapsed, the socket would block, or
/// a signal interrupted the call. All three mean "try again on the next
/// iteration", never a transport failure.
fn is_pacing(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// Sets the sticky transport failure under the lock.
fn set_failure(shared: &Arc<TcpShared>, error: ClientError) {
    let mut state = shared.state.lock().expect("tcp state mutex");
    if !state.closed && state.failure.is_none() {
        state.failure = Some(error);
    }
}
