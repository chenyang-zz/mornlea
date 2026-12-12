use super::*;

/// Reports the exact current `MCGC` payload length for a [`ChunkSave`].
pub fn chunk_logical_len(save: &ChunkSave, schema: u32) -> StorageResult<usize> {
    require_current_schema(schema)?;
    validate_save(save)?;
    logical_payload_len(&save.chunk)
}

/// Wire length of one logical payload after validation; no dense block expansion.
fn logical_payload_len(chunk: &Chunk) -> StorageResult<usize> {
    let mut total = LOGICAL_HEADER_LEN;
    for (index, section) in chunk.sections.iter().enumerate() {
        total = total
            .checked_add(section_wire_len(section)?)
            .ok_or_else(|| corrupt("logical payload length", "overflow"))?;
        if total > MAX_DECODED_CHUNK {
            return Err(corrupt(
                "decoded chunk",
                format!("{total} exceeds limit {MAX_DECODED_CHUNK} at section {index}"),
            ));
        }
    }
    total = total
        .checked_add(
            DROPS_PER_CHUNK
                .checked_mul(DROP_SLOT_WITH_DURABILITY_LEN)
                .ok_or_else(|| corrupt("logical payload length", "overflow"))?,
        )
        .and_then(|n| n.checked_add(FURNACES_PER_CHUNK.checked_mul(FURNACE_SLOT_LEN)?))
        .and_then(|n| n.checked_add(CHESTS_PER_CHUNK.checked_mul(CHEST_SLOT_LEN)?))
        .ok_or_else(|| corrupt("logical payload length", "overflow"))?;
    if total > MAX_DECODED_CHUNK {
        return Err(corrupt(
            "decoded chunk",
            format!("{total} exceeds limit {MAX_DECODED_CHUNK}"),
        ));
    }
    Ok(total)
}

/// `MCGC` header: magic, schema, key, revision, and section count.
const LOGICAL_HEADER_LEN: usize = 32;

const DROP_SLOT_WITH_DURABILITY_LEN: usize = 19;

const FURNACE_SLOT_LEN: usize = 21;

const CHEST_SLOT_LEN: usize = 144;

/// Fixed-prefix section record plus palette and packed payload sizes.
fn section_wire_len(section: &ContainerSnapshot) -> StorageResult<usize> {
    let palette_bytes = section
        .palette
        .len()
        .checked_mul(2)
        .ok_or_else(|| corrupt("section wire length", "overflow"))?;
    let packed_bytes = section
        .packed
        .len()
        .checked_mul(8)
        .ok_or_else(|| corrupt("section wire length", "overflow"))?;
    let base = 16usize;
    base.checked_add(palette_bytes)
        .and_then(|n| n.checked_add(packed_bytes))
        .ok_or_else(|| corrupt("section wire length", "overflow"))
}

/// Hidden wire sum without validation; contract tests use this to prove the
/// decoded cap and checked arithmetic on impossible shapes.
#[doc(hidden)]
pub fn chunk_logical_wire_len_for_test(chunk: &Chunk, schema: u32) -> StorageResult<usize> {
    require_current_schema(schema)?;
    logical_payload_len(chunk)
}

pub fn encode_logical(
    key: ChunkKey,
    revision: u64,
    chunk: &Chunk,
    schema: u32,
) -> StorageResult<Vec<u8>> {
    require_current_schema(schema)?;
    if key.dimension != OVERWORLD && key.dimension != DEPTHS {
        return Err(corrupt(
            "chunk dimension",
            format!("unsupported chunk dimension {}", key.dimension),
        ));
    }
    if revision == 0 {
        return Err(corrupt("chunk revision", "zero revision"));
    }
    validate_chunk(chunk)?;
    Ok(append_logical(key, revision, chunk))
}

pub(super) fn append_logical(key: ChunkKey, revision: u64, chunk: &Chunk) -> Vec<u8> {
    let mut logical = ByteWriter::new();
    write_logical_payload(&mut logical, key, revision, chunk);
    logical.into_vec()
}

pub(super) fn fill_logical_scratch(
    scratch: &mut Vec<u8>,
    key: ChunkKey,
    revision: u64,
    chunk: &Chunk,
) {
    let mut logical = ByteWriter::from_vec(std::mem::take(scratch));
    write_logical_payload(&mut logical, key, revision, chunk);
    *scratch = logical.into_vec();
}

fn write_logical_payload(logical: &mut ByteWriter, key: ChunkKey, revision: u64, chunk: &Chunk) {
    logical.bytes(&LOGICAL_MAGIC);
    logical.u32(CURRENT_SCHEMA);
    logical.u32(key.dimension as u32);
    logical.u32(key.x as u32);
    logical.u32(key.z as u32);
    logical.u64(revision);
    logical.u32(SECTIONS_PER_CHUNK as u32);
    for (index, section) in chunk.sections.iter().enumerate() {
        append_section(logical, index as u32, section);
    }
    for drop in &chunk.drops {
        append_drop_slot(logical, drop);
    }
    for furnace in &chunk.furnaces {
        append_furnace_slot(logical, furnace);
    }
    for chest in &chunk.chests {
        append_chest_slot(logical, chest);
    }
}

