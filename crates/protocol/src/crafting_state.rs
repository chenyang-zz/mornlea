use crate::batch::read_fixed;
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::item_stack::{self, ItemStack};
use crate::login::MAX_SMALL_PAYLOAD_BYTES;
const CRAFTING_GRID_SLOTS: usize = 9;
const CRAFTING_GRID_SLOTS_USIZE: usize = CRAFTING_GRID_SLOTS;

pub const CRAFTING_GRID_SIZE_PERSONAL: u8 = 2;

pub const CRAFTING_GRID_SIZE_WORKBENCH: u8 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftingState {
    pub size: u8,
    pub slots: [ItemStack; CRAFTING_GRID_SLOTS_USIZE],
    pub output: ItemStack,
}

impl CraftingState {
    pub const PACKET_ID: u32 = 21;

    pub fn new(
        size: u8,
        slots: [ItemStack; CRAFTING_GRID_SLOTS_USIZE],
        output: ItemStack,
    ) -> Result<Self, ProtocolError> {
        let state = Self {
            size,
            slots,
            output,
        };
        state.valid()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.size != CRAFTING_GRID_SIZE_PERSONAL && self.size != CRAFTING_GRID_SIZE_WORKBENCH {
            return Err(ProtocolError::InvalidRange);
        }
        let used = usize::from(self.size) * usize::from(self.size);
        if self.size == CRAFTING_GRID_SIZE_PERSONAL {
            for stack in self.slots.iter().skip(used) {
                if *stack != ItemStack::EMPTY {
                    return Err(ProtocolError::InvalidRange);
                }
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let mut length = 1usize;
        for stack in self.slots.iter().chain(std::iter::once(&self.output)) {
            length = length
                .checked_add(item_stack::encoded_len(stack)?)
                .ok_or(ProtocolError::Allocation)?;
        }
        if length > MAX_SMALL_PAYLOAD_BYTES {
            return Err(ProtocolError::Allocation);
        }
        Ok(length)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            writer.u8(self.size);
            for stack in &self.slots {
                item_stack::write_into(stack, writer);
            }
            item_stack::write_into(&self.output, writer);
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        let size = decoder.u8()?;
        let slots: [ItemStack; CRAFTING_GRID_SLOTS_USIZE] =
            read_fixed(&mut decoder, item_stack::read)?;
        let output = item_stack::read(&mut decoder)?;
        decoder.done()?;
        Self::new(size, slots, output)
    }
}
