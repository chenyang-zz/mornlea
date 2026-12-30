use super::reference::ContainerRef;
use crate::batch::read_fixed;
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::item_stack::{self, ITEM_NONE, ItemStack, valid_furnace_output};
use crate::login::MAX_SMALL_PAYLOAD_BYTES;

pub use domain::is_smelting_product;
pub use domain::{FURNACE_SMELT_TICKS, MAX_FURNACE_BURN_TICKS as FURNACE_BURN_TICKS};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FurnaceState {
    pub furnace: ContainerRef,
    pub input: ItemStack,
    pub fuel: ItemStack,
    pub output: ItemStack,
    pub progress_ticks: u8,
    pub burn_ticks: u16,
    pub burn_total: u16,
}

impl FurnaceState {
    pub const PACKET_ID: u32 = 13;

    pub fn new(
        furnace: ContainerRef,
        input: ItemStack,
        fuel: ItemStack,
        output: ItemStack,
        progress_ticks: u8,
        burn_ticks: u16,
        burn_total: u16,
    ) -> Result<Self, ProtocolError> {
        let state = Self {
            furnace,
            input,
            fuel,
            output,
            progress_ticks,
            burn_ticks,
            burn_total,
        };
        state.valid()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        self.furnace.validate_furnace()?;
        let valid_burn = (self.burn_ticks == 0 && self.burn_total == 0)
            || (self.burn_ticks >= 1
                && self.burn_ticks <= self.burn_total
                && self.burn_total <= FURNACE_BURN_TICKS);
        if self.progress_ticks >= FURNACE_SMELT_TICKS || !valid_burn {
            return Err(ProtocolError::InvalidRange);
        }
        if self.fuel.item() != ITEM_NONE && !domain::is_furnace_fuel(self.fuel.item()) {
            return Err(ProtocolError::InvalidRange);
        }
        if !valid_furnace_output(&self.output) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let length = 18usize
            .checked_add(item_stack::encoded_len(&self.input)?)
            .and_then(|len| len.checked_add(item_stack::encoded_len(&self.fuel).ok()?))
            .and_then(|len| len.checked_add(item_stack::encoded_len(&self.output).ok()?))
            .and_then(|len| len.checked_add(5))
            .ok_or(ProtocolError::Allocation)?;
        if length > MAX_SMALL_PAYLOAD_BYTES {
            return Err(ProtocolError::Allocation);
        }
        Ok(length)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer: &mut SliceWriter<'_>| {
            self.furnace.write_into(writer);
            item_stack::write_into(&self.input, writer);
            item_stack::write_into(&self.fuel, writer);
            item_stack::write_into(&self.output, writer);
            writer.u8(self.progress_ticks);
            writer.u16(self.burn_ticks);
            writer.u16(self.burn_total);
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
        let furnace = ContainerRef::read(&mut decoder)?;
        let [input, fuel, output]: [ItemStack; 3] = read_fixed(&mut decoder, item_stack::read)?;
        let progress_ticks = decoder.u8()?;
        let burn_ticks = decoder.u16()?;
        let burn_total = decoder.u16()?;
        decoder.done()?;
        Self::new(
            furnace,
            input,
            fuel,
            output,
            progress_ticks,
            burn_ticks,
            burn_total,
        )
    }
}
