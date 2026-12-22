use crate::identity::DomainError;
use crate::locations::{ContainerKind, ContainerRef};
use crate::values::HotbarSlot;

pub const INVENTORY_MENU_SLOTS: u8 = 45;
pub const WORKBENCH_MENU_SLOTS: u8 = 46;
pub const CHEST_MENU_SLOTS: u8 = 63;
pub const FURNACE_MENU_SLOTS: u8 = 39;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuTarget {
    Inventory,
    Workbench,
    Container(ContainerRef),
}

impl MenuTarget {
    pub fn slot_count(self) -> u8 {
        match self {
            Self::Inventory => INVENTORY_MENU_SLOTS,
            Self::Workbench => WORKBENCH_MENU_SLOTS,
            Self::Container(reference) => match reference.kind() {
                ContainerKind::Chest => CHEST_MENU_SLOTS,
                ContainerKind::Furnace => FURNACE_MENU_SLOTS,
            },
        }
    }

    pub fn container(self) -> Option<ContainerRef> {
        match self {
            Self::Container(reference) => Some(reference),
            Self::Inventory | Self::Workbench => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DragMode {
    EvenSplit,
    SingleEach,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    Pickup { slot: u8, primary: bool },
    ThrowCarried { primary: bool },
    QuickMove { slot: u8 },
    Swap { slot: u8, hotbar: HotbarSlot },
    ThrowSlot { slot: u8, whole: bool },
    QuickCraftStart { mode: DragMode },
    QuickCraftAdd { slot: u8 },
    QuickCraftEnd,
    PickupAll { slot: u8 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuClick {
    target: MenuTarget,
    action: MenuAction,
}

impl MenuClick {
    pub fn try_new(target: MenuTarget, action: MenuAction) -> Result<Self, DomainError> {
        let count = target.slot_count();
        let slot = match action {
            MenuAction::Pickup { slot, .. }
            | MenuAction::QuickMove { slot }
            | MenuAction::Swap { slot, .. }
            | MenuAction::ThrowSlot { slot, .. }
            | MenuAction::QuickCraftAdd { slot }
            | MenuAction::PickupAll { slot } => Some(slot),
            MenuAction::ThrowCarried { .. }
            | MenuAction::QuickCraftStart { .. }
            | MenuAction::QuickCraftEnd => None,
        };
        if slot.is_some_and(|index| index >= count) {
            return Err(DomainError::InvalidSlot);
        }
        Ok(Self { target, action })
    }

    pub fn target(self) -> MenuTarget {
        self.target
    }

    pub fn action(self) -> MenuAction {
        self.action
    }
}
