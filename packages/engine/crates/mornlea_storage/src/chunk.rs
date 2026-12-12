//! `save.chunk`: the chunk save record (`CHNK` zstd envelope).
//!
//! One envelope is a fixed 44-byte
//! header followed by a zstd frame carrying an `MCGC` logical payload: the
//! chunk identity, one paletted-container snapshot per section, and the fixed
//! drop, furnace and chest slot arrays.
//!
//! Cross-language compatibility is defined at the logical/decode level. zstd
//! frames are self-describing, so each runtime reads the other's compressed
//! bytes while the `CHNK` and `MCGC` layouts remain fixed at schema 9.

use crate::bytes::{ByteReader, ByteWriter, SliceWriter};
use crate::error::{StorageError, StorageResult, corrupt, future_version};
use crate::items::{ITEM_COAL, ITEM_NONE, ItemStack};
use crate::region::{ChunkKey, MAX_COMPRESSED_CHUNK};

/// Schema written by the current encoder.
pub const CURRENT_SCHEMA: u32 = 9;

/// `CHNK` envelope version. A larger value is a future version; a smaller one is
/// unsupported rather than repairable.
pub const ENVELOPE_VERSION: u32 = 1;

/// Fixed `CHNK` envelope header length.
pub const ENVELOPE_LENGTH: usize = 44;

/// Compression ID of the frame after the header. Any other value is corrupt.
pub const COMPRESSION_ZSTD: u32 = 1;

/// Decoded ceiling for one chunk payload, shared by the encoder and the decoder.
pub const MAX_DECODED_CHUNK: usize = 2 << 20;

/// A chunk schema declared by a `CHNK` envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkSchema {
    /// A schema this reader deliberately retired.
    Retired(u32),
    /// The schema this reader accepts.
    Current,
    /// A schema newer than this reader.
    Future(u32),
}

const ENVELOPE_MAGIC: [u8; 4] = *b"CHNK";
const LOGICAL_MAGIC: [u8; 4] = *b"MCGC";

use domain::{BLOCKS_PER_SECTION, SECTIONS_PER_CHUNK, SectionView};
const DROPS_PER_CHUNK: usize = 32;
const FURNACES_PER_CHUNK: usize = 32;
const CHESTS_PER_CHUNK: usize = 16;
const CHEST_SLOTS: usize = 27;

/// Palette bound checked before any palette allocation.
const MAX_PALETTE_ENTRIES: usize = 1 << 8;
/// Packed-word bound checked before any packed allocation.
const MAX_PACKED_WORDS: usize = BLOCKS_PER_SECTION / 4;
/// Bits per block in direct storage.
const DIRECT_BITS: u8 = 15;

const FURNACE_SMELT_TICKS: u8 = 200;
const FURNACE_BURN_TICKS: u16 = 1600;

/// Dimension allowlist: only the overworld and `Depths` may be persisted.
const OVERWORLD: i32 = 0;
const DEPTHS: i32 = 1;

const FURNACE_BLOCK: u16 = 9;
const CHEST_BLOCK: u16 = 11;

/// Compression level mirroring the Go encoder's default (`SpeedDefault`).
const COMPRESSION_LEVEL: i32 = 3;

/// Storage form of one paletted section, matching `world.StorageKind`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageKind {
    /// One block ID for the whole section.
    Single = 0,
    /// Palette indices packed at 4 or 8 bits per block.
    Indexed = 1,
    /// Global block IDs packed at 15 bits per block.
    Direct = 2,
}

impl StorageKind {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Single),
            1 => Some(Self::Indexed),
            2 => Some(Self::Direct),
            _ => None,
        }
    }
}

/// One section's independent, verifiable block snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContainerSnapshot {
    pub kind: StorageKind,
    pub bits: u8,
    pub single: u16,
    pub palette: Vec<u16>,
    pub packed: Vec<u64>,
}

/// One fixed drop slot inside a chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DropSlot {
    pub generation: u32,
    pub active: bool,
    pub stack: ItemStack,
    pub block_index: u32,
    pub age_ticks: u32,
    pub pickup_delay_ticks: u8,
}

