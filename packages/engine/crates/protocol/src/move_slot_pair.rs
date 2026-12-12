use crate::bytes::ByteDecoder;
use crate::error::ProtocolError;
use crate::server_hello::publish_packet;

/// Fixed wire stride for sequence plus two slot indices.
pub(crate) const MOVE_SLOT_PAIR_WIRE_BYTES: usize = 10;

/// Writes the common sequence/from/to layout after family validation.
pub(crate) fn encode_slot_pair(
    sequence: u64,
    from: u8,
    to: u8,
    dst: &mut [u8],
) -> Result<usize, ProtocolError> {
    publish_packet(MOVE_SLOT_PAIR_WIRE_BYTES, dst, |writer| {
        writer.u64(sequence);
        writer.u8(from);
        writer.u8(to);
    })
}

/// Reads the common sequence/from/to layout before family validation.
pub(crate) fn decode_slot_pair(payload: &[u8]) -> Result<(u64, u8, u8), ProtocolError> {
    let mut decoder = ByteDecoder::new(payload);
    let sequence = decoder.u64()?;
    let from = decoder.u8()?;
    let to = decoder.u8()?;
    decoder.done()?;
    Ok((sequence, from, to))
}
