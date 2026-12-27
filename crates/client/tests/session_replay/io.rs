use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::support::{DeterministicClock, MemoryConnectorDouble, frame_server_packet};
use client::ClientEndpoint;
use client::contracts::{
    ClientConfig, ClientError, ClientIdentity, ClientLimits, ClientWorkBudget, Connector,
    ConnectorRegistry, Endpoint, TransportPoll, TransportTicket,
};
use client::presentation::FamilyRecords;
use client::session::io::{MemoryConnector, MemoryPeer, TcpConnector, drain_frames};
use client::session::login::LoginSession;
use domain::PlayerId;
use protocol::{LoginStart, LoginSuccess, ServerPacket, write_frame};

enum Driver {
    Double,
    Provider,
}

const DRIVER: Driver = Driver::Provider;

const WAIT: Duration = Duration::from_secs(5);

fn identity() -> ClientIdentity {
    let player =
        PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0x21])
            .expect("uuid v4");
    let login = LoginStart::new(player, "io-driver", 8).expect("login");
    ClientIdentity::try_new(login).expect("identity")
}

fn memory_endpoint() -> Endpoint {
    Endpoint::Memory {
        connector_id: NonZeroU64::new(1).expect("one"),
    }
}

fn small_frame(seed: u8) -> Vec<u8> {
    let frame = write_frame(u32::from(seed), &[seed; 8]).expect("fixture frame");
    assert!(
        frame.len() >= 4,
        "the small fixture frame carries a visible body"
    );
    frame
}

fn small_frames(count: usize) -> Vec<Vec<u8>> {
    (1..=count)
        .map(|index| small_frame((index % 255) as u8 + 1))
        .collect()
}

fn frame_with_body(body: usize) -> Vec<u8> {
    assert!((1..=2 << 20).contains(&body), "fixture body within the cap");
    write_frame(0, &vec![0xAA; body - 1]).expect("fixture frame")
}

fn frame_of_total(total: usize) -> Vec<u8> {
    for prefix in 1..=5usize {
        let Some(body) = total.checked_sub(prefix) else {
            break;
        };
        if body == 0 {
            continue;
        }
        let canonical = match body {
            1..=0x7f => 1,
            0x80..=0x3fff => 2,
            0x4000..=0x1f_ffff => 3,
            0x20_0000..=0xfff_ffff => 4,
            _ => 5,
        };
        if canonical == prefix {
            let frame = frame_with_body(body.min(2 << 20));
            assert_eq!(frame.len(), total, "the solved fixture is exact");
            return frame;
        }
    }
    panic!("no canonical frame of total length {total}");
}

fn oversized_frame() -> Vec<u8> {
    vec![0x81, 0x80, 0x80, 0x01, 0x00]
}

struct UnderTest {
    limits: ClientLimits,
    identity: ClientIdentity,
    double: Option<Arc<MemoryConnectorDouble>>,
    provider: Option<Arc<MemoryConnector>>,
    peer: Option<MemoryPeer>,
    sent_seen: usize,
}

impl UnderTest {
    fn new() -> Self {
        match DRIVER {
            Driver::Double => Self::double(),
            Driver::Provider => Self::provider(),
        }
    }

    fn double() -> Self {
        Self {
            limits: ClientLimits::try_new().expect("frozen limits"),
            identity: identity(),
            double: Some(Arc::new(MemoryConnectorDouble::new())),
            provider: None,
            peer: None,
            sent_seen: 0,
        }
    }

    fn provider() -> Self {
        let limits = ClientLimits::try_new().expect("frozen limits");
        let (provider, peer) = MemoryConnector::pair(limits, NonZeroU64::new(1).expect("one"));
        Self {
            limits,
            identity: identity(),
            double: None,
            provider: Some(provider),
            peer: Some(peer),
            sent_seen: 0,
        }
    }

