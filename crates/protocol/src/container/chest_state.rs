use super::reference::ContainerRef;
use crate::batch::read_fixed;
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::item_stack::{self, ItemStack};
use crate::login::MAX_SMALL_PAYLOAD_BYTES;

pub const CHEST_SLOTS: usize = 27;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChestState {
    pub chest: ContainerRef,
    pub items: [ItemStack; CHEST_SLOTS],
}

impl ChestState {
    pub const PACKET_ID: u32 = 15;

    pub fn new(
        chest: ContainerRef,
        items: [ItemStack; CHEST_SLOTS],
    ) -> Result<Self, ProtocolError> {
        let state = Self { chest, items };
        state.valid()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        self.chest.validate_chest()
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let mut length = 18usize;
        for stack in &self.items {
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
            self.chest.write_into(writer);
            for stack in &self.items {
                item_stack::write_into(stack, writer);
            }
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
        let chest = ContainerRef::read(&mut decoder)?;
        let items = read_fixed(&mut decoder, item_stack::read)?;
        decoder.done()?;
        Self::new(chest, items)
    }
}
