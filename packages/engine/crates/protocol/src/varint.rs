use crate::error::ProtocolError;

pub(crate) fn canonical_uvarint_length(value: u32) -> usize {
    match value {
        0..=0x7f => 1,
        0x80..=0x3fff => 2,
        0x4000..=0x1f_ffff => 3,
        0x20_0000..=0xfff_ffff => 4,
        _ => 5,
    }
}

/// Encodes a canonical unsigned varint. Continuation bits stay set until the
/// shortest representation of `value` is complete.
pub fn encode_uvarint(value: u32) -> Vec<u8> {
    write_uvarint(value, &mut [0; 5]).to_vec()
}

pub(crate) fn write_uvarint(value: u32, scratch: &mut [u8; 5]) -> &[u8] {
    let length = canonical_uvarint_length(value);
    let encoded = &mut scratch[..length];
    for (index, slot) in encoded.iter_mut().enumerate() {
        let mut byte = ((value >> (7 * index)) & 0x7f) as u8;
        if index + 1 < length {
            byte |= 0x80;
        }
        *slot = byte;
    }
    encoded
}

/// Decodes a canonical unsigned varint and the number of bytes consumed.
///
/// Truncated input, overlong encodings, and values that do not fit in 32 bits
/// fail without consuming a payload.
pub fn decode_uvarint(data: &[u8]) -> Result<(u32, usize), ProtocolError> {
    let mut value = 0u32;
    for index in 0..5 {
        let Some(&byte) = data.get(index) else {
            return Err(ProtocolError::Truncated);
        };
        if index == 4 && byte & 0xf0 != 0 {
            return Err(ProtocolError::InvalidUvarint);
        }
        value |= u32::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            if canonical_uvarint_length(value) != index + 1 {
                return Err(ProtocolError::NonCanonicalUvarint);
            }
            return Ok((value, index + 1));
        }
    }
    Err(ProtocolError::InvalidUvarint)
}
