use crate::batch::read_fixed;
use crate::bytes::publish_packet;
use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
use crate::item_stack::{self, ItemStack};
use crate::login::MAX_SMALL_PAYLOAD_BYTES;
use domain::HotbarSlot;

pub use domain::items::{ARMOR_SLOTS, BACKPACK_SLOTS, HOTBAR_SLOTS};

pub const INVENTORY_STATE_WIRE_BYTES: usize =
    1 + (HOTBAR_SLOTS + BACKPACK_SLOTS + ARMOR_SLOTS + 1) * 5;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InventoryState {
    pub selected: u8,
    pub hotbar: [ItemStack; HOTBAR_SLOTS],
    pub backpack: [ItemStack; BACKPACK_SLOTS],
    pub armor: [ItemStack; ARMOR_SLOTS],
    pub carried: ItemStack,
}

impl InventoryState {
    pub const PACKET_ID: u32 = 10;

    pub fn new(
        selected: u8,
        hotbar: [ItemStack; HOTBAR_SLOTS],
        backpack: [ItemStack; BACKPACK_SLOTS],
        armor: [ItemStack; ARMOR_SLOTS],
        carried: ItemStack,
    ) -> Result<Self, ProtocolError> {
        let state = Self {
            selected,
            hotbar,
            backpack,
            armor,
            carried,
        };
        state.valid()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        HotbarSlot::new(self.selected).map_err(|_| ProtocolError::InvalidRange)?;
        for (slot, stack) in self.armor.iter().enumerate() {
            if *stack != ItemStack::EMPTY
                && domain::armor_slot_for_item(stack.item())
                    .is_none_or(|(expected, _)| expected != slot)
            {
                return Err(ProtocolError::InvalidRange);
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let mut length = 1usize;
        for stack in self
            .hotbar
            .iter()
            .chain(self.backpack.iter())
            .chain(self.armor.iter())
            .chain(std::iter::once(&self.carried))
        {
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
            writer.u8(self.selected);
            for stack in self
                .hotbar
                .iter()
                .chain(self.backpack.iter())
                .chain(self.armor.iter())
                .chain(std::iter::once(&self.carried))
            {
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
        let selected = decoder.u8()?;
        let hotbar: [ItemStack; HOTBAR_SLOTS] = read_fixed(&mut decoder, item_stack::read)?;
        let backpack: [ItemStack; BACKPACK_SLOTS] = read_fixed(&mut decoder, item_stack::read)?;
        let armor: [ItemStack; ARMOR_SLOTS] = read_fixed(&mut decoder, item_stack::read)?;
        let carried = item_stack::read(&mut decoder)?;
        decoder.done()?;
        Self::new(selected, hotbar, backpack, armor, carried)
    }
}