    fn connect(&self) -> TransportTicket {
        let endpoint = memory_endpoint();
        match (&self.double, &self.provider) {
            (Some(double), None) => double
                .try_connect(&endpoint, &self.identity)
                .expect("transport ticket"),
            (None, Some(provider)) => provider
                .try_connect(&endpoint, &self.identity)
                .expect("transport ticket"),
            _ => panic!("one driver"),
        }
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<usize, ClientError> {
        match (&self.double, &self.peer) {
            (Some(double), None) => {
                double.feed_frame(bytes.to_vec());
                Ok(bytes.len())
            }
            (None, Some(peer)) => peer.feed(bytes),
            _ => panic!("one driver"),
        }
    }

    fn poll(&self, ticket: TransportTicket) -> TransportPoll {
        self.connector().poll(ticket)
    }

    fn try_send(&self, ticket: TransportTicket, frame: &[u8]) -> Result<(), ClientError> {
        self.connector().try_send(ticket, frame)
    }

    fn close(&self, ticket: TransportTicket) -> Result<(), ClientError> {
        self.connector().close(ticket)
    }

    fn connector(&self) -> &dyn Connector {
        match (&self.double, &self.provider) {
            (Some(double), None) => double.as_ref(),
            (None, Some(provider)) => provider.as_ref(),
            _ => panic!("one driver"),
        }
    }

    fn sent_depth(&self) -> usize {
        match (&self.double, &self.peer) {
            (Some(double), None) => double.sent().len(),
            (None, Some(peer)) => peer.sent_depth(),
            _ => panic!("one driver"),
        }
    }

    fn take_sent(&mut self) -> Vec<Vec<u8>> {
        match (&self.double, &self.peer) {
            (Some(double), None) => {
                let sent = double.sent();
                let fresh = sent[self.sent_seen..].to_vec();
                self.sent_seen = sent.len();
                fresh
            }
            (None, Some(peer)) => peer.drain_sent(),
            _ => panic!("one driver"),
        }
    }

    fn drain(
        &self,
        ticket: TransportTicket,
        work: ClientWorkBudget,
    ) -> Result<Vec<Vec<u8>>, ClientError> {
        match DRIVER {
            Driver::Provider => drain_frames(self.connector(), ticket, work),
            Driver::Double => {
                if usize::from(work.messages()) > usize::from(ClientWorkBudget::MAX_PER_STEP) {
                    return Err(ClientError::Capacity);
                }
                let mut drained = Vec::new();
                while drained.len() < usize::from(work.messages()) {
                    match self.connector().poll(ticket) {
                        TransportPoll::Frame(bytes) => drained.push(bytes),
                        TransportPoll::Pending | TransportPoll::Connected => break,
                        TransportPoll::Closed(error) => return Err(error),
                    }
                }
                Ok(drained)
            }
        }
    }
}

#[test]
fn work_budget_zero_retains_exactly() {
    let mut test = UnderTest::new();
    let ticket = test.connect();

    assert_eq!(test.poll(ticket), TransportPoll::Connected);
    assert_eq!(test.poll(ticket), TransportPoll::Pending);

    let frames = small_frames(8);
    let transcript = frames.concat();
    test.feed(&transcript).expect("transcript admitted");

    let budget = ClientWorkBudget::try_new(0, 0).expect("zero budget is legal");
    let drained = test.drain(ticket, budget).expect("zero work drain");
    assert_eq!(drained.len(), 0, "zero work dequeues nothing");

    assert_eq!(test.poll(ticket), TransportPoll::Frame(frames[0].clone()));
}

#[test]
fn work_budget_4096_drains_exactly_fifo() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(test.poll(ticket), TransportPoll::Connected);
    let frames = small_frames(8192);
    test.feed(&frames.concat()).expect("transcript admitted");

    let budget = ClientWorkBudget::try_new(4096, 0).expect("full budget");
    let first = test.drain(ticket, budget).expect("first full drain");
    assert_eq!(first.len(), 4096, "exactly the budget drains");
    assert_eq!(first, frames[..4096].to_vec(), "FIFO order byte for byte");
    let second = test.drain(ticket, budget).expect("second full drain");
    assert_eq!(second, frames[4096..].to_vec(), "the remainder drains next");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Pending,
        "the drained queue is empty"
    );
}

