use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use domain::{ChunkPos, ContainerKind, ContainerRef as DomainContainerRef};

pub const FURNACES_PER_CHUNK: u8 = 32;

pub const CHESTS_PER_CHUNK: u8 = 16;

pub const CONTAINER_KIND_FURNACE: u8 = 0;
pub const CONTAINER_KIND_CHEST: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContainerRef {
    pub dimension: i32,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub kind: u8,
    pub slot: u8,
    pub generation: u32,
}

impl ContainerRef {
    /// All-zero sentinel representing no container (used by inventory and crafting views).
    pub const NONE: Self = Self {
        dimension: 0,
        chunk_x: 0,
        chunk_z: 0,
        kind: 0,
        slot: 0,
        generation: 0,
    };

    /// Validates and converts to a domain container reference, rejecting [`Self::NONE`].
    pub fn to_domain_present(&self) -> Result<DomainContainerRef, ProtocolError> {
        if self.dimension != 0 {
            return Err(ProtocolError::InvalidRange);
        }
        let kind = match self.kind {
            CONTAINER_KIND_FURNACE => ContainerKind::Furnace,
            CONTAINER_KIND_CHEST => ContainerKind::Chest,
            _ => return Err(ProtocolError::InvalidEnum),
        };
        DomainContainerRef::try_new(
            ChunkPos::new(self.chunk_x, self.chunk_z),
            kind,
            self.slot,
            self.generation,
        )
        .map_err(|_| ProtocolError::InvalidRange)
    }

    /// Maps [`Self::NONE`] to `Ok(None)` and validates any other value as a present reference.
    pub fn to_domain_optional(&self) -> Result<Option<DomainContainerRef>, ProtocolError> {
        if *self == Self::NONE {
            return Ok(None);
        }
        self.to_domain_present().map(Some)
    }

    pub(crate) fn validate_furnace(&self) -> Result<(), ProtocolError> {
        if self.kind != CONTAINER_KIND_FURNACE {
            return Err(ProtocolError::InvalidEnum);
        }
        self.to_domain_present().map(|_| ())
    }

    pub(crate) fn validate_chest(&self) -> Result<(), ProtocolError> {
        if self.kind != CONTAINER_KIND_CHEST {
            return Err(ProtocolError::InvalidEnum);
        }
        self.to_domain_present().map(|_| ())
    }

    pub(crate) fn validate_any(&self) -> Result<(), ProtocolError> {
        self.to_domain_present().map(|_| ())
    }

    fn wire_bytes(&self) -> [u8; 18] {
        let mut bytes = [0u8; 18];
        bytes[0..4].copy_from_slice(&self.dimension.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.chunk_x.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.chunk_z.to_le_bytes());
        bytes[12] = self.kind;
        bytes[13] = self.slot;
        bytes[14..18].copy_from_slice(&self.generation.to_le_bytes());
        bytes
    }

    pub(crate) fn write_into(&self, writer: &mut SliceWriter<'_>) {
        writer.bytes(&self.wire_bytes());
    }

    pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<Self, ProtocolError> {
        let dimension = decoder.i32()?;
        let chunk_x = decoder.i32()?;
        let chunk_z = decoder.i32()?;
        let kind = decoder.u8()?;
        let slot = decoder.u8()?;
        let generation = decoder.u32()?;
        Ok(Self {
            dimension,
            chunk_x,
            chunk_z,
            kind,
            slot,
            generation,
        })
    }
}
