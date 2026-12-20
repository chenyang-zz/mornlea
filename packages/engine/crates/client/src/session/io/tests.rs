use super::*;
use std::net::TcpListener;

fn pending_connection() -> (TcpConnector, TransportTicket, Arc<TcpShared>) {
    let connector = TcpConnector::new(
        NonZeroU64::new(1).unwrap(),
        ClientLimits::try_new().unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let mut inner = connector.inner.lock().unwrap();
    let generation = inner.launch.advance().unwrap();
    let shared = Arc::new(TcpShared {
        socket: Mutex::new(None),
        state: Mutex::new(ConnectionState::new()),
        wake: Condvar::new(),
    });
    inner.connections.insert(generation.get(), shared.clone());
    let ticket = TransportTicket::try_new(connector.connector_id, generation).unwrap();
    drop(inner);
    (connector, ticket, shared)
}

fn socket_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    (stream, peer)
}

#[test]
fn close_retires_socket_while_worker_retains_data_reference() {
    let (connector, ticket, shared) = pending_connection();
    let (stream, mut peer) = socket_pair();
    let worker_stream = bind_socket(&shared, stream, &connector.alive).unwrap();
    assert_eq!(connector.poll(ticket), TransportPoll::Connected);
    let frame = protocol::write_frame(1, &[7]).unwrap();
    connector.try_send(ticket, &frame).unwrap();
    {
        let mut state = shared.state.lock().unwrap();
        feed_receive(&mut state, &connector.limits, &frame).unwrap();
    }

    connector.close(ticket).unwrap();

    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    drop(worker_stream);
    assert!(shared.socket.lock().unwrap().is_none());
    let state = shared.state.lock().unwrap();
    assert!(state.closed);
    assert!(!state.connected);
    assert!(state.inbound.is_empty());
    assert_eq!(state.inbound_bytes, 0);
    assert!(state.outbound.is_empty());
    assert_eq!(state.outbound_bytes, 0);
    assert_eq!(state.outbound_cursor, 0);
    assert!(state.receive.is_empty());
    drop(state);
    assert_eq!(
        connector.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidState)
    );
    assert_eq!(
        connector.try_send(ticket, &frame),
        Err(ClientError::InvalidState)
    );
    assert_eq!(connector.close(ticket), Err(ClientError::InvalidState));
}

#[test]
fn closed_generation_refuses_late_socket_before_connected_publication() {
    let (connector, ticket, shared) = pending_connection();
    connector.close(ticket).unwrap();
    let (stream, mut peer) = socket_pair();

    assert!(bind_socket(&shared, stream, &connector.alive).is_none());

    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    assert!(!shared.state.lock().unwrap().connected);
    assert_eq!(
        connector.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidState)
    );
}

#[test]
fn drop_retires_socket_and_refuses_late_binding() {
    let (connector, _, shared) = pending_connection();
    let (stream, mut peer) = socket_pair();
    let worker_stream = bind_socket(&shared, stream, &connector.alive).unwrap();
    let alive = connector.alive.clone();

    drop(connector);

    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    drop(worker_stream);
    let (late, mut late_peer) = socket_pair();
    assert!(bind_socket(&shared, late, &alive).is_none());
    assert_eq!(late_peer.read(&mut [0]).unwrap(), 0);
    assert!(!shared.state.lock().unwrap().connected);
}

#[test]
fn cancelled_connector_refuses_socket_for_unclosed_generation() {
    let (connector, _, shared) = pending_connection();
    let (stream, mut peer) = socket_pair();
    connector.alive.store(false, Ordering::Release);

    assert!(bind_socket(&shared, stream, &connector.alive).is_none());

    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    assert!(!shared.state.lock().unwrap().connected);
}

#[test]
fn already_shutdown_socket_releases_ticket() {
    let (connector, ticket, shared) = pending_connection();
    let (stream, mut peer) = socket_pair();
    let worker_stream = bind_socket(&shared, stream, &connector.alive).unwrap();
    worker_stream.shutdown(Shutdown::Both).unwrap();

    connector.close(ticket).unwrap();

    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    assert_eq!(connector.close(ticket), Err(ClientError::InvalidState));
}

#[test]
fn foreign_ticket_cannot_retire_live_socket() {
    let (connector, ticket, shared) = pending_connection();
    let (stream, mut peer) = socket_pair();
    let worker_stream = bind_socket(&shared, stream, &connector.alive).unwrap();
    let foreign =
        TransportTicket::try_new(NonZeroU64::new(2).unwrap(), ticket.generation()).unwrap();
    let frame = protocol::write_frame(1, &[7]).unwrap();

    assert_eq!(connector.close(foreign), Err(ClientError::InvalidState));
    assert_eq!(
        connector.poll(foreign),
        TransportPoll::Closed(ClientError::InvalidState)
    );
    assert_eq!(
        connector.try_send(foreign, &frame),
        Err(ClientError::InvalidState)
    );
    (&*worker_stream).write_all(&[42]).unwrap();
    let mut byte = [0];
    peer.read_exact(&mut byte).unwrap();
    assert_eq!(byte, [42]);
    assert_eq!(connector.poll(ticket), TransportPoll::Connected);
    connector.close(ticket).unwrap();
    assert_eq!(peer.read(&mut byte).unwrap(), 0);
}

#[test]
fn fragmented_followup_survives_backpressure_and_staging_compaction() {
    let limits = ClientLimits::try_new().unwrap();
    let mut state = ConnectionState::new();
    let fill = protocol::write_frame(1, &[1]).unwrap();
    let delayed = protocol::write_frame(2, &[2; 300]).unwrap();
    let final_frame = protocol::write_frame(3, &[3; 70_000]).unwrap();
    let mut prefix = fill.repeat(limits.inbound_observations());
    prefix.extend_from_slice(&delayed);
    prefix.push(final_frame[0]);

    assert_eq!(
        feed_receive(&mut state, &limits, &prefix),
        Err(ClientError::Capacity)
    );
    assert_eq!(
        poll_state(&mut state, limits),
        TransportPoll::Frame(fill.clone())
    );
    assert_eq!(feed_receive(&mut state, &limits, &final_frame[1..3]), Ok(2));
    assert_eq!(
        feed_receive(&mut state, &limits, &final_frame[3..]),
        Err(ClientError::Capacity)
    );

    for _ in 1..limits.inbound_observations() {
        assert_eq!(
            poll_state(&mut state, limits),
            TransportPoll::Frame(fill.clone())
        );
    }
    assert_eq!(
        poll_state(&mut state, limits),
        TransportPoll::Frame(delayed)
    );
    assert_eq!(
        poll_state(&mut state, limits),
        TransportPoll::Frame(final_frame)
    );
    assert_eq!(poll_state(&mut state, limits), TransportPoll::Pending);
    assert_eq!(state.staging_room(), RECEIVE_STAGING_MAX);
}
