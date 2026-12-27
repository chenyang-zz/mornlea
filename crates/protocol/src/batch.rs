use crate::bytes::ByteDecoder;
use crate::error::ProtocolError;

pub(crate) fn read_fixed<T, const N: usize>(
    decoder: &mut ByteDecoder<'_>,
    mut read: impl FnMut(&mut ByteDecoder<'_>) -> Result<T, ProtocolError>,
) -> Result<[T; N], ProtocolError> {
    let mut values = Vec::with_capacity(N);
    while values.len() < N {
        values.push(read(decoder)?);
    }
    values.try_into().map_err(|_| ProtocolError::Truncated)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ByteCountBatch {
    pub server_tick: u64,
    pub count: u8,
}

impl ByteCountBatch {
    pub fn read(decoder: &mut ByteDecoder<'_>, max_records: u8) -> Result<Self, ProtocolError> {
        let server_tick = decoder.u64()?;
        let count = decoder.u8()?;
        if count < 1 || count > max_records {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(Self { server_tick, count })
    }

    pub fn require_records(
        &self,
        decoder: &ByteDecoder<'_>,
        stride: usize,
    ) -> Result<(), ProtocolError> {
        let want = usize::from(self.count) * stride;
        if decoder.remaining() != want {
            return Err(ProtocolError::Truncated);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UvarintCountBatch {
    pub server_tick: u64,
    pub count: u32,
}

impl UvarintCountBatch {
    pub fn read(decoder: &mut ByteDecoder<'_>, max_records: u32) -> Result<Self, ProtocolError> {
        let server_tick = decoder.u64()?;
        let count = decoder.uvarint()?;
        if count < 1 || count > max_records {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(Self { server_tick, count })
    }

    pub fn require_records(
        &self,
        decoder: &ByteDecoder<'_>,
        stride: usize,
    ) -> Result<(), ProtocolError> {
        let want = (self.count as usize).saturating_mul(stride);
        if decoder.remaining() != want {
            return Err(ProtocolError::Truncated);
        }
        Ok(())
    }

    pub fn require_minimum_records(
        &self,
        decoder: &ByteDecoder<'_>,
        stride: usize,
    ) -> Result<(), ProtocolError> {
        let want = (self.count as usize).saturating_mul(stride);
        if decoder.remaining() < want {
            return Err(ProtocolError::Truncated);
        }
        Ok(())
    }
}

pub(crate) fn strictly_increasing<T: Ord>(values: &[T]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}

pub(crate) fn strictly_increasing_ids(values: &[[u8; 16]]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}
