use domain::items::{
    ARMOR_SLOTS, HOTBAR_SLOTS, INVENTORY_SLOTS, ITEM_NONE, armor_slot_for_item, is_furnace_fuel,
    item_stack_limit,
};
use domain::{ContainerKind, CraftingSize, DragMode, MenuTarget, RejectReason};
use storage::ItemStack;

use crate::core::contracts::{ContainerSlots, InventoryRecord, MenuDragState};
use crate::rules::crafting;

mod click;
mod close;
mod commands;
mod quick_move;
pub(crate) mod transfer;

pub(crate) use self::close::{clear_inventory_on_close, clear_inventory_with_crafting};
pub use self::commands::{admit_click, settle_container_click};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MenuKind {
    Inventory,
    Workbench,
    Chest,
    Furnace,
}

impl MenuKind {
    pub(crate) fn from_target_and_slots(
        target: MenuTarget,
        container: Option<&ContainerSlots>,
    ) -> Result<Self, RejectReason> {
        match (target, container) {
            (MenuTarget::Inventory, None) => Ok(Self::Inventory),
            (MenuTarget::Workbench, None) => Ok(Self::Workbench),
            (MenuTarget::Container(r), Some(ContainerSlots::Chest(_)))
                if r.kind() == ContainerKind::Chest =>
            {
                Ok(Self::Chest)
            }
            (MenuTarget::Container(r), Some(ContainerSlots::Furnace { .. }))
                if r.kind() == ContainerKind::Furnace =>
            {
                Ok(Self::Furnace)
            }
            _ => Err(RejectReason::InvalidInput),
        }
    }

    pub(crate) fn slot_count(self) -> usize {
        match self {
            Self::Inventory => 45,
            Self::Workbench => 46,
            Self::Chest => 63,
            Self::Furnace => 39,
        }
    }

    pub(crate) fn role(self, slot: usize) -> Option<SlotRole> {
        if slot >= self.slot_count() {
            return None;
        }
        Some(match self {
            Self::Inventory => match slot {
                0 => SlotRole::CraftResult,
                1..=4 => SlotRole::CraftInput(slot - 1),
                5..=8 => SlotRole::Armor(slot - 5),
                9..=35 => SlotRole::Pack(slot),
                _ => SlotRole::Pack(slot - 36),
            },
            Self::Workbench => match slot {
                0 => SlotRole::CraftResult,
                1..=9 => SlotRole::CraftInput(slot - 1),
                10..=36 => SlotRole::Pack(slot - 1),
                _ => SlotRole::Pack(slot - 37),
            },
            Self::Chest => match slot {
                0..=26 => SlotRole::Chest(slot),
                27..=53 => SlotRole::Pack(slot - 18),
                _ => SlotRole::Pack(slot - 54),
            },
            Self::Furnace => match slot {
                0 => SlotRole::FurnaceInput,
                1 => SlotRole::FurnaceFuel,
                2 => SlotRole::FurnaceOutput,
                3..=29 => SlotRole::Pack(slot + 6),
                _ => SlotRole::Pack(slot - 30),
            },
        })
    }

    pub(crate) fn hotbar_menu_slot(self, hotbar: usize) -> usize {
        debug_assert!(hotbar < HOTBAR_SLOTS);
        match self {
            Self::Inventory => 36 + hotbar,
            Self::Workbench => 37 + hotbar,
            Self::Chest => 54 + hotbar,
            Self::Furnace => 30 + hotbar,
        }
    }