/// One fixed furnace slot inside a chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FurnaceSlot {
    pub generation: u32,
    pub active: bool,
    pub block_index: u32,
    pub input: ItemStack,
    pub fuel: ItemStack,
    pub output: ItemStack,
    pub progress_ticks: u8,
    pub burn_ticks: u16,
}

impl FurnaceSlot {
    /// Reports whether the slot satisfies the fixed furnace constraints. An
    /// inactive slot keeps only its generation; an active one must point at a
    /// registered generation, stay inside both tick ceilings, and hold a
    /// canonical input, fuel and output.
    pub fn is_valid(&self) -> bool {
        if !self.active {
            return *self
                == Self {
                    generation: self.generation,
                    ..Self::default()
                };
        }
        if self.generation == 0 {
            return false;
        }
        if self.progress_ticks >= FURNACE_SMELT_TICKS || self.burn_ticks > FURNACE_BURN_TICKS {
            return false;
        }
        valid_furnace_input(self.input)
            && self.fuel.is_valid()
            && (self.fuel.item == ITEM_NONE || self.fuel.item == ITEM_COAL)
            && valid_furnace_output(self.output)
    }
}

/// One fixed chest slot inside a chunk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChestSlot {
    pub generation: u32,
    pub active: bool,
    pub block_index: u32,
    pub items: [ItemStack; CHEST_SLOTS],
}

impl ChestSlot {
    /// Reports whether the slot satisfies the fixed chest constraints. An
    /// inactive slot keeps only its generation; an active one must have a
    /// registered generation and twenty-seven canonical item slots.
    pub fn is_valid(&self) -> bool {
        if !self.active {
            return *self
                == Self {
                    generation: self.generation,
                    ..Self::default()
                };
        }
        if self.generation == 0 {
            return false;
        }
        self.items.iter().all(ItemStack::is_valid)
    }
}

/// One chunk's persisted content: the section snapshots plus the fixed slot
/// arrays.
///
/// The chunk position is deliberately not stored here. The Go `world.Chunk`
/// carries its own `Pos`, so the Go encoder rejects a save whose chunk position
/// disagrees with the requested key; in this value model the key on
/// [`ChunkSave`] is the single source of truth, so that disagreement cannot be
/// constructed in the first place.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chunk {
    pub sections: Vec<ContainerSnapshot>,
    pub drops: Vec<DropSlot>,
    pub furnaces: Vec<FurnaceSlot>,
    pub chests: Vec<ChestSlot>,
}

/// One chunk save request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSave {
    pub key: ChunkKey,
    pub revision: u64,
    pub chunk: Chunk,
}

/// One caller-owned chunk compression and decompression context.
///
/// The struct owns bounded logical and compressed scratch plus one zstd context
/// pair reused across calls. It is not `Sync`: one context belongs to one caller,
/// and the `&mut self` borrow serializes access without an internal lock.
pub struct ChunkCodec {
    compressor: zstd::bulk::Compressor<'static>,
    decompressor: zstd::bulk::Decompressor<'static>,
    logical_scratch: Vec<u8>,
    compressed_scratch: Vec<u8>,
}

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

/// A decoded current-schema chunk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedChunk {
    pub key: ChunkKey,
    pub revision: u64,
    /// Always [`CURRENT_SCHEMA`].
    pub schema: u32,
    pub chunk: Chunk,
}

/// One verified `CHNK` envelope: the identity it declares plus the decompressed
/// `MCGC` logical payload, still at the schema the envelope carried.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalPayload {
    pub key: ChunkKey,
    pub revision: u64,
    pub schema: u32,
    pub bytes: Vec<u8>,
}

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

