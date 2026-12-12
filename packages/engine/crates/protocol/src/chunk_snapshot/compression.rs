use super::*;

impl SnapshotEnvelope {
    /// Returns the checked logical length declared by the envelope.
    pub fn decoded_length(&self) -> usize {
        self.decoded_length
    }

    /// Borrows the bounded zstd frame carried by the envelope.
    pub fn compressed(&self) -> &[u8] {
        &self.compressed
    }

    /// Decompresses the frame into a destination of exactly `decoded_length`
    /// bytes through a one-shot context, matching the Go `DecodeAll` call.
    ///
    /// A frame the zstd layer rejects reports [`ProtocolError::Integrity`]:
    /// the envelope's length checks already proved the frame bytes are present
    /// and correctly sized, so the compressed stream itself — its content
    /// checksum or an equivalent frame-level failure — is what refused the
    /// payload. A frame that decompresses to a different length than the
    /// envelope declares is the length-incomplete condition, which stays
    /// [`ProtocolError::Truncated`] and is never conflated with the integrity
    /// boundary.
    pub fn decompress(&self) -> Result<Vec<u8>, ProtocolError> {
        decompress_frame(&self.compressed, self.decoded_length, None)
    }

    /// Decompresses the frame through an owned decoder context, so a session's
    /// stream never constructs a context per frame. The error mapping is the
    /// one-shot path's: a rejected frame is the integrity boundary and a
    /// length mismatch is the truncated boundary.
    pub(crate) fn decompress_with(
        &self,
        decompressor: &mut zstd::bulk::Decompressor<'_>,
    ) -> Result<Vec<u8>, ProtocolError> {
        decompress_frame(&self.compressed, self.decoded_length, Some(decompressor))
    }
}

/// Decompresses one length-complete frame into a destination bounded by the
/// envelope's declared decoded length.
///
/// The one decision behind both decompression entry points: a frame the zstd
/// layer rejects is the compressed stream's own failure (`Integrity`), because
/// the envelope's length checks already passed; a frame that decompresses to a
/// different length than declared is the length-incomplete condition
/// (`Truncated`).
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

/// Checks every frame's declared history window before bulk decompression.
///
/// libzstd applies `WindowLogMax` in streaming mode but not in its one-shot
/// `decompressDCtx` path. Its frame-size parser locates bounded frame headers;
/// this check then enforces the same 2 MiB memory ceiling as Go `DecodeAll`.
/// No output or proportional scratch is allocated while scanning the at-most
/// 1 MiB compressed payload.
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

/// Creates the one zstd compressor context the codec and the one-shot helper
/// share. The settings mirror the Go encoder: compression level 3 (its default)
/// with the content checksum enabled, and the exact logical length pledged per
/// call, so the frame carries its content size and the trailing xxhash-64 the
/// Go decoder also verifies.
pub(crate) fn new_compressor() -> Result<zstd::bulk::Compressor<'static>, ProtocolError> {
    let mut compressor =
        zstd::bulk::Compressor::new(COMPRESSION_LEVEL).map_err(|_| ProtocolError::Allocation)?;
    compressor
        .set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))
        .map_err(|_| ProtocolError::Allocation)?;
    Ok(compressor)
}

/// Creates the one zstd decompressor context the codec and the one-shot helper
/// share. The window limit is the decoded ceiling itself, mirroring the Go
/// decoder's 2 MiB memory limit, so a frame declaring an oversized window is
/// refused instead of allocating it.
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

/// Compresses one logical payload into a single-frame zstd stream through the
/// given context.
///
/// The pledged source size is set per call because it is the payload's own
/// length, and the compressed scratch is reserved with `try_reserve`, so an
/// unreservable request reports the allocation boundary instead of aborting.
/// A context or compression failure never publishes partial output.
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

/// Compresses one logical payload into a single-frame zstd stream with a fresh
/// context.
///
/// This is the one-shot frame builder the contract tests use to construct
/// malformed payloads from mutated logical bytes; production compression runs
/// through [`crate::codec::ProtocolCodec`]'s owned context instead. The settings
/// mirror the Go encoder, so the frame's magic, header descriptor, content size
/// and trailing checksum are the parts the two implementations share, while the
/// compressed block payload legitimately differs from the Go encoder's; see the
/// module documentation.
pub fn compress_logical(logical: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    // Reject impossible frames before constructing a one-shot zstd context.
    compress_scratch_bound(logical.len())?;
    compress_frame(logical, &mut new_compressor()?)
}

/// Computes the worst-case scratch reservation before compression allocates.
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
