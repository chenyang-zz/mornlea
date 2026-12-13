use super::*;
use crate::contracts::*;
use crate::core::publication::{EnqueueOutcome, PreparedFrame, PreparedPublicationPort};
use crate::state::AuthorityState;
use crate::transport::common::TransportSessionPort;
use crate::transport::live::{LiveEndpoint, LoginDriver};
use domain::{Dimension, Identities, PlayerId};
use protocol::{
    AdmittedLogin, BlockChange, BlockChanges, ClientHello, ClientPacket, CommandRejected,
    LoginStart, PlayIntent, ProtocolCodec, ServerPacket, encode_uvarint,
};
use std::time::{Duration, Instant};

fn frame() -> PreparedFrame {
    PreparedFrame::encode(
        &mut ProtocolCodec::new().unwrap(),
        &ServerPacket::CommandRejected(CommandRejected::new(88, 1).unwrap()),
    )
    .unwrap()
}
enum Action {
    Bytes(usize),
    Error(io::ErrorKind),
}
#[derive(Default)]
struct Writer {
    actions: VecDeque<Action>,
    attempts: usize,
    output: Vec<u8>,
}
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.attempts += 1;
        let count = match self.actions.pop_front() {
            Some(Action::Error(kind)) => return Err(kind.into()),
            Some(Action::Bytes(n)) => n.min(bytes.len()),
            None => bytes.len(),
        };
        self.output.extend_from_slice(&bytes[..count]);
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
// Scripted writes prove queue ownership and ordering, not kernel failures.
#[test]
fn prepared_partial_interrupted_would_block_keeps_identity_and_exact_suffix() {
    let owner = frame();
    let pointer = owner.as_bytes().as_ptr();
    let key = owner.packet_key();
    let mut queue = VecDeque::from([Queued::Prepared(owner.clone())]);
    let mut head = 0;
    let mut writer = Writer {
        actions: VecDeque::from([
            Action::Bytes(2),
            Action::Error(io::ErrorKind::Interrupted),
            Action::Error(io::ErrorKind::WouldBlock),
        ]),
        ..Default::default()
    };
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert!(result.fatal.is_none());
    assert_eq!(result.sent_core, 0);
    assert_eq!(head, 2);
    assert_eq!(queue[0].bytes().as_ptr(), pointer);
    let Queued::Prepared(held) = &queue[0] else {
        panic!("prepared lane lost");
    };
    assert_eq!(held.packet_key(), key);
    // Later control traffic appends behind the unchanged prepared suffix.
    queue.push_back(Queued::Core(vec![42]));
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(result.sent_core, 1);
    assert!(result.fatal.is_none());
    assert!(queue.is_empty());
    assert_eq!(head, 0);
    assert_eq!(&writer.output[..owner.byte_len()], owner.as_bytes());
    assert_eq!(writer.output[owner.byte_len()], 42);
}
#[test]
fn prepared_mixed_lanes_settle_only_completed_core_before_fatal() {
    let owner = frame();
    let mut queue = VecDeque::from([
        Queued::Core(vec![1]),
        Queued::Prepared(owner.clone()),
        Queued::Core(vec![3]),
    ]);
    let mut writer = Writer {
        actions: VecDeque::from([
            Action::Bytes(1),
            Action::Bytes(usize::MAX),
            Action::Error(io::ErrorKind::BrokenPipe),
        ]),
        ..Default::default()
    };
    let result = drain_queue(&mut writer, &mut queue, &mut 0);
    assert_eq!(result.sent_core, 1);
    assert_eq!(result.fatal.unwrap().kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(queue.len(), 1);
    assert!(queue[0].is_core());
    assert_eq!(&writer.output[1..], owner.as_bytes());
}
#[test]
fn prepared_interrupted_attempt_cap_retains_owner() {
    let owner = frame();
    let mut queue = VecDeque::from([Queued::Prepared(owner.clone())]);
    let mut head = 0;
    let mut writer = Writer {
        actions: (0..65)
            .map(|_| Action::Error(io::ErrorKind::Interrupted))
            .collect(),
        ..Default::default()
    };
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(writer.attempts, 64);
    assert!(writer.output.is_empty());
    assert_eq!(head, 0);
    assert_eq!(result.sent_core, 0);
    assert!(result.fatal.is_none());
    assert_eq!(queue[0].bytes().as_ptr(), owner.as_bytes().as_ptr());
}
#[test]
fn prepared_actual_byte_cap_keeps_partial_owned_head() {
    let changes = (0..4096)
        .map(|i| BlockChange {
            x: i % 16,
            y: i / 256,
            z: (i / 16) % 16,
            block: 1,
        })
        .collect();
    let packet = ServerPacket::BlockChanges(
        BlockChanges::new(Dimension::OVERWORLD, 0, 0, 1, 2, changes).unwrap(),
    );
    let owner = PreparedFrame::encode(&mut ProtocolCodec::new().unwrap(), &packet).unwrap();
    let count = FLUSH_BYTE_BUDGET / owner.byte_len() + 1;
    assert!(count < WRITE_ATTEMPT_BUDGET);
    let mut queue: VecDeque<_> = (0..count)
        .map(|_| Queued::Prepared(owner.clone()))
        .collect();
    let mut writer = Writer::default();
    let mut head = 0;
    let result = drain_queue(&mut writer, &mut queue, &mut head);
    assert_eq!(writer.output.len(), FLUSH_BYTE_BUDGET);
    assert_eq!(result.sent_core, 0);
    assert!(result.fatal.is_none());
    assert_eq!(queue.len(), 1);
    assert_eq!(head, FLUSH_BYTE_BUDGET % owner.byte_len());
    assert_ne!(head, 0);
    assert_eq!(queue[0].bytes().as_ptr(), owner.as_bytes().as_ptr());
    drain_queue(&mut writer, &mut queue, &mut head);
    assert!(queue.is_empty());
    assert_eq!(head, 0);
    for bytes in writer.output.chunks(owner.byte_len()) {
        assert_eq!(bytes, owner.as_bytes());
    }
}

struct StepClock(Instant);
impl Clock for StepClock {
    fn monotonic(&self) -> Instant {
        self.0
    }
    fn unix_ms(&self) -> i64 {
        1000
    }
}
// Immediate loads only control the private handoff; actual disk proof is separate.
struct ImmediateLoads;
impl PlayerLoadPort for ImmediateLoads {
    fn start(&mut self, _: PlayerId, _: Deadline) -> Result<LoginTicket, ServerError> {
        LoginTicket::try_from_raw(1)
    }
    fn poll(&mut self, _: LoginTicket) -> LoadPoll {
        LoadPoll::Loaded(None)
    }
    fn cancel(&mut self, _: LoginTicket) -> Result<(), ServerError> {
        Ok(())
    }
}
struct CountedEndpoint<'a> {
    live: LiveEndpoint<'a>,
    drains: &'a mut usize,
}
impl TransportSessionPort for CountedEndpoint<'_> {
    fn submit(&mut self, s: SessionKey, i: PlayIntent) -> Result<SubmissionReceipt, ServerError> {
        self.live.submit(s, i)
    }
    fn close_session(&mut self, s: SessionKey, r: CloseReason) -> Result<(), ServerError> {
        self.live.close_session(s, r)
    }
}
impl PublicationPort for CountedEndpoint<'_> {
    fn publish(&mut self, p: TickPublication) -> Result<(), ServerError> {
        self.live.publish(p)
    }
    fn take_outbox(
        &mut self,
        s: SessionKey,
        f: usize,
        b: usize,
    ) -> Result<Vec<Vec<u8>>, ServerError> {
        self.live.take_outbox(s, f, b)
    }
    fn close_outbox(&mut self, s: SessionKey, r: CloseReason) {
        self.live.close_outbox(s, r);
    }
}
impl PreparedPublicationPort for CountedEndpoint<'_> {
    fn enqueue_prepared(
        &mut self,
        s: SessionKey,
        f: PreparedFrame,
    ) -> Result<EnqueueOutcome, ServerError> {
        self.live.enqueue_prepared(s, f)
    }
    fn take_prepared_outbox(
        &mut self,
        s: SessionKey,
        f: usize,
        b: usize,
    ) -> Result<Vec<PreparedFrame>, ServerError> {
        *self.drains += 1;
        self.live.take_prepared_outbox(s, f, b)
    }
}
impl TransportAuthority for CountedEndpoint<'_> {
    fn begin_login(
        &mut self,
        l: AdmittedLogin,
        k: TransportKind,
        d: Deadline,
    ) -> Result<LoginTicket, ServerError> {
        self.live.begin_login(l, k, d)
    }
    fn poll_login(&mut self, t: LoginTicket) -> LoginPoll {
        self.live.poll_login(t)
    }
    fn commit_login(&mut self, t: LoginTicket) -> Result<SessionKey, ServerError> {
        self.live.commit_login(t)
    }
    fn cancel_login(&mut self, t: LoginTicket) {
        self.live.cancel_login(t);
    }
    fn world_seed(&self) -> i64 {
        self.live.world_seed()
    }
}
#[test]
fn prepared_private_full_queue_and_zero_count_never_drain_authority() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut driver = LoginDriver::new();
    let mut loads = ImmediateLoads;
    let mut drains = 0;
    let mut endpoint = CountedEndpoint {
        live: driver.bind(&mut authority, &mut loads),
        drains: &mut drains,
    };
    let clock = StepClock(Instant::now());
    let mut transport = TcpTransport::bind_loopback().unwrap();
    let mut peer =
        TcpStream::connect_timeout(&transport.local_addr().unwrap(), Duration::from_secs(5))
            .unwrap();
    peer.set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let id = loop {
        if let Some(id) = transport.accept_one(&mut endpoint, &clock).unwrap() {
            break id;
        }
        assert!(Instant::now() < until, "loopback acceptance stalled");
        std::thread::yield_now();
    };
    assert!(
        transport.streams[&id.get()].stream.nodelay().unwrap(),
        "the server must send small gameplay replies without waiting for an ACK"
    );
    let mut player_bytes = [0; 16];
    player_bytes[0] = 1;
    player_bytes[6] = 0x40;
    player_bytes[8] = 0x80;
    let player = PlayerId::try_from_bytes(player_bytes).unwrap();
    let start = LoginStart::new(player, "Ada", 8).unwrap();
    for packet in [
        ClientPacket::ClientHello(
            ClientHello::decode_inbound(&encode_uvarint(Identities::current().protocol)).unwrap(),
        ),
        ClientPacket::LoginStart(LoginStart::decode_inbound(&start.encode().unwrap()).unwrap()),
    ] {
        peer.write_all(&crate::transport::memory::MemoryTransport::encode_frame(&packet).unwrap())
            .unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            transport.pump_in(id, &mut endpoint, &clock);
            transport.poll(id, &mut endpoint, &clock);
            if transport.flush_out(id, &mut endpoint).0 > 0 {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    }
    let session = transport
        .core
        .active_session(id)
        .expect("real core acknowledged Play");
    let retained = frame();
    endpoint
        .enqueue_prepared(session, retained.clone())
        .unwrap();
    endpoint.enqueue_prepared(session, frame()).unwrap();
    transport.streams.get_mut(&id.get()).unwrap().queue = (0..MAX_QUEUED_SEND_FRAMES)
        .map(|_| Queued::Prepared(frame()))
        .collect();
    assert_eq!(
        transport
            .forward_prepared_outbox(id, session, &mut endpoint, 8, usize::MAX)
            .unwrap(),
        0
    );
    assert_eq!(*endpoint.drains, 0);
    assert_eq!(transport.streams[&id.get()].queue.len(), 512);
    let untouched = endpoint
        .live
        .take_prepared_outbox(session, 8, usize::MAX)
        .unwrap();
    assert_eq!(untouched.len(), 2);
    assert_eq!(
        untouched[0].as_bytes().as_ptr(),
        retained.as_bytes().as_ptr()
    );
    assert_eq!(untouched[0].packet_key(), retained.packet_key());
    for owner in untouched {
        endpoint.enqueue_prepared(session, owner).unwrap();
    }
    transport
        .streams
        .get_mut(&id.get())
        .unwrap()
        .queue
        .pop_front();
    assert_eq!(
        transport
            .forward_prepared_outbox(id, session, &mut endpoint, 0, usize::MAX)
            .unwrap(),
        0
    );
    assert_eq!(*endpoint.drains, 0);
    assert_eq!(transport.streams[&id.get()].queue.len(), 511);
    assert_eq!(
        transport
            .forward_prepared_outbox(id, session, &mut endpoint, 8, usize::MAX)
            .unwrap(),
        1
    );
    assert_eq!(*endpoint.drains, 1);
    let conn = &transport.streams[&id.get()];
    assert!(conn.queue.len() <= 512);
    assert_eq!(
        conn.queue.back().unwrap().bytes().as_ptr(),
        retained.as_bytes().as_ptr()
    );
    let Queued::Prepared(transferred) = conn.queue.back().unwrap() else {
        panic!("prepared ownership lane lost");
    };
    assert_eq!(transferred.packet_key(), retained.packet_key());
    let remaining = endpoint
        .live
        .take_prepared_outbox(session, 8, usize::MAX)
        .unwrap();
    assert_eq!(remaining.len(), 1);
    endpoint
        .enqueue_prepared(session, retained.clone())
        .unwrap();
    transport.drop_stream(id);
    let error = transport
        .forward_prepared_outbox(id, session, &mut endpoint, 8, usize::MAX)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotConnected);
    assert_eq!(error.to_string(), "connection has no socket");
    assert_eq!(*endpoint.drains, 1);
    let untouched = endpoint
        .live
        .take_prepared_outbox(session, 8, usize::MAX)
        .unwrap();
    assert_eq!(
        untouched[0].as_bytes().as_ptr(),
        retained.as_bytes().as_ptr()
    );
    transport.close(id, CloseReason::PeerGone, &mut endpoint);
    assert_eq!(transport.retained_sockets(), 0);
}