fn parse_and_decompress_envelope(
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

fn append_logical(key: ChunkKey, revision: u64, chunk: &Chunk) -> Vec<u8> {
    let mut logical = ByteWriter::new();
    write_logical_payload(&mut logical, key, revision, chunk);
    logical.into_vec()
}

fn fill_logical_scratch(scratch: &mut Vec<u8>, key: ChunkKey, revision: u64, chunk: &Chunk) {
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

fn write_envelope(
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

fn require_current_schema(schema: u32) -> StorageResult<()> {
    if schema > CURRENT_SCHEMA {
        return Err(future_version("chunk schema", schema));
    }
    if schema != CURRENT_SCHEMA {
        return Err(corrupt(
            "chunk schema",
            format!("unsupported schema {schema}"),
        ));
    }
    Ok(())
}

/// Rejects a save that could never be read back, before any allocation.
///
/// Key and revision admission stay here. Section, drop, furnace, chest, and
/// active-container checks are the same `validate_chunk` path decode uses, so
/// an encoder cannot publish a chunk the decoder would reject.
fn validate_save(save: &ChunkSave) -> StorageResult<()> {
    if save.revision == 0 {
        return Err(corrupt("chunk revision", "zero revision"));
    }
    if save.key.dimension != OVERWORLD && save.key.dimension != DEPTHS {
        return Err(corrupt(
            "chunk dimension",
            format!("unsupported chunk dimension {}", save.key.dimension),
        ));
    }
    validate_chunk(&save.chunk)
}

/// Rejects a chunk whose fixed slot arrays have the wrong length.
fn validate_chunk_shape(chunk: &Chunk) -> StorageResult<()> {
    if chunk.sections.len() != SECTIONS_PER_CHUNK {
        return Err(corrupt(
            "chunk sections",
            format!("{}, want {SECTIONS_PER_CHUNK}", chunk.sections.len()),
        ));
    }
    if chunk.drops.len() != DROPS_PER_CHUNK {
        return Err(corrupt(
            "chunk drops",
            format!("{}, want {DROPS_PER_CHUNK}", chunk.drops.len()),
        ));
    }
    if chunk.furnaces.len() != FURNACES_PER_CHUNK {
        return Err(corrupt(
            "chunk furnaces",
            format!("{}, want {FURNACES_PER_CHUNK}", chunk.furnaces.len()),
        ));
    }
    if chunk.chests.len() != CHESTS_PER_CHUNK {
        return Err(corrupt(
            "chunk chests",
            format!("{}, want {CHESTS_PER_CHUNK}", chunk.chests.len()),
        ));
    }
    Ok(())
}

/// Rejects a chunk that decodes but could not have been a live chunk: every
/// section snapshot must be a loadable container, and every active furnace or
/// chest slot must point at a matching block inside the chunk.
///
/// The derived height map the Go side rebuilds here is not persisted, so it is
/// not modeled.
fn validate_chunk(chunk: &Chunk) -> StorageResult<()> {
    validate_chunk_shape(chunk)?;
    // One domain section per snapshot. Active containers read `block_at`
    // instead of scanning the 98,304 cells into a dense buffer.
    let mut sections = Vec::with_capacity(chunk.sections.len());
    for (index, snapshot) in chunk.sections.iter().enumerate() {
        sections.push(checked_section(snapshot).map_err(|err| match err {
            StorageError::Corrupt(detail) => {
                let detail = detail.strip_prefix("section: ").unwrap_or(detail.as_str());
                corrupt("section", format!("{index}: {detail}"))
            }
            other => other,
        })?);
    }
    for (slot, drop) in chunk.drops.iter().enumerate() {
        validate_drop_slot(drop)
            .map_err(|detail| corrupt("drop slot", format!("{slot}: {detail}")))?;
    }
    let mut seen_furnaces: Vec<u32> = Vec::new();
    for (slot, furnace) in chunk.furnaces.iter().enumerate() {
        if !furnace.is_valid() {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} is not a valid fixed slot"),
            ));
        }
        if !furnace.active {
            continue;
        }
        let (section, local) = split_block_index(furnace.block_index).ok_or_else(|| {
            corrupt(
                "furnace slot",
                format!("{slot} block index is outside the chunk"),
            )
        })?;
        if seen_furnaces.contains(&furnace.block_index) {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} shares block index {}", furnace.block_index),
            ));
        }
        seen_furnaces.push(furnace.block_index);
        if sections[section].block_at(local) != Some(FURNACE_BLOCK) {
            return Err(corrupt(
                "furnace slot",
                format!("{slot} does not point at a furnace block"),
            ));
        }
    }
    let mut seen_chests: Vec<u32> = Vec::new();
    for (slot, chest) in chunk.chests.iter().enumerate() {
        if !chest.is_valid() {
            return Err(corrupt(
                "chest slot",
                format!("{slot} is not a valid fixed slot"),
            ));
        }
        if !chest.active {
            continue;
        }
        let (section, local) = split_block_index(chest.block_index).ok_or_else(|| {
            corrupt(
                "chest slot",
                format!("{slot} block index is outside the chunk"),
            )
        })?;
        if seen_chests.contains(&chest.block_index) {
            return Err(corrupt(
                "chest slot",
                format!("{slot} shares block index {}", chest.block_index),
            ));
        }
        seen_chests.push(chest.block_index);
        if sections[section].block_at(local) != Some(CHEST_BLOCK) {
            return Err(corrupt(
                "chest slot",
                format!("{slot} does not point at a chest block"),
            ));
        }
    }
    Ok(())
}

