use std::collections::BTreeMap;

use super::ItemStack;
use super::catalog::item_stack_limit;
use super::components::{
    ItemComponents, MAX_ACTIVE_COOLDOWNS, MAX_COOLDOWN_TICKS, ResourceId, UseCooldown,
};
use crate::identity::DomainError;

/// Shared cooldown bucket key: either a registered item ID or an explicit named group.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CooldownGroup {
    Item(u16),
    Named(ResourceId),
}

impl CooldownGroup {
    pub fn try_item(item: u16) -> Result<Self, DomainError> {
        if item_stack_limit(item).is_none() {
            return Err(DomainError::InvalidItem);
        }
        Ok(Self::Item(item))
    }

    pub fn named(id: ResourceId) -> Self {
        Self::Named(id)
    }

    pub fn for_stack(stack: &ItemStack) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        Self::for_item_and_components(stack.item(), stack.components())
    }

    pub fn for_item_and_components(item: u16, components: Option<&ItemComponents>) -> Option<Self> {
        item_stack_limit(item)?;
        let group = effective_use_cooldown_parts(item, components)
            .and_then(|cooldown| cooldown.group().cloned())
            .map(Self::Named);
        Some(group.unwrap_or(Self::Item(item)))
    }

    pub fn heap_bytes_estimate(&self) -> usize {
        match self {
            Self::Item(_) => 0,
            Self::Named(id) => id.heap_bytes_estimate(),
        }
    }
}

/// Built-in default cooldown for an item type when no per-stack override is attached.
pub fn default_use_cooldown(_item: u16) -> Option<UseCooldown> {
    None
}

pub fn effective_use_cooldown(stack: &ItemStack) -> Option<UseCooldown> {
    if stack.is_empty() {
        return None;
    }
    effective_use_cooldown_parts(stack.item(), stack.components())
}

pub fn effective_use_cooldown_parts(
    item: u16,
    components: Option<&ItemComponents>,
) -> Option<UseCooldown> {
    components
        .and_then(|data| data.use_cooldown.clone())
        .or_else(|| default_use_cooldown(item))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CooldownWindow {
    pub start_tick: u64,
    pub end_tick: u64,
}

/// Per-actor cooldown tracker indexed by group and ticked deterministically once per simulation tick.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ItemCooldowns {
    tick_count: u64,
    entries: BTreeMap<CooldownGroup, CooldownWindow>,
}

impl ItemCooldowns {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Starts or replaces a cooldown window; `duration_ticks == 0` removes the entry.
    pub fn add(&mut self, group: CooldownGroup, duration_ticks: u32) -> Result<bool, DomainError> {
        if duration_ticks > MAX_COOLDOWN_TICKS {
            return Err(DomainError::InvalidCooldown);
        }
        if duration_ticks == 0 {
            return Ok(self.entries.remove(&group).is_some());
        }
        if self.entries.len() >= MAX_ACTIVE_COOLDOWNS && !self.entries.contains_key(&group) {
            return Err(DomainError::BatchTooLarge);
        }
        let window = CooldownWindow {
            start_tick: self.tick_count,
            end_tick: self.tick_count.saturating_add(u64::from(duration_ticks)),
        };
        self.entries.insert(group, window);
        Ok(true)
    }

    pub fn remove(&mut self, group: &CooldownGroup) -> bool {
        self.entries.remove(group).is_some()
    }

    /// Removes all active cooldowns and returns their groups in deterministic order.
    pub fn clear(&mut self) -> Vec<CooldownGroup> {
        let removed: Vec<CooldownGroup> = self.entries.keys().cloned().collect();
        self.entries.clear();
        removed
    }

    /// Advances the tick counter by one and returns groups that expired on this tick.
    pub fn tick(&mut self) -> Vec<CooldownGroup> {
        self.tick_count = self.tick_count.saturating_add(1);
        let done: Vec<CooldownGroup> = self
            .entries
            .iter()
            .filter(|(_, window)| window.end_tick <= self.tick_count)
            .map(|(group, _)| group.clone())
            .collect();
        self.entries
            .retain(|_, window| window.end_tick > self.tick_count);
        done
    }

    /// Returns the remaining fraction in `[0.0, 1.0]`, mapping `-0.0` to `+0.0`.
    pub fn percent(&self, group: &CooldownGroup, partial_tick: f32) -> f32 {
        let Some(window) = self.entries.get(group) else {
            return 0.0;
        };
        let duration = window.end_tick.saturating_sub(window.start_tick);
        if duration == 0 {
            return 0.0;
        }
        let partial = if partial_tick.is_finite() {
            f64::from(partial_tick)
        } else {
            0.0
        };
        let remaining = window.end_tick as f64 - (self.tick_count as f64 + partial);
        let value = (remaining / duration as f64) as f32;
        if value == 0.0 {
            0.0
        } else {
            value.clamp(0.0, 1.0)
        }
    }

    pub fn percent_for_stack(&self, stack: &ItemStack, partial_tick: f32) -> f32 {
        let Some(group) = CooldownGroup::for_stack(stack) else {
            return 0.0;
        };
        self.percent(&group, partial_tick)
    }

    pub fn is_on_cooldown(&self, group: &CooldownGroup) -> bool {
        self.entries
            .get(group)
            .is_some_and(|window| window.end_tick > self.tick_count)
    }

    pub fn is_stack_on_cooldown(&self, stack: &ItemStack) -> bool {
        CooldownGroup::for_stack(stack).is_some_and(|group| self.is_on_cooldown(&group))
    }

    pub fn remaining_ticks(&self, group: &CooldownGroup) -> u32 {
        self.entries.get(group).map_or(0, |window| {
            let left = window.end_tick.saturating_sub(self.tick_count);
            left.min(u64::from(u32::MAX)) as u32
        })
    }

    pub fn remaining(&self) -> impl Iterator<Item = (&CooldownGroup, u32)> {
        let now = self.tick_count;
        self.entries.iter().map(move |(group, window)| {
            let left = window.end_tick.saturating_sub(now);
            (group, left.min(u64::from(u32::MAX)) as u32)
        })
    }
}
