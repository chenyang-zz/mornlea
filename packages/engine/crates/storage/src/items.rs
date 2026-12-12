//! Save slots keep the raw armor representation. Ordinary slots validate against the domain.

pub use domain::items::{BACKPACK_SLOTS, HOTBAR_SLOTS, ITEM_ID_MAX, MAX_STACK_COUNT};
pub(crate) use domain::items::{ITEM_COAL, ITEM_NONE};
#[cfg(test)]
pub(crate) use domain::items::{ITEM_STONE, ITEM_STONE_PICKAXE};

pub type ItemId = u16;

/// One hotbar or backpack slot. The zero value is an empty slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ItemStack {
    pub item: ItemId,
    pub count: u8,
    /// Only meaningful for tools; other items keep it at zero.
    pub durability: u16,
}

impl ItemStack {
    /// Reports whether the slot value is canonical: an empty slot carries no
    /// item, count, or durability, and a non-empty slot is a registered item
    /// within its stack limit with durability inside the tool range.
    pub fn is_valid(&self) -> bool {
        domain::ItemStack::try_new(self.item, self.count, self.durability).is_ok()
    }
}

/// Converts one ordinary save slot into a domain stack.
///
/// Player armor does not use this conversion. Armor keeps raw triples that
/// ordinary stack admission rejects.
pub fn checked_item_stack(raw: ItemStack) -> crate::error::StorageResult<domain::ItemStack> {
    domain::ItemStack::try_new(raw.item, raw.count, raw.durability)
        .map_err(|_| crate::error::corrupt("item stack", "not an ordinary stack"))
}

/// The fixed-capacity hotbar. `selected` must be inside `0..HOTBAR_SLOTS`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hotbar {
    pub selected: u8,
    pub slots: [ItemStack; HOTBAR_SLOTS],
}

impl Hotbar {
    /// Reports whether the selection index and every slot value are canonical.
    pub fn is_valid(&self) -> bool {
        self.selected < HOTBAR_SLOTS as u8 && self.slots.iter().all(ItemStack::is_valid)
    }
}

/// The complete inventory state: hotbar plus the fixed-size backpack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inventory {
    pub hotbar: Hotbar,
    pub backpack: [ItemStack; BACKPACK_SLOTS],
}

impl Inventory {
    /// Reports whether the hotbar and every backpack slot are canonical.
    pub fn is_valid(&self) -> bool {
        self.hotbar.is_valid() && self.backpack.iter().all(ItemStack::is_valid)
    }
}

/// Returns the per-slot stack limit for `item`, or `None` for an unknown item.
///
/// The table lives in `domain`. This name stays so save codecs can ask
/// for a format limit without owning a second registry.
pub fn item_stack_limit(item: ItemId) -> Option<u8> {
    domain::item_stack_limit(item)
}

/// Returns the durability ceiling for `item`, or `None` when it has none.
pub fn item_max_durability(item: ItemId) -> Option<u16> {
    domain::durability_max(item)
}

#[cfg(test)]
mod tests {
    use super::{BACKPACK_SLOTS, HOTBAR_SLOTS, ITEM_NONE, Inventory, ItemStack, MAX_STACK_COUNT};

    #[test]
    fn empty_slot_is_the_only_valid_zero_value() {
        assert!(ItemStack::default().is_valid());
        assert!(
            !ItemStack {
                item: ITEM_NONE,
                count: 1,
                durability: 0,
            }
            .is_valid()
        );
        assert!(
            !ItemStack {
                item: ITEM_NONE,
                count: 0,
                durability: 1,
            }
            .is_valid()
        );
    }

    #[test]
    fn stackable_and_tool_slots_use_their_own_bounds() {
        assert!(
            ItemStack {
                item: 1,
                count: MAX_STACK_COUNT,
                durability: 0,
            }
            .is_valid()
        );
        assert!(
            !ItemStack {
                item: 1,
                count: MAX_STACK_COUNT + 1,
                durability: 0,
            }
            .is_valid()
        );
        let tool = ItemStack {
            item: 10,
            count: 1,
            durability: 131,
        };
        assert!(tool.is_valid());
        assert!(
            !ItemStack {
                durability: 0,
                ..tool
            }
            .is_valid()
        );
        assert!(
            !ItemStack {
                durability: 132,
                ..tool
            }
            .is_valid()
        );
    }

    #[test]
    fn unknown_items_are_rejected() {
        assert!(
            !ItemStack {
                item: super::ITEM_ID_MAX,
                count: 1,
                durability: 0,
            }
            .is_valid()
        );
        assert!(
            !ItemStack {
                item: 4_000,
                count: 1,
                durability: 0,
            }
            .is_valid()
        );
    }

    #[test]
    fn inventory_covers_the_fixed_slot_counts() {
        assert_eq!(HOTBAR_SLOTS, 9);
        assert_eq!(BACKPACK_SLOTS, 27);
        assert!(Inventory::default().is_valid());
        assert!(
            !Inventory {
                hotbar: super::Hotbar {
                    selected: 9,
                    slots: [ItemStack::default(); HOTBAR_SLOTS],
                },
                ..Inventory::default()
            }
            .is_valid()
        );
    }
}
