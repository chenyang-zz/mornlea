use super::*;

/// Encodes one chunk as the bounded, versioned `CHNK` envelope at the current
/// schema.
pub fn encode(save: &ChunkSave) -> StorageResult<Vec<u8>> {
    encode_at_schema(save, CURRENT_SCHEMA)
}

/// Encodes at the current schema. Any other schema is rejected.
pub fn encode_at_schema(save: &ChunkSave, schema: u32) -> StorageResult<Vec<u8>> {
    require_current_schema(schema)?;
    let logical_len = chunk_logical_len(save, schema)?;
    let logical = append_logical(save.key, save.revision, &save.chunk);
    debug_assert_eq!(logical.len(), logical_len);
    let compressed = compress(&logical)?;
    if compressed.len() > MAX_COMPRESSED_CHUNK as usize {
        return Err(corrupt(
            "compressed chunk",
            format!("{} exceeds limit {MAX_COMPRESSED_CHUNK}", compressed.len()),
        ));
    }

    let mut payload = ByteWriter::new();
    payload.bytes(&ENVELOPE_MAGIC);
    payload.u32(ENVELOPE_VERSION);
    payload.u32(schema);
    payload.u32(save.key.dimension as u32);
    payload.u32(save.key.x as u32);
    payload.u32(save.key.z as u32);
    payload.u64(save.revision);
    payload.u32(COMPRESSION_ZSTD);
    payload.u32(logical.len() as u32);
    payload.u32(compressed.len() as u32);
    payload.bytes(&compressed);
    Ok(payload.into_vec())
}

/// Verifies one `CHNK` envelope and reconstructs an independent chunk.
///
/// `key` and `revision` must be the requested identity: a record for a different
/// chunk is rejected rather than silently loaded.
pub fn decode(key: ChunkKey, revision: u64, payload: &[u8]) -> StorageResult<DecodedChunk> {
    if revision == 0 {
        return Err(corrupt("chunk revision", "zero requested revision"));
    }
    let envelope = decode_envelope(payload)?;
    if envelope.key != key || envelope.revision != revision {
        return Err(corrupt(
            "chunk envelope",
            "key or revision does not match request",
        ));
    }
    let chunk = decode_logical(
        envelope.key,
        envelope.revision,
        envelope.schema,
        &envelope.bytes,
    )?;
    validate_chunk(&chunk)?;
    Ok(DecodedChunk {
        key: envelope.key,
        revision: envelope.revision,
        schema: CURRENT_SCHEMA,
        chunk,
    })
}

/// Verifies one `CHNK` envelope and returns the decompressed `MCGC` logical
/// payload with the identity and schema it declares.
///
/// This is the envelope layer standing on its own. Contract tests use it to
/// obtain the exact logical bytes a committed Go fixture carries, so decode
/// exactness can be proven byte for byte against [`encode_logical`]. Every
/// length and version bound is checked before any allocation or decompression.
pub fn decode_envelope(payload: &[u8]) -> StorageResult<LogicalPayload> {
    parse_and_decompress_envelope(payload, None)
}

/// Inspects the `CHNK` magic, envelope version, and declared schema without
/// decompressing the record.
pub fn inspect_schema(payload: &[u8]) -> StorageResult<ChunkSchema> {
    let schema = read_schema(&mut ByteReader::new(payload))?;
    if schema == 0 {
        return Err(corrupt("chunk schema", "zero schema"));
    }
    Ok(if schema > CURRENT_SCHEMA {
        ChunkSchema::Future(schema)
    } else if schema < CURRENT_SCHEMA {
        ChunkSchema::Retired(schema)
    } else {
        ChunkSchema::Current
    })
}

fn read_schema(envelope: &mut ByteReader<'_>) -> StorageResult<u32> {
    let magic = envelope
        .array::<4>()
        .map_err(|detail| corrupt("envelope magic", detail))?;
    if magic != ENVELOPE_MAGIC {
        return Err(corrupt("envelope magic", "unexpected magic"));
    }
    let version = envelope
        .u32()
        .map_err(|detail| corrupt("envelope version", detail))?;
    if version > ENVELOPE_VERSION {
        return Err(future_version("envelope version", version));
    }
    if version != ENVELOPE_VERSION {
        return Err(corrupt(
            "envelope version",
            format!("unsupported version {version}"),
        ));
    }
    envelope
        .u32()
        .map_err(|detail| corrupt("envelope schema", detail))
}

pub(super) fn parse_and_decompress_envelope(
    payload: &[u8],
    decompressor: Option<&mut zstd::bulk::Decompressor<'_>>,
) -> StorageResult<LogicalPayload> {
    let mut envelope = ByteReader::new(payload);
    let schema = read_schema(&mut envelope)?;
    require_current_schema(schema)?;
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
        schema,
        bytes,
    })
}

pub(super) fn write_envelope(
    dst: &mut [u8],
    schema: u32,
    key: ChunkKey,
    revision: u64,
    logical_len: usize,
    compressed: &[u8],
) -> StorageResult<()> {
    let mut writer = SliceWriter::new(dst);
    writer.bytes(&ENVELOPE_MAGIC);
    writer.u32(ENVELOPE_VERSION);
    writer.u32(schema);
    writer.u32(key.dimension as u32);
    writer.u32(key.x as u32);
    writer.u32(key.z as u32);
    writer.u64(revision);
    writer.u32(COMPRESSION_ZSTD);
    writer.u32(logical_len as u32);
    writer.u32(compressed.len() as u32);
    writer.bytes(compressed);
    debug_assert_eq!(writer.pos(), ENVELOPE_LENGTH + compressed.len());
    Ok(())
}

/// Decodes one chunk key: a dimension inside the allowlist plus coordinates.
pub(super) fn decode_key(reader: &mut ByteReader<'_>) -> Result<ChunkKey, String> {
    let dimension = reader.u32()? as i32;
    // Only the overworld and `Depths` may be persisted; anything else is
    // corruption rather than a value to guess a dimension for.
    if dimension > DEPTHS {
        return Err(format!("unsupported dimension {dimension}"));
    }
    let x = reader.u32()? as i32;
    let z = reader.u32()? as i32;
    Ok(ChunkKey { dimension, x, z })
}