#[test]
fn work_budget_4097_rejects_before_dequeue() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let frames = small_frames(4);
    test.feed(&frames.concat()).expect("transcript admitted");

    assert_eq!(
        ClientWorkBudget::try_new(4097, 0),
        Err(ClientError::Capacity),
        "4097 message work rejects with the typed capacity error"
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Frame(frames[0].clone()),
        "nothing dequeued: the queue head is unchanged"
    );
}

#[test]
fn inbound_record_cap_admits_8192_rejects_plus_one() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let cap = test.limits.inbound_observations();
    assert_eq!(cap, 8192, "the frozen inbound receiver record bound");

    let frames = small_frames(cap + 1);
    assert_eq!(
        test.feed(&frames.concat()),
        Err(ClientError::Capacity),
        "the record beyond the bound rejects with nothing partially admitted"
    );

    let budget = ClientWorkBudget::try_new(4096, 0).expect("full budget");
    let mut surfaced = test.drain(ticket, budget).expect("first drain");
    let mut rest = test.drain(ticket, budget).expect("second drain");
    surfaced.append(&mut rest);
    let mut next = test.drain(ticket, budget).expect("retained frame drain");
    surfaced.append(&mut next);
    assert_eq!(surfaced, frames, "every frame surfaces once, in order");
    assert_eq!(test.poll(ticket), TransportPoll::Pending);
}

#[test]
fn inbound_byte_cap_exact_admit_plus_one_unchanged() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(test.poll(ticket), TransportPoll::Connected);
    let cap = test.limits.inbound_bytes();

    let big = frame_with_body(2 << 20);
    let big_len = big.len();
    let tail = frame_of_total(cap - 3 * big_len);
    assert_eq!(
        3 * big_len + tail.len(),
        cap,
        "the admitted charge is exact"
    );
    for frame in [&big, &big, &big, &tail] {
        test.feed(frame).expect("charge frame admitted");
    }

    let extra = small_frame(9);
    assert_eq!(
        test.feed(&extra),
        Err(ClientError::Capacity),
        "one frame beyond the byte cap rejects"
    );

    let budget = ClientWorkBudget::try_new(4, 0).expect("small budget");
    let drained = test.drain(ticket, budget).expect("drain the charge");
    assert_eq!(
        drained.iter().map(Vec::len).sum::<usize>(),
        cap,
        "the held charge is exactly the cap"
    );
    assert_eq!(
        drained,
        vec![big.clone(), big.clone(), big.clone(), tail],
        "only the admitted records are held"
    );

    assert_eq!(
        test.poll(ticket),
        TransportPoll::Frame(extra),
        "the retained frame admits exactly when its charge frees"
    );
    assert_eq!(test.poll(ticket), TransportPoll::Pending);
}

#[test]
fn outbound_record_cap_admits_4104_rejects_plus_one() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let cap = test.limits.outbound_commands();
    assert_eq!(cap, 4104, "the frozen outbound queue record bound");

    let frames = small_frames(cap);
    for frame in &frames {
        test.try_send(ticket, frame).expect("record admitted");
    }
    assert_eq!(
        test.sent_depth(),
        cap,
        "every admitted record is observable"
    );

    let extra = small_frame(77);
    assert_eq!(
        test.try_send(ticket, &extra),
        Err(ClientError::Capacity),
        "the record beyond the bound rejects"
    );
    assert_eq!(
        test.sent_depth(),
        cap,
        "the rejection changes nothing in the queue"
    );

    let delivered = test.take_sent();
    assert_eq!(delivered, frames, "the admitted records deliver in order");
    test.try_send(ticket, &extra)
        .expect("the rejected frame sends once room frees");
    assert_eq!(
        test.take_sent(),
        vec![extra.clone()],
        "delivered exactly once"
    );
}

