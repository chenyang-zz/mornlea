use crate::identity::DomainError;
use crate::items::{
    ARMOR_SLOTS, BACKPACK_SLOTS, CooldownGroup, FURNACE_SMELT_TICKS, HOTBAR_SLOTS, ItemStack,
    MAX_COOLDOWN_TICKS, MAX_FURNACE_BURN_TICKS, armor_slot_for_item, is_furnace_fuel,
    is_smelting_product,
};
use crate::locations::{ContainerKind, ContainerRef};
use crate::values::HotbarSlot;

const CRAFTING_GRID_SLOTS: usize = 9;
const CHEST_SLOTS: usize = 27;
const PERSONAL_GRID_SIDE: usize = 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InventoryStateParts {
    pub selected: HotbarSlot,
    pub hotbar: [ItemStack; HOTBAR_SLOTS],
    pub backpack: [ItemStack; BACKPACK_SLOTS],
    pub armor: [ItemStack; ARMOR_SLOTS],
    pub carried: ItemStack,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InventoryState {
    selected: HotbarSlot,
    hotbar: [ItemStack; HOTBAR_SLOTS],
    backpack: [ItemStack; BACKPACK_SLOTS],
    armor: [ItemStack; ARMOR_SLOTS],
    carried: ItemStack,
}

impl InventoryState {
    pub fn try_new(parts: InventoryStateParts) -> Result<Self, DomainError> {
        for (slot, stack) in parts.armor.iter().enumerate() {
            if *stack != ItemStack::EMPTY
                && armor_slot_for_item(stack.item()).is_none_or(|(expected, _)| expected != slot)
            {
                return Err(DomainError::InvalidSlot);
            }
        }
        Ok(Self {
            selected: parts.selected,
            hotbar: parts.hotbar,
            backpack: parts.backpack,
            armor: parts.armor,
            carried: parts.carried,
        })
    }

    pub fn selected(&self) -> HotbarSlot {
        self.selected
    }

    pub fn hotbar(&self) -> &[ItemStack] {
        &self.hotbar[..]
    }

    pub fn backpack(&self) -> &[ItemStack] {
        &self.backpack[..]
    }

    pub fn armor(&self) -> &[ItemStack] {
        &self.armor[..]
    }

    pub fn carried(&self) -> ItemStack {
        self.carried.clone()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CraftingSize {
    Personal,
    Workbench,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftingStateParts {
    pub size: CraftingSize,
    pub slots: [ItemStack; CRAFTING_GRID_SLOTS],
    pub output: ItemStack,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftingState {
    size: CraftingSize,
    slots: [ItemStack; CRAFTING_GRID_SLOTS],
    output: ItemStack,
}

impl CraftingState {
    pub fn try_new(parts: CraftingStateParts) -> Result<Self, DomainError> {
        if parts.size == CraftingSize::Personal {
            let usable = PERSONAL_GRID_SIDE * PERSONAL_GRID_SIDE;
            if parts.slots[usable..]
                .iter()
                .any(|stack| *stack != ItemStack::EMPTY)
            {
                return Err(DomainError::InvalidCraftingResidue);
            }
        }
        Ok(Self {
            size: parts.size,
            slots: parts.slots,
            output: parts.output,
        })
    }

    pub fn size(&self) -> CraftingSize {
        self.size
    }

    pub fn slots(&self) -> &[ItemStack] {
        &self.slots[..]
    }

    pub fn output(&self) -> ItemStack {
        self.output.clone()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FurnaceStateParts {
    pub container: ContainerRef,
    pub input: ItemStack,
    pub fuel: ItemStack,
    pub output: ItemStack,
    pub progress_ticks: u8,
    pub burn_ticks: u16,
    pub burn_total: u16,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FurnaceState {
    container: ContainerRef,
    input: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
    progress_ticks: u8,
    burn_ticks: u16,
    burn_total: u16,
}

impl FurnaceState {
    pub fn try_new(parts: FurnaceStateParts) -> Result<Self, DomainError> {
        if parts.container.kind() != ContainerKind::Furnace {
            return Err(DomainError::InvalidContainerKind);
        }
        let valid_burn = (parts.burn_ticks == 0 && parts.burn_total == 0)
            || (parts.burn_ticks >= 1
                && parts.burn_ticks <= parts.burn_total
                && parts.burn_total <= MAX_FURNACE_BURN_TICKS);
        if parts.progress_ticks >= FURNACE_SMELT_TICKS || !valid_burn {
            return Err(DomainError::InvalidFurnaceTimers);
        }
        if !furnace_fuel_admits(&parts.fuel) || !furnace_output_admits(&parts.output) {
            return Err(DomainError::InvalidFurnaceSlot);
        }
        Ok(Self {
            container: parts.container,
            input: parts.input,
            fuel: parts.fuel,
            output: parts.output,
            progress_ticks: parts.progress_ticks,
            burn_ticks: parts.burn_ticks,
            burn_total: parts.burn_total,
        })
    }

    pub fn container(&self) -> ContainerRef {
        self.container
    }

    pub fn input(&self) -> ItemStack {
        self.input.clone()
    }

    pub fn fuel(&self) -> ItemStack {
        self.fuel.clone()
    }

    pub fn output(&self) -> ItemStack {
        self.output.clone()
    }

    pub fn progress_ticks(&self) -> u8 {
        self.progress_ticks
    }

    pub fn burn_ticks(&self) -> u16 {
        self.burn_ticks
    }

    pub fn burn_total(&self) -> u16 {
        self.burn_total
    }
}

fn furnace_fuel_admits(stack: &ItemStack) -> bool {
    *stack == ItemStack::EMPTY || is_furnace_fuel(stack.item())
}

fn furnace_output_admits(stack: &ItemStack) -> bool {
    *stack == ItemStack::EMPTY || is_smelting_product(stack.item())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChestStateParts {
    pub container: ContainerRef,
    pub items: [ItemStack; CHEST_SLOTS],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChestState {
    container: ContainerRef,
    items: [ItemStack; CHEST_SLOTS],
}

impl ChestState {
    pub fn try_new(parts: ChestStateParts) -> Result<Self, DomainError> {
        if parts.container.kind() != ContainerKind::Chest {
            return Err(DomainError::InvalidContainerKind);
        }
        Ok(Self {
            container: parts.container,
            items: parts.items,
        })
    }

    pub fn container(&self) -> ContainerRef {
        self.container
    }

    pub fn items(&self) -> &[ItemStack] {
        &self.items[..]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContainerClosed {
    container: ContainerRef,
}

impl ContainerClosed {
    pub fn new(container: ContainerRef) -> Self {
        Self { container }
    }

    pub fn container(self) -> ContainerRef {
        self.container
    }
}

/// Authoritative per-group item cooldown update; `duration_ticks == 0` clears the group.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemCooldown {
    group: CooldownGroup,
    duration_ticks: u32,
}

impl ItemCooldown {
    pub fn try_new(group: CooldownGroup, duration_ticks: u32) -> Result<Self, DomainError> {
        if duration_ticks > MAX_COOLDOWN_TICKS {
            return Err(DomainError::InvalidCooldown);
        }
        Ok(Self {
            group,
            duration_ticks,
        })
    }

    pub fn clear(group: CooldownGroup) -> Self {
        Self {
            group,
            duration_ticks: 0,
        }
    }

    pub fn group(&self) -> &CooldownGroup {
        &self.group
    }

    pub fn duration_ticks(&self) -> u32 {
        self.duration_ticks
    }
}
