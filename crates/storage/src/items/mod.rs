use std::sync::Arc;

pub(crate) use domain::items::ITEM_NONE;
pub use domain::items::{BACKPACK_SLOTS, HOTBAR_SLOTS, ITEM_ID_MAX, MAX_STACK_COUNT};
#[cfg(test)]
pub(crate) use domain::items::{ITEM_STONE, ITEM_STONE_PICKAXE};

pub(crate) mod codec;

pub type ItemId = u16;

/// One hotbar, backpack, armor, container, or drop slot. The zero value is empty.
#[derive(Clone, Debug, Eq)]
pub struct ItemStack {
    pub item: ItemId,
    pub count: u8,
    /// Only meaningful for tools; other items keep it at zero.
    pub durability: u16,
    /// Optional extensible components payload; `None` for plain stacks.
    pub components: Option<Arc<domain::ItemComponents>>,
}

impl Default for ItemStack {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl PartialEq for ItemStack {
    fn eq(&self, other: &Self) -> bool {
        self.item == other.item
            && self.count == other.count
            && self.durability == other.durability
            && self.same_components(other)
    }
}

impl ItemStack {
    pub const EMPTY: Self = Self {
        item: ITEM_NONE,
        count: 0,
        durability: 0,
        components: None,
    };

    pub const fn plain(item: ItemId, count: u8, durability: u16) -> Self {
        Self {
            item,
            count,
            durability,
            components: None,
        }
    }

    pub fn with_components(
        item: ItemId,
        count: u8,
        durability: u16,
        components: Option<Arc<domain::ItemComponents>>,
    ) -> Self {
        let normalized = components.filter(|data| !data.is_empty());
        Self {
            item,
            count,
            durability,
            components: normalized,
        }
    }

    pub fn from_domain(stack: &domain::ItemStack) -> Self {
        Self {
            item: stack.item(),
            count: stack.count(),
            durability: stack.durability(),
            components: stack.components_arc().cloned(),
        }
    }

    /// Compares optional component payloads using `Arc::ptr_eq` as a fast path.
    pub fn same_components(&self, other: &Self) -> bool {
        match (&self.components, &other.components) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || **a == **b,
            (Some(a), None) | (None, Some(a)) => a.is_empty(),
        }
    }

    /// Reports whether two non-empty stacks can merge (matching item, durability, and components).
    pub fn same_stack_kind(&self, other: &Self) -> bool {
        self.item != ITEM_NONE
            && self.item == other.item
            && self.durability == other.durability
            && self.same_components(other)
    }

    /// Reports whether the slot value is canonical: an empty slot carries no
    /// item, count, durability, or components, and a non-empty slot is a
    /// registered item within its stack limit, durability range, and component bounds.
    pub fn is_valid(&self) -> bool {
        domain::ItemStack::try_new_with_components(
            self.item,
            self.count,
            self.durability,
            self.components.clone(),
        )
        .is_ok()
    }
}

pub fn checked_item_stack(raw: ItemStack) -> crate::error::StorageResult<domain::ItemStack> {
    domain::ItemStack::try_new_with_components(raw.item, raw.count, raw.durability, raw.components)
        .map_err(|_| crate::error::corrupt("item stack", "not an ordinary stack"))
}

/// The fixed-capacity hotbar. `selected` must be inside `0..HOTBAR_SLOTS`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hotbar {
    pub selected: u8,
    pub slots: [ItemStack; HOTBAR_SLOTS],
}

impl Default for Hotbar {
    fn default() -> Self {
        Self {
            selected: 0,
            slots: [ItemStack::EMPTY; HOTBAR_SLOTS],
        }
    }
}

impl Hotbar {
    /// Reports whether the selection index and every slot value are canonical.
    pub fn is_valid(&self) -> bool {
        self.selected < HOTBAR_SLOTS as u8 && self.slots.iter().all(ItemStack::is_valid)
    }
}

/// The complete inventory state: hotbar plus the fixed-size backpack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inventory {
    pub hotbar: Hotbar,
    pub backpack: [ItemStack; BACKPACK_SLOTS],
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            hotbar: Hotbar::default(),
            backpack: [ItemStack::EMPTY; BACKPACK_SLOTS],
        }
    }
}

impl Inventory {
    /// Reports whether the hotbar and every backpack slot are canonical.
    pub fn is_valid(&self) -> bool {
        self.hotbar.is_valid() && self.backpack.iter().all(ItemStack::is_valid)
    }
}

/// Returns the per-slot stack limit for `item`, or `None` for an unknown item.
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
        assert!(!ItemStack::plain(ITEM_NONE, 1, 0).is_valid());
        assert!(!ItemStack::plain(ITEM_NONE, 0, 1).is_valid());
        assert!(
            !ItemStack {
                item: ITEM_NONE,
                count: 0,
                durability: 0,
                components: Some(std::sync::Arc::new(domain::ItemComponents::default())),
            }
            .is_valid()
        );
    }

    #[test]
    fn stackable_and_tool_slots_use_their_own_bounds() {
        assert!(ItemStack::plain(1, MAX_STACK_COUNT, 0).is_valid());
        assert!(!ItemStack::plain(1, MAX_STACK_COUNT + 1, 0).is_valid());
        let tool = ItemStack::plain(10, 1, 131);
        assert!(tool.is_valid());
        assert!(!ItemStack::plain(10, 1, 0).is_valid());
        assert!(!ItemStack::plain(10, 1, 132).is_valid());
    }

    #[test]
    fn unknown_items_are_rejected() {
        assert!(!ItemStack::plain(super::ITEM_ID_MAX, 1, 0).is_valid());
        assert!(!ItemStack::plain(4_000, 1, 0).is_valid());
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
                    slots: [ItemStack::EMPTY; HOTBAR_SLOTS],
                },
                ..Inventory::default()
            }
            .is_valid()
        );
    }
}