#[test]
fn outbound_byte_cap_exact_admit_plus_one_unchanged() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let cap = test.limits.outbound_bytes();

    let big = frame_with_body(2 << 20);
    let big_len = big.len();
    let tail = frame_of_total(cap - 3 * big_len);
    assert_eq!(
        3 * big_len + tail.len(),
        cap,
        "the reserved charge is exact"
    );
    for frame in [&big, &big, &big, &tail] {
        test.try_send(ticket, frame).expect("charge frame reserved");
    }
    assert_eq!(test.sent_depth(), 4);

    let extra = small_frame(5);
    assert_eq!(
        test.try_send(ticket, &extra),
        Err(ClientError::Capacity),
        "one frame beyond the byte cap rejects"
    );
    assert_eq!(test.sent_depth(), 4, "the rejection changes nothing");

    let delivered = test.take_sent();
    assert_eq!(
        delivered.iter().map(Vec::len).sum::<usize>(),
        cap,
        "the reserved charge is exactly the cap"
    );
    test.try_send(ticket, &extra)
        .expect("the rejected frame sends once its bytes are free");
    assert_eq!(test.take_sent(), vec![extra], "delivered exactly once");
}

#[test]
fn fragmented_prefix_and_body_admit_complete_frame_only() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(test.poll(ticket), TransportPoll::Connected);

    let frame = frame_with_body(200);
    assert_eq!(frame[0] & 0x80, 0x80, "the fixture prefix is two bytes");
    test.feed(&frame[..1]).expect("partial prefix staged");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Pending,
        "a partial prefix never surfaces"
    );
    test.feed(&frame[1..2])
        .expect("prefix completed, body absent");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Pending,
        "a complete prefix without its body never surfaces"
    );
    test.feed(&frame[2..102]).expect("partial body staged");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Pending,
        "a partial body never surfaces"
    );
    test.feed(&frame[102..]).expect("body completed");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Frame(frame),
        "the complete frame surfaces exactly once"
    );
    assert_eq!(test.poll(ticket), TransportPoll::Pending);

    let one = small_frame(1);
    let two = small_frame(2);
    let three = frame_with_body(150);
    let mut transcript = one.clone();
    transcript.extend_from_slice(&two);
    transcript.extend_from_slice(&three[..60]);
    test.feed(&transcript).expect("coalesced transcript staged");
    assert_eq!(test.poll(ticket), TransportPoll::Frame(one));
    assert_eq!(test.poll(ticket), TransportPoll::Frame(two));
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Pending,
        "the partial tail never surfaces"
    );
    test.feed(&three[60..]).expect("tail completed");
    assert_eq!(test.poll(ticket), TransportPoll::Frame(three));
}

#[test]
fn malformed_and_oversized_inbound_fail_sticky() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(
        test.feed(&[0x00]),
        Err(ClientError::InvalidInput),
        "a zero length declaration is malformed"
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidInput)
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidInput),
        "the failure is sticky"
    );

    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(
        test.feed(&[0x80; 5]),
        Err(ClientError::InvalidInput),
        "an uncompletable length prefix is malformed"
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidInput)
    );

    let mut test = UnderTest::new();
    let ticket = test.connect();
    assert_eq!(
        test.feed(&oversized_frame()),
        Err(ClientError::Capacity),
        "a declared body over the cap rejects"
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::Capacity)
    );
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::Capacity)
    );

    let mut test = UnderTest::new();
    let ticket = test.connect();
    let good = small_frame(3);
    test.feed(&good).expect("good frame admitted");
    assert_eq!(
        test.feed(&[0x00]),
        Err(ClientError::InvalidInput),
        "the malformed tail fails the stream"
    );
    assert_eq!(test.poll(ticket), TransportPoll::Frame(good));
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidInput)
    );
}

#[test]
fn malformed_oversized_partial_try_send_rejects_unchanged() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let good = small_frame(4);

    let bad_inputs: [(&str, Vec<u8>, ClientError); 4] = [
        (
            "partial frame",
            good[..2].to_vec(),
            ClientError::InvalidInput,
        ),
        ("empty slice", Vec::new(), ClientError::InvalidInput),
        (
            "trailing bytes after a complete frame",
            {
                let mut bytes = good.clone();
                bytes.push(0);
                bytes
            },
            ClientError::InvalidInput,
        ),
        (
            "declared body one byte over the cap",
            oversized_frame(),
            ClientError::Capacity,
        ),
    ];
    for (name, bytes, error) in bad_inputs {
        assert_eq!(test.try_send(ticket, &bytes), Err(error), "{name}: rejects");
        assert_eq!(
            test.sent_depth(),
            0,
            "{name}: the rejection changes nothing"
        );
    }

    test.try_send(ticket, &good)
        .expect("a complete frame sends");
    assert_eq!(test.take_sent(), vec![good]);
}

