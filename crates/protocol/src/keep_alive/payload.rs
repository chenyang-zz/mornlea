use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

pub(crate) const KEEP_ALIVE_WIRE_BYTES: usize = 8;

pub(crate) fn validate_token(token: u64) -> Result<(), ProtocolError> {
    if token == 0 {
        return Err(ProtocolError::InvalidRange);
    }
    Ok(())
}

pub(crate) fn decode_token(payload: &[u8]) -> Result<u64, ProtocolError> {
    let mut decoder = ByteDecoder::new(payload);
    let token = decoder.u64()?;
    decoder.done()?;
    Ok(token)
}

pub(crate) fn encode_token(token: u64, dst: &mut [u8]) -> Result<usize, ProtocolError> {
    publish_packet(KEEP_ALIVE_WIRE_BYTES, dst, |writer| {
        writer.u64(token);
    })
}
