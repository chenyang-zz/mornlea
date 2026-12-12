use super::*;

/// Encodes one chunk as a bounded `CHNK` envelope.
pub fn encode(save: &ChunkSave) -> StorageResult<Vec<u8>> {
    let logical_len = chunk_logical_len(save)?;
    let logical = append_logical(save.key, save.revision, &save.chunk);
    debug_assert_eq!(logical.len(), logical_len);
    let compressed = compress(&logical)?;
    if compressed.len() > MAX_COMPRESSED_CHUNK as usize {
        return Err(corrupt(
            "compressed chunk",
            format!("{} exceeds limit {MAX_COMPRESSED_CHUNK}", compressed.len()),
        ));
    }

    let mut payload = vec![0; ENVELOPE_LENGTH + compressed.len()];
    write_envelope(
        &mut payload,
        save.key,
        save.revision,
        logical_len,
        &compressed,
    );
    Ok(payload)
}

/// Verifies one `CHNK` envelope and reconstructs the requested chunk.
pub fn decode(key: ChunkKey, revision: u64, payload: &[u8]) -> StorageResult<ChunkSave> {
    decode_with(key, revision, payload, None)
}

pub(super) fn decode_with(
    key: ChunkKey,
    revision: u64,
    payload: &[u8],
    decompressor: Option<&mut zstd::bulk::Decompressor<'_>>,
) -> StorageResult<ChunkSave> {
    if revision == 0 {
        return Err(corrupt("chunk revision", "zero requested revision"));
    }
    let envelope = parse_and_decompress_envelope(payload, decompressor)?;
    if envelope.key != key || envelope.revision != revision {
        return Err(corrupt(
            "chunk envelope",
            "key or revision does not match request",
        ));
    }
    let chunk = decode_logical(key, revision, &envelope.bytes)?;
    validate_chunk(&chunk)?;
    Ok(ChunkSave {
        key,
        revision,
        chunk,
    })
}

/// Verifies one `CHNK` envelope and returns its identity and decompressed
/// `MCGC` logical payload. Length bounds are checked before decompression.
pub fn decode_envelope(payload: &[u8]) -> StorageResult<LogicalPayload> {
    parse_and_decompress_envelope(payload, None)
}

fn parse_and_decompress_envelope(
    payload: &[u8],
    decompressor: Option<&mut zstd::bulk::Decompressor<'_>>,
) -> StorageResult<LogicalPayload> {
    let mut envelope = ByteReader::new(payload);
    let magic = envelope
        .array::<4>()
        .map_err(|detail| corrupt("envelope magic", detail))?;
    if magic != ENVELOPE_MAGIC {
        return Err(corrupt("envelope magic", "unexpected magic"));
    }
    let key = decode_key(&mut envelope).map_err(|detail| corrupt("envelope key", detail))?;
    let revision = envelope
        .u64()
        .map_err(|detail| corrupt("envelope revision", detail))?;
    if revision == 0 {
        return Err(corrupt("envelope revision", "zero revision"));
    }
    let compression = envelope
        .u32()
        .map_err(|detail| corrupt("compression ID", detail))?;
    if compression != COMPRESSION_ZSTD {
        return Err(corrupt(
            "compression ID",
            format!("unknown compression ID {compression}"),
        ));
    }
    let decoded_length = envelope
        .u32()
        .map_err(|detail| corrupt("decoded length", detail))? as usize;
    if decoded_length > MAX_DECODED_CHUNK {
        return Err(corrupt(
            "decoded length",
            format!("{decoded_length} exceeds limit {MAX_DECODED_CHUNK}"),
        ));
    }
    let compressed_length = envelope
        .u32()
        .map_err(|detail| corrupt("compressed length", detail))?
        as usize;
    if compressed_length > MAX_COMPRESSED_CHUNK as usize {
        return Err(corrupt(
            "compressed length",
            format!("{compressed_length} exceeds limit {MAX_COMPRESSED_CHUNK}"),
        ));
    }
    if envelope.remaining() != compressed_length {
        return Err(corrupt(
            "compressed length",
            "does not match the envelope remainder",
        ));
    }
    let compressed = envelope
        .take_bytes(compressed_length)
        .map_err(|detail| corrupt("compressed bytes", detail))?;

    let bytes = decompress_with(compressed, decoded_length, decompressor)?;
    if bytes.len() != decoded_length {
        return Err(corrupt(
            "decoded length",
            "does not match the decompressed payload",
        ));
    }
    Ok(LogicalPayload {
        key,
        revision,
        bytes,
    })
}

pub(super) fn write_envelope(
    dst: &mut [u8],
    key: ChunkKey,
    revision: u64,
    logical_len: usize,
    compressed: &[u8],
) {
    let mut writer = SliceWriter::new(dst);
    writer.bytes(&ENVELOPE_MAGIC);
    writer.u32(key.dimension as u32);
    writer.u32(key.x as u32);
    writer.u32(key.z as u32);
    writer.u64(revision);
    writer.u32(COMPRESSION_ZSTD);
    writer.u32(logical_len as u32);
    writer.u32(compressed.len() as u32);
    writer.bytes(compressed);
    debug_assert_eq!(writer.pos(), ENVELOPE_LENGTH + compressed.len());
}

/// Decodes one chunk key: a dimension inside the allowlist plus coordinates.
pub(super) fn decode_key(reader: &mut ByteReader<'_>) -> Result<ChunkKey, String> {
    let dimension = reader.u32()? as i32;
    if !valid_dimension(dimension) {
        return Err(format!("unsupported dimension {dimension}"));
    }
    let x = reader.u32()? as i32;
    let z = reader.u32()? as i32;
    Ok(ChunkKey { dimension, x, z })
}
