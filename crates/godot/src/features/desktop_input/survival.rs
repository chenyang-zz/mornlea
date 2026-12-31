use domain::blocks::{BlockId, state_of};
use domain::items::{
    ITEM_ANVIL, ITEM_BARREL, ITEM_BOOKSHELF, ITEM_CAMPFIRE, ITEM_CHIPPED_ANVIL, ITEM_COAL_BLOCK,
    ITEM_COMPOSTER, ITEM_COPPER_BLOCK, ITEM_CRYING_OBSIDIAN, ITEM_DAMAGED_ANVIL,
    ITEM_DIAMOND_BLOCK, ITEM_ENCHANTING_TABLE, ITEM_GLOWSTONE, ITEM_GOLD_BLOCK,
    ITEM_JACK_O_LANTERN, ITEM_LANTERN, ITEM_LAPIS_BLOCK, ITEM_MAGMA_BLOCK, ITEM_OAK_SIGN,
    ITEM_REDSTONE_BLOCK, ITEM_REDSTONE_LAMP, ITEM_REDSTONE_TORCH, ITEM_SANDSTONE, ITEM_SEA_LANTERN,
    ITEM_SHROOMLIGHT, ITEM_SOUL_CAMPFIRE, ITEM_SOUL_LANTERN, ITEM_SOUL_TORCH, ItemStack, is_bed,
    is_wool,
};
use domain::mining::{compost_chance_percent, is_intact_shovel};

pub(super) fn should_toggle_survival_block(block_id: u16, selected_stack: &ItemStack) -> bool {
    let Some(state) = state_of(block_id) else {
        return false;
    };
    match state.block() {
        BlockId::Composter => match state.composter_level() {
            Some(8) => true,
            Some(level) if level < 7 => {
                selected_stack.count() > 0
                    && compost_chance_percent(selected_stack.item()).is_some()
            }
            _ => false,
        },
        BlockId::Campfire | BlockId::SoulCampfire => {
            state.lit() == Some(true)
                && selected_stack.count() > 0
                && selected_stack.durability() > 0
                && is_intact_shovel(selected_stack.item())
        }
        _ => false,
    }
}

pub(super) const fn is_survival_placeable_item(item_id: u16) -> bool {
    if is_wool(item_id) || is_bed(item_id) {
        return true;
    }
    matches!(
        item_id,
        ITEM_SANDSTONE
            | ITEM_COAL_BLOCK
            | ITEM_COPPER_BLOCK
            | ITEM_GOLD_BLOCK
            | ITEM_REDSTONE_BLOCK
            | ITEM_LAPIS_BLOCK
            | ITEM_DIAMOND_BLOCK
            | ITEM_LANTERN
            | ITEM_CAMPFIRE
            | ITEM_GLOWSTONE
            | ITEM_ANVIL
            | ITEM_CHIPPED_ANVIL
            | ITEM_DAMAGED_ANVIL
            | ITEM_ENCHANTING_TABLE
            | ITEM_BOOKSHELF
            | ITEM_BARREL
            | ITEM_COMPOSTER
            | ITEM_OAK_SIGN
            | ITEM_REDSTONE_TORCH
            | ITEM_SEA_LANTERN
            | ITEM_JACK_O_LANTERN
            | ITEM_SOUL_TORCH
            | ITEM_SOUL_LANTERN
            | ITEM_SOUL_CAMPFIRE
            | ITEM_REDSTONE_LAMP
            | ITEM_SHROOMLIGHT
            | ITEM_MAGMA_BLOCK
            | ITEM_CRYING_OBSIDIAN
    )
}