#[test]
fn capacity_then_retry_sends_same_complete_head_once() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let cap = test.limits.outbound_commands();

    let frames = small_frames(cap);
    for frame in &frames {
        test.try_send(ticket, frame).expect("record admitted");
    }
    let head = small_frame(123);
    assert_eq!(
        test.try_send(ticket, &head),
        Err(ClientError::Capacity),
        "the head refusal is the typed capacity error"
    );

    let delivered = test.take_sent();
    assert_eq!(delivered, frames);
    let retained = head.clone();
    test.try_send(ticket, &retained).expect("the retry sends");
    assert_eq!(
        test.take_sent(),
        vec![head],
        "the same head once, not a partial"
    );
}

#[test]
fn reset_during_fragment_cannot_publish_old_packet() {
    let mut test = UnderTest::new();
    let old = test.connect();
    assert_eq!(test.poll(old), TransportPoll::Connected);

    let mut frame = vec![0xC8, 0x01, 0x00];
    frame.extend_from_slice(&[0x80; 199]);
    test.feed(&frame[..100]).expect("partial frame staged");
    assert_eq!(test.poll(old), TransportPoll::Pending);

    test.close(old).expect("the old transport is released");
    let fresh = test.connect();

    assert_eq!(
        test.poll(old),
        TransportPoll::Closed(ClientError::InvalidState)
    );
    assert_eq!(
        test.try_send(old, &small_frame(6)),
        Err(ClientError::InvalidState)
    );
    assert_eq!(test.close(old), Err(ClientError::InvalidState));

    assert_eq!(
        test.feed(&frame[100..]),
        Err(ClientError::InvalidInput),
        "the orphaned completion half fails the new stream"
    );
    let mut published = false;
    for _ in 0..3 {
        if let TransportPoll::Frame(bytes) = test.poll(fresh) {
            assert_ne!(bytes, frame, "no old-epoch packet can publish");
            published = true;
        }
    }
    assert!(!published, "the old fragmented packet never publishes");
    assert_eq!(
        test.poll(fresh),
        TransportPoll::Closed(ClientError::InvalidInput),
        "the malformed new stream is sticky"
    );

    test.close(fresh).expect("release the failed transport");
    let newest = test.connect();
    let after = small_frame(8);
    test.feed(&after).expect("fresh frame admitted");
    assert_eq!(test.poll(newest), TransportPoll::Frame(after));
}

#[test]
fn stale_ticket_operations_reject_after_close() {
    let mut test = UnderTest::new();
    let ticket = test.connect();
    let good = small_frame(2);
    test.feed(&good).expect("frame admitted");
    test.close(ticket).expect("release once");

    assert_eq!(
        test.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidState)
    );
    assert_eq!(test.try_send(ticket, &good), Err(ClientError::InvalidState));
    assert_eq!(test.close(ticket), Err(ClientError::InvalidState));

    let unknown = TransportTicket::try_new(
        NonZeroU64::new(1).expect("one"),
        NonZeroU64::new(9_999).expect("nonzero"),
    )
    .expect("ticket shape");
    assert_eq!(
        test.poll(unknown),
        TransportPoll::Closed(ClientError::InvalidState)
    );
    assert_eq!(
        test.try_send(unknown, &good),
        Err(ClientError::InvalidState)
    );
    assert_eq!(test.close(unknown), Err(ClientError::InvalidState));
}

fn poll_bounded(
    connector: &dyn Connector,
    ticket: TransportTicket,
    wait: Duration,
) -> TransportPoll {
    let deadline = Instant::now() + wait;
    loop {
        match connector.poll(ticket) {
            TransportPoll::Pending => {
                if Instant::now() >= deadline {
                    return TransportPoll::Pending;
                }
                thread::sleep(Duration::from_millis(1));
            }
            other => return other,
        }
    }
}