/// Reports whether the input slot is empty or holds a registered smelting input.
fn valid_furnace_input(stack: ItemStack) -> bool {
    if !stack.is_valid() {
        return false;
    }
    if stack.item == ITEM_NONE {
        return true;
    }
    domain::smelting_output(stack.item).is_some()
}

/// Reports whether the output slot is empty or holds a smelting product.
fn valid_furnace_output(stack: ItemStack) -> bool {
    if !stack.is_valid() {
        return false;
    }
    stack.item == ITEM_NONE || domain::is_smelting_product(stack.item)
}

/// Splits a compact chunk block index into a section index and a linear index
/// inside that section, or reports that it lies outside the chunk.
fn split_block_index(index: u32) -> Option<(usize, usize)> {
    let index = index as usize;
    if index >= SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION {
        return None;
    }
    Some((index / BLOCKS_PER_SECTION, index % BLOCKS_PER_SECTION))
}

/// Borrows a checked snapshot without copying its palette or packed words.
pub fn checked_section(raw: &ContainerSnapshot) -> StorageResult<SectionView<'_>> {
    match raw.kind {
        StorageKind::Single if raw.bits == 0 && raw.palette.is_empty() && raw.packed.is_empty() => {
            SectionView::single(raw.single)
        }
        StorageKind::Indexed if raw.single == 0 => {
            SectionView::indexed(raw.bits, &raw.palette, &raw.packed)
        }
        StorageKind::Direct
            if raw.bits == DIRECT_BITS && raw.single == 0 && raw.palette.is_empty() =>
        {
            SectionView::direct(&raw.packed)
        }
        _ => return Err(corrupt("section", "fields do not match storage mode")),
    }
    .map_err(|error| corrupt("section", format!("{error:?}")))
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

/// Decodes one chunk key: a dimension inside the allowlist plus coordinates.
fn decode_key(reader: &mut ByteReader<'_>) -> Result<ChunkKey, String> {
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

fn append_section(dst: &mut ByteWriter, index: u32, snapshot: &ContainerSnapshot) {
    dst.u32(index);
    dst.u8(snapshot.kind as u8);
    dst.u8(snapshot.bits);
    dst.u16(snapshot.single);
    dst.u32(snapshot.palette.len() as u32);
    for id in &snapshot.palette {
        dst.u16(*id);
    }
    dst.u32(snapshot.packed.len() as u32);
    for word in &snapshot.packed {
        dst.u64(*word);
    }
}

fn append_drop_slot(dst: &mut ByteWriter, drop: &DropSlot) {
    dst.u32(drop.generation);
    dst.u8(u8::from(drop.active));
    dst.u16(drop.stack.item);
    dst.u8(drop.stack.count);
    dst.u16(drop.stack.durability);
    dst.u32(drop.block_index);
    dst.u32(drop.age_ticks);
    dst.u8(drop.pickup_delay_ticks);
}

fn append_furnace_slot(dst: &mut ByteWriter, furnace: &FurnaceSlot) {
    dst.u32(furnace.generation);
    dst.u8(u8::from(furnace.active));
    dst.u32(furnace.block_index);
    for stack in [furnace.input, furnace.fuel, furnace.output] {
        dst.u16(stack.item);
        dst.u8(stack.count);
    }
    dst.u8(furnace.progress_ticks);
    dst.u16(furnace.burn_ticks);
}

fn append_chest_slot(dst: &mut ByteWriter, chest: &ChestSlot) {
    dst.u32(chest.generation);
    dst.u8(u8::from(chest.active));
    dst.u32(chest.block_index);
    for stack in &chest.items {
        dst.u16(stack.item);
        dst.u8(stack.count);
        dst.u16(stack.durability);
    }
}

/// Decodes one drop slot at the current layout and validates it.
fn decode_drop_slot(reader: &mut ByteReader<'_>) -> Result<DropSlot, String> {
    let mut drop = DropSlot {
        generation: reader.u32()?,
        ..DropSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("invalid drop active flag {active}"));
    }
    drop.active = active == 1;
    drop.stack.item = reader.u16()?;
    drop.stack.count = reader.u8()?;
    drop.stack.durability = reader.u16()?;
    drop.block_index = reader.u32()?;
    drop.age_ticks = reader.u32()?;
    drop.pickup_delay_ticks = reader.u8()?;
    validate_drop_slot(&drop)?;
    Ok(drop)
}

