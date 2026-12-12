//! Shared value-level stack movement rules used by inventory, crafting, and
//! container providers. Providers keep ownership of slot routing, validation,
//! repack checks, and command commit policy.

use domain::items::ITEM_NONE;
use storage::ItemStack;

/// Moves a source into a target using whole-stack inventory semantics:
/// empty targets receive it, like items merge to their limit, unlike items
/// swap, and full like-item targets refuse.
pub(crate) fn whole(source: ItemStack, target: ItemStack) -> Option<(ItemStack, ItemStack)> {
    if source.item == ITEM_NONE {
        return None;
    }
    if target.item == ITEM_NONE {
        return Some((ItemStack::default(), source));
    }
    if target.item != source.item {
        return Some((target, source));
    }

    let limit = domain::item_stack_limit(source.item)?;
    let moved = limit.saturating_sub(target.count).min(source.count);
    if moved == 0 {
        return None;
    }
    let mut landed = target;
    landed.count += moved;
    let remainder = if source.count == moved {
        ItemStack::default()
    } else {
        ItemStack {
            count: source.count - moved,
            ..source
        }
    };
    Some((remainder, landed))
}

/// Moves at most `amount` into an empty or like-item target. Partial moves
/// never swap unlike items; an empty target keeps the source durability.
pub(crate) fn partial(
    source: ItemStack,
    target: ItemStack,
    amount: u8,
) -> Option<(ItemStack, ItemStack)> {
    if source.item == ITEM_NONE || source.count == 0 || amount == 0 {
        return None;
    }
    if target.item != ITEM_NONE && target.item != source.item {
        return None;
    }
    let limit = domain::item_stack_limit(source.item)?;
    let base = if target.item == ITEM_NONE {
        0
    } else {
        target.count
    };
    let moved = amount.min(source.count).min(limit.saturating_sub(base));
    if moved == 0 {
        return None;
    }
    let mut landed = if target.item == ITEM_NONE {
        ItemStack {
            item: source.item,
            count: 0,
            durability: source.durability,
        }
    } else {
        target
    };
    landed.count += moved;
    let remainder = if source.count == moved {
        ItemStack::default()
    } else {
        ItemStack {
            count: source.count - moved,
            ..source
        }
    };
    Some((remainder, landed))
}

/// Derives the authority-side amount for a one-item or ceiling-half move.
pub(crate) fn split_amount(source: ItemStack, single: bool) -> Option<u8> {
    if source.item == ITEM_NONE || source.count == 0 {
        return None;
    }
    Some(if single {
        1
    } else {
        source.count / 2 + source.count % 2
    })
}

/// Applies whole-stack movement to two slots after the transfer is known to
/// succeed. Index validity remains the calling provider's responsibility.
pub(crate) fn move_whole(slots: &mut [ItemStack], from: usize, to: usize) -> bool {
    let Some((source, target)) = whole(slots[from], slots[to]) else {
        return false;
    };
    slots[to] = target;
    slots[from] = source;
    true
}

/// Applies partial movement to two slots after the transfer is known to
/// succeed. Index validity remains the calling provider's responsibility.
pub(crate) fn move_amount(slots: &mut [ItemStack], from: usize, to: usize, amount: u8) -> bool {
    let Some((source, target)) = partial(slots[from], slots[to], amount) else {
        return false;
    };
    slots[to] = target;
    slots[from] = source;
    true
}