fn collect_frames(
    connector: &dyn Connector,
    ticket: TransportTicket,
    count: usize,
    wait: Duration,
) -> Vec<Vec<u8>> {
    let deadline = Instant::now() + wait;
    let mut frames = Vec::new();
    while frames.len() < count {
        assert!(Instant::now() < deadline, "timed out collecting frames");
        match connector.poll(ticket) {
            TransportPoll::Frame(bytes) => frames.push(bytes),
            TransportPoll::Connected => {}
            TransportPoll::Pending | TransportPoll::Closed(_) => {
                thread::sleep(Duration::from_millis(1))
            }
        }
    }
    frames
}

fn accept_bounded(listener: &TcpListener, wait: Duration) -> TcpStream {
    listener
        .set_nonblocking(true)
        .expect("nonblocking fixture listener");
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "no peer connection arrived");
                thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("fixture listener error: {error}"),
        }
    }
}

fn read_exact_bounded(stream: &mut TcpStream, count: usize, wait: Duration) -> Vec<u8> {
    stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("paced fixture read");
    let deadline = Instant::now() + wait;
    let mut buffer = Vec::with_capacity(count);
    let mut chunk = vec![0u8; count.max(1)];
    while buffer.len() < count {
        match stream.read(&mut chunk[..count - buffer.len()]) {
            Ok(0) => panic!("the fixture peer closed before the expected bytes"),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if error.kind() == ErrorKind::WouldBlock
                    || error.kind() == ErrorKind::TimedOut
                    || error.kind() == ErrorKind::Interrupted =>
            {
                assert!(
                    Instant::now() < deadline,
                    "timed out reading expected bytes"
                );
            }
            Err(error) => panic!("fixture read error: {error}"),
        }
    }
    buffer
}

fn loopback() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").expect("ephemeral loopback listener")
}

#[test]
fn memory_tcp_transcript_same_admitted_observations() {
    let frames = small_frames(5);
    let chunks = vec![
        frames[0].clone(),
        frames[1][..4].to_vec(),
        frames[1][4..].to_vec(),
        {
            let mut coalesced = frames[2].clone();
            coalesced.extend_from_slice(&frames[3]);
            coalesced
        },
        frames[4][..3].to_vec(),
        frames[4][3..].to_vec(),
    ];

    let mut memory = UnderTest::new();
    let memory_ticket = memory.connect();
    assert_eq!(memory.poll(memory_ticket), TransportPoll::Connected);
    for chunk in &chunks {
        let consumed = memory.feed(chunk).expect("chunk staged");
        assert_eq!(consumed, chunk.len(), "small chunks stage whole");
    }
    let memory_frames = collect_frames(memory.connector(), memory_ticket, 5, WAIT);
    assert_eq!(memory_frames, frames);
    assert_eq!(memory.poll(memory_ticket), TransportPoll::Pending);

    let limits = ClientLimits::try_new().expect("frozen limits");
    let tcp = TcpConnector::new(
        NonZeroU64::new(2).expect("two"),
        limits,
        Duration::from_secs(2),
    )
    .expect("tcp capability");
    let listener = loopback();
    let address = listener.local_addr().expect("loopback address");
    let endpoint = Endpoint::Tcp(address);
    let ticket = tcp
        .try_connect(&endpoint, &identity())
        .expect("loopback ticket");
    let mut peer = accept_bounded(&listener, WAIT);
    assert_eq!(
        poll_bounded(&tcp, ticket, WAIT),
        TransportPoll::Connected,
        "the dial is reported exactly once"
    );
    for chunk in &chunks {
        peer.write_all(chunk).expect("fixture write");
        peer.flush().expect("fixture flush");
    }
    let tcp_frames = collect_frames(&tcp, ticket, 5, WAIT);
    assert_eq!(
        tcp_frames, memory_frames,
        "the same transcript admits the same observations"
    );
    assert_eq!(
        poll_bounded(&tcp, ticket, Duration::from_millis(150)),
        TransportPoll::Pending
    );
    tcp.close(ticket).expect("release the loopback transport");
}