/// Checks an active drop slot's fixed field bounds; an inactive slot keeps only
/// its generation.
fn validate_drop_slot(drop: &DropSlot) -> Result<(), String> {
    if !drop.active {
        return Ok(());
    }
    if drop.generation == 0 {
        return Err("active drop slot has zero generation".to_owned());
    }
    if !drop.stack.is_valid() {
        return Err("drop stack is invalid".to_owned());
    }
    if drop.block_index >= (SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION) as u32 {
        return Err(format!(
            "drop block index {} is outside the chunk",
            drop.block_index
        ));
    }
    Ok(())
}

/// Decodes one furnace slot and validates it.
fn decode_furnace_slot(reader: &mut ByteReader<'_>) -> Result<FurnaceSlot, String> {
    let mut furnace = FurnaceSlot {
        generation: reader.u32()?,
        ..FurnaceSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("furnace active flag {active} is not 0 or 1"));
    }
    furnace.active = active == 1;
    furnace.block_index = reader.u32()?;
    for stack in [&mut furnace.input, &mut furnace.fuel, &mut furnace.output] {
        stack.item = reader.u16()?;
        stack.count = reader.u8()?;
    }
    furnace.progress_ticks = reader.u8()?;
    furnace.burn_ticks = reader.u16()?;
    if !furnace.is_valid() {
        return Err("furnace slot is not a valid fixed slot".to_owned());
    }
    Ok(furnace)
}

/// Decodes one chest slot and validates it.
fn decode_chest_slot(reader: &mut ByteReader<'_>) -> Result<ChestSlot, String> {
    let mut chest = ChestSlot {
        generation: reader.u32()?,
        ..ChestSlot::default()
    };
    let active = reader.u8()?;
    if active > 1 {
        return Err(format!("chest active flag {active} is not 0 or 1"));
    }
    chest.active = active == 1;
    chest.block_index = reader.u32()?;
    for stack in &mut chest.items {
        stack.item = reader.u16()?;
        stack.count = reader.u8()?;
        stack.durability = reader.u16()?;
    }
    if !chest.is_valid() {
        return Err("chest slot is not a valid fixed slot".to_owned());
    }
    Ok(chest)
}

