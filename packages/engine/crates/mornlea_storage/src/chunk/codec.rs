use super::*;

impl ChunkCodec {
    /// Creates the zstd context pair and scratch buffers this codec reuses.
    pub fn try_new() -> StorageResult<Self> {
        let mut compressor = zstd::bulk::Compressor::new(COMPRESSION_LEVEL)
            .map_err(|err| corrupt("create zstd compressor", err))?;
        compressor
            .set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))
            .map_err(|err| corrupt("enable zstd checksum", err))?;
        compressor
            .set_parameter(zstd::zstd_safe::CParameter::ContentSizeFlag(true))
            .map_err(|err| corrupt("enable zstd content size", err))?;

        let mut decompressor = zstd::bulk::Decompressor::new()
            .map_err(|err| corrupt("create zstd decompressor", err))?;
        let window_log = MAX_DECODED_CHUNK.trailing_zeros();
        decompressor
            .set_parameter(zstd::zstd_safe::DParameter::WindowLogMax(window_log))
            .map_err(|err| corrupt("configure zstd window", err))?;

        Ok(Self {
            compressor,
            decompressor,
            logical_scratch: Vec::new(),
            compressed_scratch: Vec::new(),
        })
    }

    /// Encodes one current-schema chunk into `dst` and returns the bytes written.
    ///
    /// [`chunk_logical_len`] is the sole current-value validator; the logical
    /// payload is appended through the private already-validated writer without
    /// calling [`validate_save`] or [`encode_logical`] again.
    pub fn encode_into(&mut self, save: &ChunkSave, dst: &mut [u8]) -> StorageResult<usize> {
        self.logical_scratch.clear();
        self.compressed_scratch.clear();
        let logical_len = match chunk_logical_len(save, CURRENT_SCHEMA) {
            Ok(len) => len,
            Err(err) => {
                self.clear_visible_scratch();
                return Err(err);
            }
        };
        fill_logical_scratch(
            &mut self.logical_scratch,
            save.key,
            save.revision,
            &save.chunk,
        );
        debug_assert_eq!(self.logical_scratch.len(), logical_len);

        if let Err(err) = self.compress_logical() {
            self.clear_visible_scratch();
            return Err(err);
        }

        let frame_len = self.compressed_scratch.len();
        if frame_len > MAX_COMPRESSED_CHUNK as usize {
            self.clear_visible_scratch();
            return Err(corrupt(
                "compressed chunk",
                format!("{frame_len} exceeds limit {MAX_COMPRESSED_CHUNK}"),
            ));
        }
        let total = ENVELOPE_LENGTH
            .checked_add(frame_len)
            .ok_or_else(|| corrupt("chunk envelope length", "overflow"))?;
        if dst.len() < total {
            self.clear_visible_scratch();
            return Err(StorageError::OutputTooSmall {
                needed: total,
                available: dst.len(),
            });
        }

        write_envelope(
            &mut dst[..total],
            CURRENT_SCHEMA,
            save.key,
            save.revision,
            logical_len,
            &self.compressed_scratch,
        )?;
        Ok(total)
    }

    /// Verifies one current-schema envelope and returns its owned chunk.
    pub fn decode(
        &mut self,
        key: ChunkKey,
        revision: u64,
        payload: &[u8],
    ) -> StorageResult<DecodedChunk> {
        self.logical_scratch.clear();
        self.compressed_scratch.clear();
        if revision == 0 {
            self.clear_visible_scratch();
            return Err(corrupt("chunk revision", "zero requested revision"));
        }
        let envelope = match self.decode_envelope(payload) {
            Ok(envelope) => envelope,
            Err(err) => {
                self.clear_visible_scratch();
                return Err(err);
            }
        };
        if envelope.key != key || envelope.revision != revision {
            self.clear_visible_scratch();
            return Err(corrupt(
                "chunk envelope",
                "key or revision does not match request",
            ));
        }
        let chunk = match decode_logical(
            envelope.key,
            envelope.revision,
            envelope.schema,
            &envelope.bytes,
        ) {
            Ok(chunk) => chunk,
            Err(err) => {
                self.clear_visible_scratch();
                return Err(err);
            }
        };
        if let Err(err) = validate_chunk(&chunk) {
            self.clear_visible_scratch();
            return Err(err);
        }
        Ok(DecodedChunk {
            key: envelope.key,
            revision: envelope.revision,
            schema: CURRENT_SCHEMA,
            chunk,
        })
    }

    fn decode_envelope(&mut self, payload: &[u8]) -> StorageResult<LogicalPayload> {
        parse_and_decompress_envelope(payload, Some(&mut self.decompressor))
    }

    fn compress_logical(&mut self) -> StorageResult<()> {
        self.compressed_scratch.clear();
        let logical_len = self.logical_scratch.len();
        let bound = zstd::zstd_safe::compress_bound(logical_len);
        if bound > MAX_COMPRESSED_CHUNK as usize {
            return Err(corrupt(
                "compressed chunk",
                format!("compress bound {bound} exceeds limit {MAX_COMPRESSED_CHUNK}"),
            ));
        }
        self.compressor
            .context_mut()
            .set_pledged_src_size(Some(logical_len as u64))
            .map_err(|err| corrupt("pledge zstd source size", err))?;
        self.compressed_scratch
            .try_reserve(bound)
            .map_err(|_| corrupt("compressed scratch", "allocation failed"))?;
        let written = self
            .compressor
            .compress_to_buffer(&self.logical_scratch, &mut self.compressed_scratch)
            .map_err(|err| corrupt("compress chunk", err))?;
        self.compressed_scratch.truncate(written);
        Ok(())
    }

    fn clear_visible_scratch(&mut self) {
        self.logical_scratch.clear();
        self.compressed_scratch.clear();
    }
}

/// Compresses one logical payload into a single-frame zstd stream.
///
/// The settings mirror the Go encoder: one worker and the content checksum
/// enabled, with the exact logical length pledged so the frame carries its
/// content size. The compressed block payload legitimately differs from the Go
/// encoder's; see the module documentation.
pub(super) fn compress(logical: &[u8]) -> StorageResult<Vec<u8>> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), COMPRESSION_LEVEL)
        .map_err(|err| corrupt("create zstd encoder", err))?;
    encoder
        .set_pledged_src_size(Some(logical.len() as u64))
        .map_err(|err| corrupt("pledge zstd source size", err))?;
    encoder
        .include_checksum(true)
        .map_err(|err| corrupt("enable zstd checksum", err))?;
    encoder
        .include_contentsize(true)
        .map_err(|err| corrupt("enable zstd content size", err))?;
    std::io::Write::write_all(&mut encoder, logical)
        .map_err(|err| corrupt("compress chunk", err))?;
    encoder
        .finish()
        .map_err(|err| corrupt("finish zstd frame", err))
}

/// Decompresses one zstd frame into a destination of exactly `decoded_length`
/// bytes, matching the Go `DecodeAll` call. The frame's own content checksum is
/// verified, so a truncated or altered frame is rejected here.
pub(super) fn decompress_with(
    compressed: &[u8],
    decoded_length: usize,
    decompressor: Option<&mut zstd::bulk::Decompressor<'_>>,
) -> StorageResult<Vec<u8>> {
    match decompressor {
        Some(context) => context
            .decompress(compressed, decoded_length)
            .map_err(|err| corrupt("decompress chunk", err)),
        None => zstd::bulk::decompress(compressed, decoded_length)
            .map_err(|err| corrupt("decompress chunk", err)),
    }
}
