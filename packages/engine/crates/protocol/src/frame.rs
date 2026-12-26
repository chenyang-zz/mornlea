use crate::bytes::SliceWriter;
use crate::error::ProtocolError;
use crate::varint::{canonical_uvarint_length, decode_uvarint};

/// Maximum combined byte length of packet ID varint and payload (excluding the outer length prefix).
pub const MAX_FRAME_BYTES: u32 = 2 << 20;

/// Length-prefixed frame borrowed from input; `consumed` is total input bytes read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameRef<'a> {
    pub packet_id: u32,
    pub payload: &'a [u8],
    pub consumed: usize,
}

fn frame_sizes(packet_id: u32, payload: &[u8]) -> Result<(u32, usize), ProtocolError> {
    let body_len = canonical_uvarint_length(packet_id)
        .checked_add(payload.len())
        .ok_or(ProtocolError::Allocation)?;
    let body = u32::try_from(body_len).map_err(|_| ProtocolError::FrameTooLarge)?;
    if body > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }
    let length = canonical_uvarint_length(body)
        .checked_add(body_len)
        .ok_or(ProtocolError::Allocation)?;
    Ok((body, length))
}

fn publish_packet(
    length: usize,
    dst: &mut [u8],
    write: impl FnOnce(&mut SliceWriter<'_>),
) -> Result<usize, ProtocolError> {
    let Some(window) = dst.get_mut(..length) else {
        return Err(ProtocolError::OutputTooSmall {
            needed: length,
            available: dst.len(),
        });
    };
    let mut writer = SliceWriter::new(window);
    write(&mut writer);
    let written = writer.finish()?;
    debug_assert_eq!(
        written, length,
        "published record length disagrees with the validated size"
    );
    Ok(written)
}

/// Writes a length-prefixed frame into `dst`, leaving `dst` untouched on error.
pub fn write_frame_into(
    packet_id: u32,
    payload: &[u8],
    dst: &mut [u8],
) -> Result<usize, ProtocolError> {
    let (body, length) = frame_sizes(packet_id, payload)?;
    publish_packet(length, dst, |writer| {
        writer.uvarint(body);
        writer.uvarint(packet_id);
        writer.bytes(payload);
    })
}

pub fn write_frame(packet_id: u32, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let (_, length) = frame_sizes(packet_id, payload)?;
    let mut wire = vec![0u8; length];
    let written = write_frame_into(packet_id, payload, &mut wire)?;
    wire.truncate(written);
    Ok(wire)
}

pub fn read_frame_ref(data: &[u8]) -> Result<FrameRef<'_>, ProtocolError> {
    let (frame_length, prefix_len) = decode_uvarint(data)?;
    if frame_length == 0 {
        return Err(ProtocolError::EmptyFrame);
    }
    if frame_length > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }
    let frame_len = usize::try_from(frame_length).map_err(|_| ProtocolError::FrameTooLarge)?;
    let body_end = prefix_len
        .checked_add(frame_len)
        .ok_or(ProtocolError::FrameTooLarge)?;
    if data.len() < body_end {
        return Err(ProtocolError::Truncated);
    }
    let body = &data[prefix_len..body_end];
    let (packet_id, id_len) = decode_uvarint(body)?;
    Ok(FrameRef {
        packet_id,
        payload: &body[id_len..],
        consumed: body_end,
    })
}

pub fn read_frame(data: &[u8]) -> Result<(u32, Vec<u8>, usize), ProtocolError> {
    let frame = read_frame_ref(data)?;
    Ok((frame.packet_id, frame.payload.to_vec(), frame.consumed))
}
