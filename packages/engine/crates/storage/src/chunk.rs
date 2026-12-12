//! `save.chunk`: the chunk save record (`CHNK` zstd envelope).
//!
//! A 36-byte envelope header precedes a zstd frame carrying the `MCGC` logical
//! payload. The payload holds the chunk identity, one paletted-container
//! snapshot per section, and the fixed drop, furnace and chest slot arrays.

use crate::bytes::{ByteReader, ByteWriter, SliceWriter};
use crate::error::{StorageError, StorageResult, corrupt};
use crate::items::{ITEM_COAL, ITEM_NONE, ItemStack};
use crate::region::{ChunkKey, MAX_COMPRESSED_CHUNK};

mod codec;
use codec::{compress, decompress_with};
mod envelope;
pub use envelope::{decode, decode_envelope, encode};
use envelope::{decode_key, decode_with, write_envelope};
mod logical;
use logical::{append_logical, fill_logical_scratch};
pub use logical::{
    chunk_logical_len, chunk_logical_wire_len_for_test, decode_logical, encode_logical,
};
mod validation;
pub use validation::checked_section;
use validation::{
    valid_dimension, valid_furnace_input, valid_furnace_output, validate_chunk, validate_save,
};
mod slots;
use slots::{
    append_chest_slot, append_drop_slot, append_furnace_slot, append_section, decode_chest_slot,
    decode_drop_slot, decode_furnace_slot, validate_drop_slot,
};

/// Fixed `CHNK` envelope header length.
pub const ENVELOPE_LENGTH: usize = 36;

/// Compression ID of the frame after the header. Any other value is corrupt.
pub const COMPRESSION_ZSTD: u32 = 1;

/// Decoded ceiling for one chunk payload, shared by the encoder and the decoder.
pub const MAX_DECODED_CHUNK: usize = 2 << 20;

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

const COMPRESSION_LEVEL: i32 = 3;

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
/// [`ChunkSave`] owns the chunk key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chunk {
    pub sections: Vec<ContainerSnapshot>,
    pub drops: Vec<DropSlot>,
    pub furnaces: Vec<FurnaceSlot>,
    pub chests: Vec<ChestSlot>,
}

/// A persisted chunk and its write revision.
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

/// One verified `CHNK` envelope: the identity it declares plus the decompressed
/// `MCGC` logical payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalPayload {
    pub key: ChunkKey,
    pub revision: u64,
    pub bytes: Vec<u8>,
}

#[cfg(test)]
mod tests;