#[test]
fn tcp_loopback_exchange_fragmented_receive() {
    let limits = ClientLimits::try_new().expect("frozen limits");
    let tcp = TcpConnector::new(
        NonZeroU64::new(2).expect("two"),
        limits,
        Duration::from_secs(2),
    )
    .expect("tcp capability");
    let listener = loopback();
    let address = listener.local_addr().expect("loopback address");
    let ticket = tcp
        .try_connect(&Endpoint::Tcp(address), &identity())
        .expect("loopback ticket");
    let mut peer = accept_bounded(&listener, WAIT);
    assert_eq!(poll_bounded(&tcp, ticket, WAIT), TransportPoll::Connected);

    let outbound = frame_with_body(300);
    tcp.try_send(ticket, &outbound)
        .expect("complete frame queued");
    let seen = read_exact_bounded(&mut peer, outbound.len(), WAIT);
    assert_eq!(seen, outbound, "the complete frame arrives byte for byte");

    let inbound = frame_with_body(400);
    peer.write_all(&inbound[..5]).expect("fixture write");
    peer.flush().expect("fixture flush");
    assert_eq!(poll_bounded(&tcp, ticket, WAIT), TransportPoll::Pending);
    peer.write_all(&inbound[5..200]).expect("fixture write");
    peer.flush().expect("fixture flush");
    peer.write_all(&inbound[200..]).expect("fixture write");
    peer.flush().expect("fixture flush");
    assert_eq!(
        poll_bounded(&tcp, ticket, WAIT),
        TransportPoll::Frame(inbound),
        "the fragments assemble into exactly one complete frame"
    );
    tcp.close(ticket).expect("release the loopback transport");
}

#[test]
fn tcp_peer_close_and_connect_refusal_report_typed_close() {
    let limits = ClientLimits::try_new().expect("frozen limits");
    let tcp = TcpConnector::new(
        NonZeroU64::new(2).expect("two"),
        limits,
        Duration::from_secs(2),
    )
    .expect("tcp capability");

    let listener = loopback();
    let address = listener.local_addr().expect("loopback address");
    let ticket = tcp
        .try_connect(&Endpoint::Tcp(address), &identity())
        .expect("loopback ticket");
    let peer = accept_bounded(&listener, WAIT);
    assert_eq!(poll_bounded(&tcp, ticket, WAIT), TransportPoll::Connected);
    drop(peer);
    assert_eq!(
        poll_bounded(&tcp, ticket, WAIT),
        TransportPoll::Closed(ClientError::Disconnected),
        "end of file is the remote disconnect"
    );
    assert_eq!(
        poll_bounded(&tcp, ticket, WAIT),
        TransportPoll::Closed(ClientError::Disconnected),
        "the close is sticky"
    );
    assert_eq!(
        tcp.try_send(ticket, &small_frame(3)),
        Err(ClientError::Disconnected),
        "a closed transport refuses sends with its typed error"
    );
    tcp.close(ticket).expect("release once");
    assert_eq!(
        tcp.poll(ticket),
        TransportPoll::Closed(ClientError::InvalidState),
        "the released ticket is invalid"
    );

    let closed = loopback();
    let refused = closed.local_addr().expect("loopback address");
    drop(closed);
    let ticket = tcp
        .try_connect(&Endpoint::Tcp(refused), &identity())
        .expect("ticket before the dial resolves");
    assert_eq!(
        poll_bounded(&tcp, ticket, WAIT),
        TransportPoll::Closed(ClientError::Io),
        "the refused dial reports the typed I/O failure"
    );
    assert_eq!(
        poll_bounded(&tcp, ticket, Duration::from_millis(150)),
        TransportPoll::Closed(ClientError::Io),
        "the dial failure is sticky"
    );
    tcp.close(ticket).expect("release the failed transport");
}

fn login_frame(for_identity: &ClientIdentity) -> Vec<u8> {
    write_frame(
        LoginStart::PACKET_ID,
        &for_identity.login().encode().expect("login payload"),
    )
    .expect("login frame")
}