/// Compresses one logical payload into a single-frame zstd stream.
///
/// The settings mirror the Go encoder: one worker and the content checksum
/// enabled, with the exact logical length pledged so the frame carries its
/// content size. The compressed block payload legitimately differs from the Go
/// encoder's; see the module documentation.
fn compress(logical: &[u8]) -> StorageResult<Vec<u8>> {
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
fn decompress_with(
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
#[cfg(test)]
mod tests {
    use super::*;
    use crate::StorageError;
    use crate::items::{ITEM_STONE, ITEM_STONE_PICKAXE};

    fn empty_slot_arrays() -> (Vec<DropSlot>, Vec<FurnaceSlot>, Vec<ChestSlot>) {
        (
            vec![DropSlot::default(); DROPS_PER_CHUNK],
            vec![FurnaceSlot::default(); FURNACES_PER_CHUNK],
            vec![ChestSlot::default(); CHESTS_PER_CHUNK],
        )
    }

    fn air_chunk() -> Chunk {
        let (drops, furnaces, chests) = empty_slot_arrays();
        Chunk {
            sections: vec![
                ContainerSnapshot {
                    kind: StorageKind::Single,
                    bits: 0,
                    single: 0,
                    palette: Vec::new(),
                    packed: Vec::new(),
                };
                SECTIONS_PER_CHUNK
            ],
            drops,
            furnaces,
            chests,
        }
    }

    #[test]
    fn envelope_layout_is_the_frozen_forty_four_bytes() {
        let save = ChunkSave {
            key: ChunkKey {
                dimension: OVERWORLD,
                x: -3,
                z: 7,
            },
            revision: 19,
            chunk: air_chunk(),
        };
        let encoded = encode(&save).expect("encode air chunk");
        assert_eq!(&encoded[..4], b"CHNK");
        assert_eq!(
            u32::from_le_bytes(encoded[4..8].try_into().unwrap()),
            ENVELOPE_VERSION
        );
        assert_eq!(
            u32::from_le_bytes(encoded[8..12].try_into().unwrap()),
            CURRENT_SCHEMA
        );
        assert_eq!(u32::from_le_bytes(encoded[12..16].try_into().unwrap()), 0);
        assert_eq!(
            u32::from_le_bytes(encoded[16..20].try_into().unwrap()),
            (-3i32) as u32
        );
        assert_eq!(u32::from_le_bytes(encoded[20..24].try_into().unwrap()), 7);
        assert_eq!(u64::from_le_bytes(encoded[24..32].try_into().unwrap()), 19);
        assert_eq!(
            u32::from_le_bytes(encoded[32..36].try_into().unwrap()),
            COMPRESSION_ZSTD
        );
        // The current schema always writes every container section: 24 fixed
        // sixteen-byte single-storage records, then the fixed drop, furnace and
        // chest slot arrays.
        let logical_length = 32
            + SECTIONS_PER_CHUNK * 16
            + DROPS_PER_CHUNK * 19
            + FURNACES_PER_CHUNK * 21
            + CHESTS_PER_CHUNK * (9 + CHEST_SLOTS * 5);
        assert_eq!(
            u32::from_le_bytes(encoded[36..40].try_into().unwrap()) as usize,
            logical_length
        );
        assert_eq!(
            u32::from_le_bytes(encoded[40..44].try_into().unwrap()) as usize,
            encoded.len() - ENVELOPE_LENGTH
        );
    }

    #[test]
    fn air_chunk_round_trips() {
        let save = ChunkSave {
            key: ChunkKey {
                dimension: DEPTHS,
                x: 12,
                z: -40,
            },
            revision: 3,
            chunk: air_chunk(),
        };
        let encoded = encode(&save).expect("encode");
        let decoded = decode(save.key, save.revision, &encoded).expect("decode");
        assert_eq!(decoded.chunk, save.chunk);
        assert_eq!(decoded.schema, CURRENT_SCHEMA);
    }

    #[test]
    fn reusable_codec_keeps_logical_scratch_allocation() {
        let save = ChunkSave {
            key: ChunkKey {
                dimension: OVERWORLD,
                x: 1,
                z: 2,
            },
            revision: 1,
            chunk: air_chunk(),
        };
        let mut codec = ChunkCodec::try_new().expect("create codec");
        let mut output = [0u8; 4096];
        codec.encode_into(&save, &mut output).expect("first encode");
        let original = codec.logical_scratch.as_ptr();
        let capacity = codec.logical_scratch.capacity();
        assert!(capacity > 0);
        codec
            .encode_into(&save, &mut output)
            .expect("second encode");
        assert_eq!(codec.logical_scratch.as_ptr(), original);
        assert_eq!(codec.logical_scratch.capacity(), capacity);
    }

    #[test]
    fn packed_word_layout_never_crosses_a_word_boundary() {
        let mut packed = vec![0; 256];
        packed[0] = 1u64 << 60;
        packed[1] = 2;
        let section = SectionView::indexed(4, &[0, 18, 89], &packed).unwrap();
        assert_eq!(section.block_at(15), Some(18));
        assert_eq!(section.block_at(16), Some(89));
        assert_eq!(section.block_at(4096), None);
    }

    #[test]
    fn split_block_index_covers_the_whole_chunk() {
        assert_eq!(split_block_index(0), Some((0, 0)));
        assert_eq!(split_block_index(4095), Some((0, 4095)));
        assert_eq!(split_block_index(4096), Some((1, 0)));
        assert_eq!(
            split_block_index((SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION - 1) as u32),
            Some((SECTIONS_PER_CHUNK - 1, BLOCKS_PER_SECTION - 1))
        );
        assert_eq!(
            split_block_index((SECTIONS_PER_CHUNK * BLOCKS_PER_SECTION) as u32),
            None
        );
    }

    #[test]
    fn inactive_slots_keep_only_their_generation() {
        let furnace = FurnaceSlot {
            generation: 4,
            ..FurnaceSlot::default()
        };
        assert!(furnace.is_valid());
        assert!(
            !FurnaceSlot {
                block_index: 9,
                ..furnace
            }
            .is_valid()
        );
        let chest = ChestSlot {
            generation: 4,
            ..ChestSlot::default()
        };
        assert!(chest.is_valid());
        assert!(
            !ChestSlot {
                block_index: 9,
                ..chest
            }
            .is_valid()
        );
    }

    #[test]
    fn furnace_fuel_and_output_whitelists_are_enforced() {
        let base = FurnaceSlot {
            generation: 1,
            active: true,
            block_index: 0,
            input: ItemStack {
                item: ITEM_NONE,
                count: 0,
                durability: 0,
            },
            fuel: ItemStack {
                item: ITEM_COAL,
                count: 1,
                durability: 0,
            },
            output: ItemStack::default(),
            progress_ticks: 0,
            burn_ticks: 0,
        };
        assert!(base.is_valid());
        assert!(
            !FurnaceSlot {
                fuel: ItemStack {
                    item: ITEM_STONE_PICKAXE,
                    count: 1,
                    durability: 131,
                },
                ..base
            }
            .is_valid()
        );
        assert!(
            !FurnaceSlot {
                output: ItemStack {
                    item: ITEM_STONE,
                    count: 1,
                    durability: 0,
                },
                ..base
            }
            .is_valid()
        );
        assert!(
            !FurnaceSlot {
                input: ItemStack {
                    item: ITEM_STONE,
                    count: 1,
                    durability: 0,
                },
                ..base
            }
            .is_valid()
        );
    }

    #[test]
    fn dimension_allowlist_rejects_beyond_depths() {
        let mut save = ChunkSave {
            key: ChunkKey {
                dimension: DEPTHS,
                x: 0,
                z: 0,
            },
            revision: 1,
            chunk: air_chunk(),
        };
        assert!(encode(&save).is_ok());
        save.key.dimension = 2;
        assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));
    }

    /// An active slot that points at air is not a readable aggregate, so the
    /// encoder rejects it before any bytes are published.
    #[test]
    fn active_container_slots_must_point_at_their_block() {
        let mut chunk = air_chunk();
        chunk.furnaces[0] = FurnaceSlot {
            generation: 2,
            active: true,
            block_index: 0,
            input: ItemStack::default(),
            fuel: ItemStack::default(),
            output: ItemStack::default(),
            progress_ticks: 0,
            burn_ticks: 0,
        };
        let save = ChunkSave {
            key: ChunkKey {
                dimension: OVERWORLD,
                x: 0,
                z: 0,
            },
            revision: 1,
            chunk: chunk.clone(),
        };
        assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));

        let mut chunk = air_chunk();
        chunk.chests[0] = ChestSlot {
            generation: 2,
            active: true,
            block_index: 0,
            items: [ItemStack::default(); CHEST_SLOTS],
        };
        let save = ChunkSave {
            key: ChunkKey {
                dimension: OVERWORLD,
                x: 0,
                z: 0,
            },
            revision: 1,
            chunk,
        };
        assert!(matches!(encode(&save), Err(StorageError::Corrupt(_))));
    }
}
