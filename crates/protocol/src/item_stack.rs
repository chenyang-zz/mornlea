use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
pub use domain::ItemStack;
pub use domain::items::{ITEM_COAL, ITEM_ID_MAX, ITEM_NONE, ITEM_STONE, ITEM_STONE_PICKAXE};

pub(crate) fn checked(item: u16, count: u8, durability: u16) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new(item, count, durability).map_err(|error| match error {
        domain::DomainError::InvalidItem => ProtocolError::InvalidEnum,
        _ => ProtocolError::InvalidRange,
    })
}

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<ItemStack, ProtocolError> {
    let item = decoder.u16()?;
    let count = decoder.u8()?;
    let durability = decoder.u16()?;
    checked(item, count, durability)
}

pub(crate) fn write_into(stack: ItemStack, writer: &mut SliceWriter<'_>) {
    writer.u16(stack.item());
    writer.u8(stack.count());
    writer.u16(stack.durability());
}

pub use domain::smelting_output;

pub fn valid_furnace_output(stack: ItemStack) -> bool {
    stack.item() == ITEM_NONE || domain::is_smelting_product(stack.item())
}
