use mornlea_domain::Identities;
use mornlea_protocol::{
    ClientHello, ClientPacket, LoginStart, LoginSuccess, MAX_FRAME_BYTES, ProtocolCodec,
    ServerPacket, State, decode_uvarint, encode_uvarint, read_frame_ref,
};
use mornlea_server::transport::memory::MemoryTransport;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub(crate) fn handshake_login_with_view(stream: &mut TcpStream, tag: u8, name: &str, view: u8) {
    let version = Identities::current().protocol;
    let hello =
        ClientPacket::ClientHello(ClientHello::decode_inbound(&encode_uvarint(version)).unwrap());
    stream
        .write_all(&MemoryTransport::encode_frame(&hello).unwrap())
        .unwrap();
    let frame = read_one_frame(stream, Duration::from_secs(5));
    let packet = decode_server(State::Handshake, &frame);
    assert!(
        matches!(packet, ServerPacket::ServerHello(_)),
        "expected ServerHello, got {packet:?}"
    );

    let player = mornlea_domain::PlayerId::try_from_bytes(raw_id(tag)).unwrap();
    let start = ClientPacket::LoginStart(
        LoginStart::decode_inbound(
            &LoginStart::new(player, name, view)
                .unwrap()
                .encode()
                .unwrap(),
        )
        .unwrap(),
    );
    stream
        .write_all(&MemoryTransport::encode_frame(&start).unwrap())
        .unwrap();
    let frame = read_one_frame(stream, Duration::from_secs(10));
    let packet = decode_server(State::Login, &frame);
    assert!(
        matches!(packet, ServerPacket::LoginSuccess(LoginSuccess { .. })),
        "expected LoginSuccess, got {packet:?}"
    );
}

pub(crate) fn decode_server(state: State, frame: &[u8]) -> ServerPacket {
    let wire = read_frame_ref(frame).unwrap();
    ProtocolCodec::new()
        .unwrap()
        .decode_server(state, wire.packet_id, wire.payload)
        .unwrap()
}

pub(crate) fn read_one_frame(stream: &mut TcpStream, bound: Duration) -> Vec<u8> {
    let previous = stream.read_timeout().unwrap();
    stream.set_read_timeout(Some(bound)).unwrap();
    let mut frame = Vec::new();
    loop {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        frame.push(byte[0]);
        if byte[0] & 0x80 == 0 {
            break;
        }
        assert!(frame.len() < 10);
    }
    let (len, prefix) = decode_uvarint(&frame).unwrap();
    assert!((1..=MAX_FRAME_BYTES).contains(&len));
    frame.resize(prefix + len as usize, 0);
    stream.read_exact(&mut frame[prefix..]).unwrap();
    stream.set_read_timeout(previous).unwrap();
    frame
}

pub(crate) fn raw_id(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}