    pub(crate) fn craft_extent(self) -> Option<u8> {
        match self {
            Self::Inventory => Some(2),
            Self::Workbench => Some(3),
            Self::Chest | Self::Furnace => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SlotRole {
    CraftResult,
    CraftInput(usize),
    Armor(usize),
    Pack(usize),
    Chest(usize),
    FurnaceInput,
    FurnaceFuel,
    FurnaceOutput,
}

impl SlotRole {
    pub(crate) fn is_result(self) -> bool {
        matches!(self, Self::CraftResult)
    }

    pub(crate) fn can_pick_all_from(self) -> bool {
        !matches!(self, Self::CraftResult | Self::FurnaceOutput)
    }
}

pub(crate) struct MenuSession {
    pub(crate) target: MenuTarget,
    pub(crate) kind: MenuKind,
    pub(crate) inventory: InventoryRecord,
    pub(crate) container: Option<ContainerSlots>,
    pub(crate) drag: Option<MenuDragState>,
    pub(crate) drops: Vec<ItemStack>,
}

impl MenuSession {
    pub(crate) fn new(
        target: MenuTarget,
        inventory: InventoryRecord,
        container: Option<ContainerSlots>,
        drag: Option<MenuDragState>,
    ) -> Result<Self, RejectReason> {
        let kind = MenuKind::from_target_and_slots(target, container.as_ref())?;
        if kind == MenuKind::Workbench && inventory.crafting_size != CraftingSize::Workbench {
            return Err(RejectReason::InvalidInput);
        }
        let drag = drag.filter(|state| state.target == target);
        Ok(Self {
            target,
            kind,
            inventory,
            container,
            drag,
            drops: Vec::new(),
        })
    }

    pub(crate) fn role(&self, slot: usize) -> Option<SlotRole> {
        self.kind.role(slot)
    }

    pub(crate) fn get(&self, slot: usize) -> ItemStack {
        match self.role(slot) {
            Some(SlotRole::CraftResult) => self.current_craft_output().unwrap_or_default(),
            Some(SlotRole::CraftInput(i)) => self.inventory.crafting[i].clone(),
            Some(SlotRole::Armor(i)) => self.inventory.armor[i].clone(),
            Some(SlotRole::Pack(i)) => self.inventory.slots[i].clone(),
            Some(SlotRole::Chest(i)) => match &self.container {
                Some(ContainerSlots::Chest(cells)) => cells[i].clone(),
                _ => ItemStack::EMPTY,
            },
            Some(SlotRole::FurnaceInput) => match &self.container {
                Some(ContainerSlots::Furnace { slots, .. }) => slots[0].clone(),
                _ => ItemStack::EMPTY,
            },
            Some(SlotRole::FurnaceFuel) => match &self.container {
                Some(ContainerSlots::Furnace { slots, .. }) => slots[1].clone(),
                _ => ItemStack::EMPTY,
            },
            Some(SlotRole::FurnaceOutput) => match &self.container {
                Some(ContainerSlots::Furnace { slots, .. }) => slots[2].clone(),
                _ => ItemStack::EMPTY,
            },
            None => ItemStack::EMPTY,
        }
    }

    pub(crate) fn set(&mut self, slot: usize, stack: ItemStack) {
        let normalized = if stack.item == ITEM_NONE || stack.count == 0 {
            ItemStack::EMPTY
        } else {
            stack
        };
        match self.role(slot) {
            Some(SlotRole::CraftResult) | None => {}
            Some(SlotRole::CraftInput(i)) => self.inventory.crafting[i] = normalized,
            Some(SlotRole::Armor(i)) => self.inventory.armor[i] = normalized,
            Some(SlotRole::Pack(i)) => self.inventory.slots[i] = normalized,
            Some(SlotRole::Chest(i)) => {
                if let Some(ContainerSlots::Chest(cells)) = &mut self.container {
                    cells[i] = normalized;
                }
            }
            Some(SlotRole::FurnaceInput) => {
                if let Some(ContainerSlots::Furnace {
                    slots, progress, ..
                }) = &mut self.container
                {
                    if slots[0].item != normalized.item
                        || slots[0].durability != normalized.durability
                        || !slots[0].same_components(&normalized)
                    {
                        *progress = 0;
                    }
                    slots[0] = normalized;
                }
            }
            Some(SlotRole::FurnaceFuel) => {
                if let Some(ContainerSlots::Furnace { slots, .. }) = &mut self.container {
                    slots[1] = normalized;
                }
            }
            Some(SlotRole::FurnaceOutput) => {
                if let Some(ContainerSlots::Furnace { slots, .. }) = &mut self.container {
                    slots[2] = normalized;
                }
            }
        }
    }

    pub(crate) fn may_place(&self, slot: usize, stack: &ItemStack) -> bool {
        if stack.item == ITEM_NONE || stack.count == 0 || !stack.is_valid() {
            return false;
        }
        match self.role(slot) {
            Some(SlotRole::CraftResult | SlotRole::FurnaceOutput) | None => false,
            Some(SlotRole::Armor(index)) => {
                index < ARMOR_SLOTS
                    && armor_slot_for_item(stack.item)
                        .is_some_and(|(expected, _)| expected == index)
            }
            Some(SlotRole::FurnaceFuel) => is_furnace_fuel(stack.item),
            Some(
                SlotRole::CraftInput(_)
                | SlotRole::Pack(_)
                | SlotRole::Chest(_)
                | SlotRole::FurnaceInput,
            ) => true,
        }
    }

    pub(crate) fn slot_max(&self, slot: usize, stack: &ItemStack) -> u8 {
        let item_max = item_stack_limit(stack.item).unwrap_or(0);
        match self.role(slot) {
            Some(SlotRole::Armor(_)) => item_max.min(1),
            Some(_) => item_max,
            None => 0,
        }
    }

    pub(crate) fn quick_replace(&self, slot: usize, stack: &ItemStack) -> bool {
        let existing = self.get(slot);
        existing.item == ITEM_NONE
            || (same_stack_kind(&existing, stack) && existing.count <= self.slot_max(slot, stack))
    }

    pub(crate) fn can_drag_to(&self, slot: usize) -> bool {
        !matches!(
            self.role(slot),
            Some(SlotRole::CraftResult | SlotRole::FurnaceOutput) | None
        )
    }

    pub(crate) fn current_craft_output(&self) -> Option<ItemStack> {
        let extent = self.kind.craft_extent()?;
        crafting::match_grid_any(extent, &self.inventory.crafting).map(|m| m.output())
    }

    pub(crate) fn consume_craft_once(&mut self) -> Option<ItemStack> {
        let extent = self.kind.craft_extent()?;
        let (next_grid, output) = crafting::consume_grid_any(extent, &self.inventory.crafting)?;
        self.inventory.crafting = next_grid;
        Some(output)
    }

    pub(crate) fn reset_drag(&mut self) {
        self.drag = None;
    }

    pub(crate) fn start_drag(&mut self, mode: DragMode) {
        self.drag = Some(MenuDragState {
            target: self.target,
            mode,
            len: 0,
            slots: [0; 63],
        });
    }

    pub(crate) fn push_drop(&mut self, stack: ItemStack) {
        if stack.item != ITEM_NONE && stack.count > 0 {
            self.drops.push(stack);
        }
    }
}

pub(crate) fn same_stack_kind(a: &ItemStack, b: &ItemStack) -> bool {
    a.same_stack_kind(b)
}

pub(crate) fn tidy_stack(stack: ItemStack) -> ItemStack {
    if stack.item == ITEM_NONE || stack.count == 0 {
        ItemStack::EMPTY
    } else {
        stack
    }
}

pub(crate) fn split_stack(stack: &mut ItemStack, amount: u8) -> ItemStack {
    let take = amount.min(stack.count);
    if take == 0 || stack.item == ITEM_NONE {
        return ItemStack::EMPTY;
    }
    let taken = ItemStack {
        count: take,
        ..stack.clone()
    };
    stack.count -= take;
    if stack.count == 0 {
        *stack = ItemStack::EMPTY;
    }
    taken
}

pub(crate) fn inventory_slots_valid(record: &InventoryRecord) -> bool {
    record.slots.len() == INVENTORY_SLOTS
        && record
            .slots
            .iter()
            .chain(record.crafting.iter())
            .all(ItemStack::is_valid)
        && record.carried.is_valid()
        && record.armor.iter().enumerate().all(|(slot, stack)| {
            *stack == ItemStack::default()
                || (stack.is_valid()
                    && armor_slot_for_item(stack.item)
                        .is_some_and(|(expected, _)| expected == slot))
        })
}