/// Parses one current-schema `MCGC` logical payload.
///
/// The chunk identity inside the payload must match the requested one, and the
/// declared schema must match `schema`; a mismatch is corruption rather than a
/// reason to guess.
pub fn decode_logical(
    key: ChunkKey,
    revision: u64,
    schema: u32,
    data: &[u8],
) -> StorageResult<Chunk> {
    require_current_schema(schema)?;
    let mut logical = ByteReader::new(data);
    let magic = logical
        .array::<4>()
        .map_err(|detail| corrupt("logical magic", detail))?;
    if magic != LOGICAL_MAGIC {
        return Err(corrupt("logical magic", "unexpected magic"));
    }
    let declared = logical
        .u32()
        .map_err(|detail| corrupt("logical schema", detail))?;
    if declared != schema {
        return Err(corrupt(
            "logical schema",
            "does not match the envelope schema",
        ));
    }
    let payload_key = decode_key(&mut logical).map_err(|detail| corrupt("logical key", detail))?;
    let payload_revision = logical
        .u64()
        .map_err(|detail| corrupt("logical revision", detail))?;
    if payload_key != key || payload_revision != revision {
        return Err(corrupt(
            "logical key",
            "key or revision does not match the envelope",
        ));
    }
    let count = logical
        .u32()
        .map_err(|detail| corrupt("section count", detail))? as usize;
    if count != SECTIONS_PER_CHUNK {
        return Err(corrupt(
            "section count",
            format!("{count}, want {SECTIONS_PER_CHUNK}"),
        ));
    }

    let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for index in 0..SECTIONS_PER_CHUNK {
        let section_index = logical
            .u32()
            .map_err(|detail| corrupt("section index", detail))?
            as usize;
        if section_index != index {
            return Err(corrupt(
                "section index",
                format!("{section_index} at position {index}"),
            ));
        }
        let section = decode_container_snapshot(&mut logical)
            .map_err(|detail| corrupt("section", format!("{index}: {detail}")))?;
        sections.push(section);
    }
    let mut drops = Vec::with_capacity(DROPS_PER_CHUNK);
    for slot in 0..DROPS_PER_CHUNK {
        drops.push(
            decode_drop_slot(&mut logical)
                .map_err(|detail| corrupt("drop slot", format!("{slot}: {detail}")))?,
        );
    }
    let mut furnaces = Vec::with_capacity(FURNACES_PER_CHUNK);
    for slot in 0..FURNACES_PER_CHUNK {
        furnaces.push(
            decode_furnace_slot(&mut logical)
                .map_err(|detail| corrupt("furnace slot", format!("{slot}: {detail}")))?,
        );
    }
    let mut chests = Vec::with_capacity(CHESTS_PER_CHUNK);
    for slot in 0..CHESTS_PER_CHUNK {
        chests.push(
            decode_chest_slot(&mut logical)
                .map_err(|detail| corrupt("chest slot", format!("{slot}: {detail}")))?,
        );
    }
    if logical.remaining() != 0 {
        return Err(corrupt("logical payload", "trailing bytes"));
    }
    Ok(Chunk {
        sections,
        drops,
        furnaces,
        chests,
    })
}

/// Decodes one section snapshot, checking every bound before the matching
/// allocation.
fn decode_container_snapshot(reader: &mut ByteReader<'_>) -> Result<ContainerSnapshot, String> {
    let kind = reader.u8()?;
    let bits = reader.u8()?;
    let single = reader.u16()?;
    let palette_length = reader.u32()? as usize;
    if palette_length > MAX_PALETTE_ENTRIES {
        return Err(format!(
            "palette length {palette_length} exceeds bound {MAX_PALETTE_ENTRIES}"
        ));
    }
    // Four bytes for the packed length must survive the palette read.
    if reader.remaining() < palette_length * 2 + 4 {
        return Err("unexpected end of record".to_owned());
    }
    let mut palette = Vec::with_capacity(palette_length);
    for _ in 0..palette_length {
        palette.push(reader.u16()?);
    }
    let packed_length = reader.u32()? as usize;
    if packed_length > MAX_PACKED_WORDS {
        return Err(format!(
            "packed length {packed_length} exceeds bound {MAX_PACKED_WORDS}"
        ));
    }
    if reader.remaining() < packed_length * 8 {
        return Err("unexpected end of record".to_owned());
    }
    let mut packed = Vec::with_capacity(packed_length);
    for _ in 0..packed_length {
        packed.push(reader.u64()?);
    }
    let kind =
        StorageKind::from_u8(kind).ok_or_else(|| format!("unknown snapshot storage {kind}"))?;
    Ok(ContainerSnapshot {
        kind,
        bits,
        single,
        palette,
        packed,
    })
}
