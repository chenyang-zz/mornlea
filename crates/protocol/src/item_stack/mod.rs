use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
pub use domain::ItemStack;
pub use domain::items::{
    ITEM_COAL, ITEM_HAS_COMPONENTS_BIT, ITEM_ID_MAX, ITEM_NONE, ITEM_STONE, ITEM_STONE_PICKAXE,
};

mod components;

pub const STACK_FIXED_WIRE_BYTES: usize = 5;
pub const MAX_ITEM_COMPONENTS_WIRE_BYTES: usize = 8192;

pub(crate) fn checked(item: u16, count: u8, durability: u16) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new(item, count, durability).map_err(stack_error)
}

pub(crate) fn checked_with_components(
    item: u16,
    count: u8,
    durability: u16,
    components: Option<std::sync::Arc<domain::ItemComponents>>,
) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new_with_components(item, count, durability, components).map_err(stack_error)
}

fn stack_error(error: domain::DomainError) -> ProtocolError {
    match error {
        domain::DomainError::InvalidItem => ProtocolError::InvalidEnum,
        _ => ProtocolError::InvalidRange,
    }
}

pub(crate) fn encoded_len(stack: &ItemStack) -> Result<usize, ProtocolError> {
    let Some(data) = stack.components().filter(|c| !c.is_empty()) else {
        return Ok(STACK_FIXED_WIRE_BYTES);
    };
    let comp_len = components::encoded_len(data)?;
    STACK_FIXED_WIRE_BYTES
        .checked_add(comp_len)
        .ok_or(ProtocolError::Allocation)
}

pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<ItemStack, ProtocolError> {
    components::read_stack(decoder, 0)
}

pub(crate) fn write_into(stack: &ItemStack, writer: &mut SliceWriter<'_>) {
    components::write_stack(stack, writer, 0);
}

pub use domain::smelting_output;

pub fn valid_furnace_output(stack: &ItemStack) -> bool {
    stack.item() == ITEM_NONE || domain::is_smelting_product(stack.item())
}
