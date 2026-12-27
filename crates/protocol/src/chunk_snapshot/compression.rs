use super::*;

impl SnapshotEnvelope {
    pub fn decoded_length(&self) -> usize {
        self.decoded_length
    }

    pub fn compressed(&self) -> &[u8] {
        &self.compressed
    }

    pub fn decompress(&self) -> Result<Vec<u8>, ProtocolError> {
        decompress_frame(&self.compressed, self.decoded_length, None)
    }

    pub(crate) fn decompress_with(
        &self,
        decompressor: &mut zstd::bulk::Decompressor<'_>,
    ) -> Result<Vec<u8>, ProtocolError> {
        decompress_frame(&self.compressed, self.decoded_length, Some(decompressor))
    }
}

fn decompress_frame(
    compressed: &[u8],
    decoded_length: usize,
    decompressor: Option<&mut zstd::bulk::Decompressor<'_>>,
) -> Result<Vec<u8>, ProtocolError> {
    if decoded_length > MAX_DECODED_SNAPSHOT || compressed.len() > MAX_COMPRESSED_SNAPSHOT {
        return Err(ProtocolError::FrameTooLarge);
    }
    preflight_zstd_windows(compressed)?;
    let decoded = match decompressor {
        Some(context) => context.decompress(compressed, decoded_length),
        None => zstd::bulk::decompress(compressed, decoded_length),
    }
    .map_err(|_| ProtocolError::Integrity)?;
    if decoded.len() != decoded_length {
        return Err(ProtocolError::Truncated);
    }
    Ok(decoded)
}

// libzstd ignores WindowLogMax in single-pass ZSTD_decompressDCtx (zstd.h);
// preflight each RFC 8878 frame header's window size against MAX_DECODED_SNAPSHOT.
pub(super) fn preflight_zstd_windows(mut compressed: &[u8]) -> Result<(), ProtocolError> {
    const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
    const SKIPPABLE_MAGIC_START: u32 = 0x184d2a50;

    while !compressed.is_empty() {
        let frame_size = zstd::zstd_safe::find_frame_compressed_size(compressed)
            .map_err(|_| ProtocolError::Integrity)?;
        let frame = compressed
            .get(..frame_size)
            .filter(|frame| !frame.is_empty())
            .ok_or(ProtocolError::Integrity)?;
        let magic: [u8; 4] = frame
            .get(..4)
            .ok_or(ProtocolError::Integrity)?
            .try_into()
            .map_err(|_| ProtocolError::Integrity)?;
        if magic == ZSTD_MAGIC {
            let descriptor = *frame.get(4).ok_or(ProtocolError::Integrity)?;
            let window = if descriptor & 0x20 != 0 {
                zstd::zstd_safe::get_frame_content_size(frame)
                    .ok()
                    .flatten()
                    .ok_or(ProtocolError::Integrity)?
            } else {
                let window_descriptor = *frame.get(5).ok_or(ProtocolError::Integrity)?;
                let base = 1u64 << (10 + u32::from(window_descriptor >> 3));
                base + (base >> 3) * u64::from(window_descriptor & 7)
            };
            if window > MAX_DECODED_SNAPSHOT as u64 {
                return Err(ProtocolError::Integrity);
            }
        } else if u32::from_le_bytes(magic) & 0xfffffff0 != SKIPPABLE_MAGIC_START {
            return Err(ProtocolError::Integrity);
        }
        compressed = &compressed[frame_size..];
    }
    Ok(())
}

pub(crate) fn new_compressor() -> Result<zstd::bulk::Compressor<'static>, ProtocolError> {
    let mut compressor =
        zstd::bulk::Compressor::new(COMPRESSION_LEVEL).map_err(|_| ProtocolError::Allocation)?;
    compressor
        .set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))
        .map_err(|_| ProtocolError::Allocation)?;
    Ok(compressor)
}

pub(crate) fn new_decompressor() -> Result<zstd::bulk::Decompressor<'static>, ProtocolError> {
    let mut decompressor =
        zstd::bulk::Decompressor::new().map_err(|_| ProtocolError::Allocation)?;
    decompressor
        .set_parameter(zstd::zstd_safe::DParameter::WindowLogMax(
            MAX_DECODED_WINDOW_LOG,
        ))
        .map_err(|_| ProtocolError::Allocation)?;
    Ok(decompressor)
}

pub(crate) fn compress_frame(
    logical: &[u8],
    compressor: &mut zstd::bulk::Compressor<'_>,
) -> Result<Vec<u8>, ProtocolError> {
    let bound = compress_scratch_bound(logical.len())?;
    compressor
        .context_mut()
        .set_pledged_src_size(Some(logical.len() as u64))
        .map_err(|_| ProtocolError::Allocation)?;
    let mut compressed = Vec::new();
    compressed
        .try_reserve(bound)
        .map_err(|_| ProtocolError::Allocation)?;
    let written = compressor
        .compress_to_buffer(logical, &mut compressed)
        .map_err(|_| ProtocolError::Allocation)?;
    compressed.truncate(written);
    Ok(compressed)
}

pub fn compress_logical(logical: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    compress_scratch_bound(logical.len())?;
    compress_frame(logical, &mut new_compressor()?)
}

fn compress_scratch_bound(logical_len: usize) -> Result<usize, ProtocolError> {
    if logical_len > MAX_DECODED_SNAPSHOT {
        return Err(ProtocolError::FrameTooLarge);
    }
    let bound = zstd::zstd_safe::compress_bound(logical_len);
    if bound > MAX_COMPRESSED_SNAPSHOT {
        return Err(ProtocolError::FrameTooLarge);
    }
    Ok(bound)
}
