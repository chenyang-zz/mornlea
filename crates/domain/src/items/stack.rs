use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::catalog::{ITEM_NONE, durability_max, item_stack_limit};
use super::components::ItemComponents;
use crate::identity::DomainError;

/// Ordinary inventory, crafting, container, or drop slot stack; all-zero with no components is empty.
#[derive(Clone, Debug, Eq)]
pub struct ItemStack {
    item: u16,
    count: u8,
    durability: u16,
    components: Option<Arc<ItemComponents>>,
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

impl Hash for ItemStack {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.item.hash(state);
        self.count.hash(state);
        self.durability.hash(state);
        self.components.as_deref().hash(state);
    }
}

impl ItemStack {
    pub const EMPTY: Self = Self {
        item: ITEM_NONE,
        count: 0,
        durability: 0,
        components: None,
    };

    /// Rejects unregistered items, out-of-range counts, and invalid durability for durable or nondurable items.
    pub fn try_new(item: u16, count: u8, durability: u16) -> Result<Self, DomainError> {
        Self::try_new_with_components(item, count, durability, None)
    }

    /// Validates an item stack and its optional components, normalizing empty components to `None`.
    pub fn try_new_with_components(
        item: u16,
        count: u8,
        durability: u16,
        components: Option<Arc<ItemComponents>>,
    ) -> Result<Self, DomainError> {
        if item == ITEM_NONE {
            if count != 0 {
                return Err(DomainError::InvalidCount);
            }
            if durability != 0 {
                return Err(DomainError::InvalidDurability);
            }
            if components.is_some() {
                return Err(DomainError::InvalidComponents);
            }
            return Ok(Self::EMPTY);
        }
        let limit = item_stack_limit(item).ok_or(DomainError::InvalidItem)?;
        if count == 0 || count > limit {
            return Err(DomainError::InvalidCount);
        }
        let valid_durability = match durability_max(item) {
            Some(max) => (1..=max).contains(&durability),
            None => durability == 0,
        };
        if !valid_durability {
            return Err(DomainError::InvalidDurability);
        }
        let normalized = match components {
            Some(data) => {
                data.validate()?;
                if data.is_empty() { None } else { Some(data) }
            }
            None => None,
        };
        Ok(Self {
            item,
            count,
            durability,
            components: normalized,
        })
    }

    pub fn with_components(self, components: ItemComponents) -> Result<Self, DomainError> {
        Self::try_new_with_components(
            self.item,
            self.count,
            self.durability,
            Some(Arc::new(components)),
        )
    }

    pub fn item(&self) -> u16 {
        self.item
    }

    pub fn count(&self) -> u8 {
        self.count
    }

    pub fn durability(&self) -> u16 {
        self.durability
    }

    pub fn is_empty(&self) -> bool {
        self.item == ITEM_NONE || self.count == 0
    }

    pub fn components(&self) -> Option<&ItemComponents> {
        self.components.as_deref()
    }

    pub fn components_arc(&self) -> Option<&Arc<ItemComponents>> {
        self.components.as_ref()
    }

    /// Compares optional component payloads using `Arc::ptr_eq` as a fast path.
    pub fn same_components(&self, other: &Self) -> bool {
        match (&self.components, &other.components) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || **a == **b,
            _ => false,
        }
    }

    /// Reports whether two non-empty stacks can merge (matching item, durability, and components).
    pub fn same_stack_kind(&self, other: &Self) -> bool {
        self.item != ITEM_NONE
            && self.item == other.item
            && self.durability == other.durability
            && self.same_components(other)
    }

    pub fn custom_name(&self) -> Option<&str> {
        self.components
            .as_deref()
            .and_then(|data| data.custom_name.as_ref())
            .map(|name| name.as_str())
    }

    pub fn heap_bytes_estimate(&self) -> usize {
        self.components
            .as_deref()
            .map_or(0, ItemComponents::heap_bytes_estimate)
    }
}
