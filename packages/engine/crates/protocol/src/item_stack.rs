//! The fixed 5-byte item stack wire value shared by every inventory-carrying
//! packet family.
//!
//! The layout is `u16` item, `u8` count, `u16` durability in that order, and
//! the value is the domain's checked `ItemStack`, re-exported here so the
//! packet families, the domain events and the save codec all admit the same
//! slot values. The stack limits, durability maxima and smelting table the Go
//! `core.ItemStack.Valid` rule applies live once in `domain`; this
//! module is the wire edge — it reads and writes the fixed stride and maps the
//! domain rejection into the protocol error vocabulary — plus the frozen item
//! numbering and the furnace slot predicates, which compose the domain table
//! instead of copying it.

use crate::bytes::{ByteDecoder, SliceWriter};
use crate::error::ProtocolError;
pub use domain::ItemStack;
pub use domain::items::{
    ITEM_BOW, ITEM_BRICK, ITEM_CHEST, ITEM_CLAY, ITEM_COAL, ITEM_COOKED_BEEF, ITEM_DIRT,
    ITEM_GLASS, ITEM_GRASS, ITEM_ID_MAX, ITEM_IRON_INGOT, ITEM_IRON_PICKAXE, ITEM_NONE,
    ITEM_RAW_BEEF, ITEM_RAW_IRON, ITEM_SAND, ITEM_STICK, ITEM_STONE, ITEM_STONE_BRICK,
    ITEM_STONE_PICKAXE,
};

/// Wraps wire fields through the domain rule.
///
/// Unregistered item numbers are `InvalidEnum`; the count, durability and
/// canonical-empty rejections are `InvalidRange`, which is the mapping the
/// packet families published before the domain owned the rule.
pub(crate) fn checked(item: u16, count: u8, durability: u16) -> Result<ItemStack, ProtocolError> {
    ItemStack::try_new(item, count, durability).map_err(|error| match error {
        domain::DomainError::InvalidItem => ProtocolError::InvalidEnum,
        _ => ProtocolError::InvalidRange,
    })
}

/// Reads one fixed-stride stack and runs the domain rule.
pub(crate) fn read(decoder: &mut ByteDecoder<'_>) -> Result<ItemStack, ProtocolError> {
    let item = decoder.u16()?;
    let count = decoder.u8()?;
    let durability = decoder.u16()?;
    checked(item, count, durability)
}

/// Publishes one fixed-stride stack into a caller-owned publication window.
///
/// The bytes are the fixed wire field order, so the caller-owned window cannot
/// drift from the decoded form.
pub(crate) fn write_into(stack: ItemStack, writer: &mut SliceWriter<'_>) {
    writer.u16(stack.item());
    writer.u8(stack.count());
    writer.u16(stack.durability());
}

/// Reports the fixed smelting product of a registered furnace input, read from
/// the domain table so the wire predicate and the semantic rule cannot drift.
pub use domain::smelting_output;

/// Reports whether a stack may occupy a furnace output slot. The whitelist
/// is the domain's product set plus the empty stack.
pub fn valid_furnace_output(stack: ItemStack) -> bool {
    stack.item() == ITEM_NONE || domain::is_smelting_product(stack.item())
}

/// Reports whether a stack may occupy a furnace input slot: either the empty
/// stack or a registered smelting input.
pub fn valid_furnace_input(stack: ItemStack) -> bool {
    stack.item() == ITEM_NONE || domain::smelting_output(stack.item()).is_some()
}