fn login_success_frame(for_player: PlayerId) -> Vec<u8> {
    frame_server_packet(&ServerPacket::LoginSuccess(LoginSuccess::new(
        for_player, 7,
    )))
}

#[test]
fn login_session_over_memory_connector_capability() {
    let limits = ClientLimits::try_new().expect("frozen limits");
    let (connector, peer) = MemoryConnector::pair(limits, NonZeroU64::new(1).expect("one"));
    let mut registry = ConnectorRegistry::new();
    registry
        .register(NonZeroU64::new(1).expect("one"), connector)
        .expect("capability registered");
    let config = ClientConfig::try_new(
        limits,
        Duration::from_secs(5),
        Duration::from_secs(10),
        Arc::new(DeterministicClock::new()),
        Arc::new(registry),
    )
    .expect("checked config");
    let mut session = LoginSession::new(config).expect("login session over the real transport");
    let driver = identity();
    let epoch = session
        .connect(memory_endpoint(), driver.clone())
        .expect("pending epoch over the real capability");
    assert_eq!(
        peer.drain_sent(),
        vec![login_frame(&driver)],
        "the login start is queued on the real outbound path"
    );

    let player = driver.login().player_id;
    let success = login_success_frame(player);
    let split = success.len() - 1;
    peer.feed(&success[..split]).expect("fragment staged");
    let budget = ClientWorkBudget::try_new(4, 0).expect("step budget");
    let report = session.step(epoch, budget).expect("fragment-only step");
    assert_eq!(report.processed_messages(), 0, "no partial observation");
    peer.feed(&success[split..]).expect("completion staged");
    session.step(epoch, budget).expect("login step");
    let visible = session.snapshot(epoch).expect("visible frame");
    let family = visible
        .families()
        .iter()
        .find(|family| family.key().logical_name == client::contracts::FAMILY_SESSION)
        .expect("session family");
    let FamilyRecords::Session(records) = family.records() else {
        panic!("session records");
    };
    assert_eq!(records.len(), 1, "one session record per publication");
    assert_eq!(
        *records[0].phase(),
        client::contracts::SessionPhase::Admitted,
        "the exchange admits over the real capability"
    );
}

#[test]
fn wrong_double_admits_partial_and_unbounded_transport() {
    let mut test = UnderTest::double();
    let ticket = test.connect();

    let frame = small_frame(7);
    test.feed(&frame[..3]).expect("the double stages any chunk");
    assert_eq!(
        test.poll(ticket),
        TransportPoll::Frame(frame[..3].to_vec()),
        "the double admits a partial frame — the replaced wrong behavior"
    );

    let beyond = small_frames(10);
    assert_eq!(
        test.feed(&beyond.concat()),
        Ok(beyond.concat().len()),
        "the double has no queue bound — the replaced wrong behavior"
    );

    let fresh = UnderTest::double();
    let ticket = fresh.connect();
    assert_eq!(fresh.poll(ticket), TransportPoll::Pending);
}

#[test]
fn tcp_burst_and_large_frame_reach_the_peer_in_order_without_replies() {
    let tcp = TcpConnector::new(
        NonZeroU64::new(1).unwrap(),
        ClientLimits::try_new().unwrap(),
        Duration::from_secs(2),
    )
    .unwrap();
    let listener = loopback();
    let ticket = tcp
        .try_connect(&Endpoint::Tcp(listener.local_addr().unwrap()), &identity())
        .unwrap();
    let mut peer = accept_bounded(&listener, WAIT);
    assert_eq!(poll_bounded(&tcp, ticket, WAIT), TransportPoll::Connected);
    let mut frames = small_frames(64);
    frames.push(frame_with_body(100_000));
    frames.extend(small_frames(24));
    for frame in &frames {
        tcp.try_send(ticket, frame).unwrap();
    }
    let expected = frames.concat();
    assert_eq!(
        read_exact_bounded(&mut peer, expected.len(), WAIT),
        expected
    );
    tcp.close(ticket).unwrap();
}
