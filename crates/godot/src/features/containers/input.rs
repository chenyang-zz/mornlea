use ::client::contracts::FamilyOperation;
use ::client::input::{ClientIntent, ContainerToken, CraftingViewToken, InputAction};
use ::client::presentation::InventoryUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::items::ItemStack;
use domain::{
    ChestState, CommandRejection, ContainerKind, ContainerRef, CraftingSize, CraftingState,
    FurnaceState, HotbarSlot, InventoryState, MenuAction, MenuClick, MenuTarget,
};

use crate::host::ui_mode::DesktopUiMode;

use super::layout::{HitTarget, ScreenKind, SlotRole};

pub(crate) const DOUBLE_CLICK_WINDOW_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostModeSync {
    OpenContainer {
        reference: ContainerRef,
        token: ContainerToken,
    },
    OpenWorkbench {
        token: CraftingViewToken,
    },
    ServerClosed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameUpdate {
    pub changed: bool,
    pub rejected: bool,
    pub syncs: Vec<HostModeSync>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ContainersState {
    inventory: Option<InventoryState>,
    crafting: Option<CraftingState>,
    crafting_token: Option<CraftingViewToken>,
    chest: Option<ChestState>,
    furnace: Option<FurnaceState>,
    container_token: Option<ContainerToken>,
    last_rejection: Option<CommandRejection>,
    last_frame_index: Option<u64>,
}

impl ContainersState {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn carried(&self) -> ItemStack {
        self.inventory
            .map_or(ItemStack::EMPTY, InventoryState::carried)
    }

    pub(crate) fn furnace(&self) -> Option<FurnaceState> {
        self.furnace
    }

    #[cfg(test)]
    pub(crate) fn last_rejection(&self) -> Option<CommandRejection> {
        self.last_rejection
    }

    pub(crate) fn personal_close_action(&self) -> Option<InputAction> {
        let token = self
            .crafting_token
            .filter(|tok| tok.size() == CraftingSize::Personal)?;
        let has_grid_items = self
            .crafting
            .filter(|c| c.size() == CraftingSize::Personal)
            .is_some_and(|c| c.slots().iter().take(4).any(|s| *s != ItemStack::EMPTY));
        if !has_grid_items && self.carried() == ItemStack::EMPTY {
            return None;
        }
        Some(InputAction {
            intent: ClientIntent::CloseContainer,
            container: None,
            crafting: Some(token),
        })
    }

    pub(crate) fn stack_for(&self, kind: ScreenKind, role: SlotRole) -> ItemStack {
        match role {
            SlotRole::CraftResult => {
                let expected = match kind {
                    ScreenKind::Inventory => Some(CraftingSize::Personal),
                    ScreenKind::Workbench => Some(CraftingSize::Workbench),
                    ScreenKind::Chest | ScreenKind::Furnace => None,
                };
                self.crafting
                    .filter(|c| Some(c.size()) == expected)
                    .map_or(ItemStack::EMPTY, CraftingState::output)
            }
            SlotRole::CraftInput(index) => {
                let expected = match kind {
                    ScreenKind::Inventory => Some(CraftingSize::Personal),
                    ScreenKind::Workbench => Some(CraftingSize::Workbench),
                    ScreenKind::Chest | ScreenKind::Furnace => None,
                };
                self.crafting
                    .filter(|c| Some(c.size()) == expected)
                    .and_then(|c| c.slots().get(index).copied())
                    .unwrap_or(ItemStack::EMPTY)
            }
            SlotRole::Armor(index) => self
                .inventory
                .and_then(|inv| inv.armor().get(index).copied())
                .unwrap_or(ItemStack::EMPTY),
            SlotRole::Backpack(index) => self
                .inventory
                .and_then(|inv| inv.backpack().get(index).copied())
                .unwrap_or(ItemStack::EMPTY),
            SlotRole::Hotbar(index) => self
                .inventory
                .and_then(|inv| inv.hotbar().get(index).copied())
                .unwrap_or(ItemStack::EMPTY),
            SlotRole::Chest(index) => self
                .chest
                .and_then(|c| c.items().get(index).copied())
                .unwrap_or(ItemStack::EMPTY),
            SlotRole::FurnaceInput => self.furnace.map_or(ItemStack::EMPTY, FurnaceState::input),
            SlotRole::FurnaceFuel => self.furnace.map_or(ItemStack::EMPTY, FurnaceState::fuel),
            SlotRole::FurnaceOutput => self.furnace.map_or(ItemStack::EMPTY, FurnaceState::output),
        }
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> FrameUpdate {
        if self.last_frame_index == Some(frame.frame_index()) {
            return FrameUpdate::default();
        }
        self.last_frame_index = Some(frame.frame_index());
        let mut update = FrameUpdate::default();
        for family in frame.families() {
            let FamilyRecords::InventoryUi(records) = family.records() else {
                continue;
            };
            for record in records {
                let upsert = record.header().operation() == FamilyOperation::Upsert;
                match record.view() {
                    InventoryUiView::Inventory(state) => {
                        self.inventory = upsert.then_some(*state);
                        update.changed = true;
                    }
                    InventoryUiView::Crafting(state) => {
                        let was_workbench = self
                            .crafting
                            .is_some_and(|c| c.size() == CraftingSize::Workbench);
                        if upsert {
                            self.crafting = Some(*state);
                            self.crafting_token = record.crafting_token().copied();
                            if state.size() == CraftingSize::Workbench {
                                if let Some(token) = record.crafting_token().copied() {
                                    update.syncs.push(HostModeSync::OpenWorkbench { token });
                                }
                            } else if was_workbench {
                                update.syncs.push(HostModeSync::ServerClosed);
                            }
                        } else {
                            self.crafting = None;
                            self.crafting_token = None;
                            if was_workbench {
                                update.syncs.push(HostModeSync::ServerClosed);
                            }
                        }
                        update.changed = true;
                    }
                    InventoryUiView::Chest(state) => {
                        if upsert {
                            self.chest = Some(*state);
                            self.furnace = None;
                            self.container_token = record.token().copied();
                            if let Some(token) = record.token().copied() {
                                update.syncs.push(HostModeSync::OpenContainer {
                                    reference: state.container(),
                                    token,
                                });
                            }
                        } else {
                            self.chest = None;
                            self.container_token = None;
                            update.syncs.push(HostModeSync::ServerClosed);
                        }
                        update.changed = true;
                    }
                    InventoryUiView::Furnace(state) => {
                        if upsert {
                            self.furnace = Some(*state);
                            self.chest = None;
                            self.container_token = record.token().copied();
                            if let Some(token) = record.token().copied() {
                                update.syncs.push(HostModeSync::OpenContainer {
                                    reference: state.container(),
                                    token,
                                });
                            }
                        } else {
                            self.furnace = None;
                            self.container_token = None;
                            update.syncs.push(HostModeSync::ServerClosed);
                        }
                        update.changed = true;
                    }
                    InventoryUiView::Closed(reference) => {
                        if self.chest.is_some_and(|c| c.container() == *reference) {
                            self.chest = None;
                            self.container_token = None;
                        }
                        if self.furnace.is_some_and(|f| f.container() == *reference) {
                            self.furnace = None;
                            self.container_token = None;
                        }
                        update.syncs.push(HostModeSync::ServerClosed);
                        update.changed = true;
                    }
                    InventoryUiView::Rejected(rejection) => {
                        self.last_rejection = Some(*rejection);
                        update.rejected = true;
                        update.changed = true;
                    }
                }
            }
        }
        update
    }

    pub(crate) fn active_screen(&self, mode: &DesktopUiMode) -> Option<(ScreenKind, ActiveTarget)> {
        match mode {
            DesktopUiMode::Inventory => Some((ScreenKind::Inventory, ActiveTarget::Inventory)),
            DesktopUiMode::Workbench { token } => {
                let effective = self.crafting_token.unwrap_or(*token);
                Some((ScreenKind::Workbench, ActiveTarget::Workbench(effective)))
            }
            DesktopUiMode::Container { reference, token } => {
                let effective = self.container_token.unwrap_or(*token);
                let kind = match reference.kind() {
                    ContainerKind::Chest => ScreenKind::Chest,
                    ContainerKind::Furnace => ScreenKind::Furnace,
                };
                Some((kind, ActiveTarget::Container(effective)))
            }
            DesktopUiMode::Playing
            | DesktopUiMode::Paused
            | DesktopUiMode::Chat
            | DesktopUiMode::Dead => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseClickButton {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveTarget {
    Inventory,
    Workbench(CraftingViewToken),
    Container(ContainerToken),
}

impl ActiveTarget {
    pub(crate) fn menu_target(self) -> MenuTarget {
        match self {
            Self::Inventory => MenuTarget::Inventory,
            Self::Workbench(_) => MenuTarget::Workbench,
            Self::Container(token) => MenuTarget::Container(token.reference()),
        }
    }

    pub(crate) fn same_screen(self, other: Self) -> bool {
        self.menu_target() == other.menu_target()
    }

    pub(crate) fn build_input_action(self, action: MenuAction) -> Option<InputAction> {
        let click = MenuClick::try_new(self.menu_target(), action).ok()?;
        let (container, crafting) = match self {
            Self::Inventory => (None, None),
            Self::Workbench(token) => (None, Some(token)),
            Self::Container(token) => (Some(token), None),
        };
        Some(InputAction {
            intent: ClientIntent::MenuClick(click),
            container,
            crafting,
        })
    }

    pub(crate) fn build_close_action(self) -> Option<InputAction> {
        match self {
            Self::Inventory => None,
            Self::Workbench(token) => Some(InputAction {
                intent: ClientIntent::CloseContainer,
                container: None,
                crafting: Some(token),
            }),
            Self::Container(token) => Some(InputAction {
                intent: ClientIntent::CloseContainer,
                container: Some(token),
                crafting: None,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScreenSyncOutcome {
    pub screen_changed: bool,
    pub closed_inventory: bool,
    pub became_open: bool,
    pub now_open: bool,
}

pub(crate) fn sync_active_screen(
    current: &mut Option<(ScreenKind, ActiveTarget)>,
    clicks: &mut ContainerClickState,
    hovered_slot: &mut Option<u8>,
    next: Option<(ScreenKind, ActiveTarget)>,
) -> ScreenSyncOutcome {
    let same_identity = match (*current, next) {
        (None, None) => true,
        (Some((cur_kind, cur_target)), Some((next_kind, next_target))) => {
            cur_kind == next_kind && cur_target.same_screen(next_target)
        }
        _ => false,
    };
    if same_identity {
        *current = next;
        let now_open = current.is_some();
        return ScreenSyncOutcome {
            screen_changed: false,
            closed_inventory: false,
            became_open: false,
            now_open,
        };
    }
    let was_inventory = matches!(*current, Some((ScreenKind::Inventory, _)));
    let was_open = current.is_some();
    *current = next;
    clicks.reset();
    *hovered_slot = None;
    let now_open = current.is_some();
    ScreenSyncOutcome {
        screen_changed: true,
        closed_inventory: was_inventory && !now_open,
        became_open: now_open && !was_open,
        now_open,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContainerClickState {
    last_left_click: Option<(u64, u8)>,
}

impl ContainerClickState {
    pub(crate) fn reset(&mut self) {
        self.last_left_click = None;
    }

    pub(crate) fn on_mouse_press(
        &mut self,
        target: HitTarget,
        button: MouseClickButton,
        shift: bool,
        carried_empty: bool,
        now_ms: u64,
    ) -> Option<MenuAction> {
        match target {
            HitTarget::Outside => {
                self.last_left_click = None;
                if carried_empty {
                    None
                } else {
                    Some(MenuAction::ThrowCarried {
                        primary: button == MouseClickButton::Left,
                    })
                }
            }
            HitTarget::Panel => {
                self.last_left_click = None;
                None
            }
            HitTarget::Slot(slot) => match button {
                MouseClickButton::Left => {
                    if shift {
                        self.last_left_click = None;
                        return Some(MenuAction::QuickMove { slot });
                    }
                    let is_double = self.last_left_click.is_some_and(|(at, prev_slot)| {
                        prev_slot == slot && now_ms.saturating_sub(at) < DOUBLE_CLICK_WINDOW_MS
                    });
                    if is_double {
                        self.last_left_click = None;
                        Some(MenuAction::PickupAll { slot })
                    } else {
                        self.last_left_click = Some((now_ms, slot));
                        Some(MenuAction::Pickup {
                            slot,
                            primary: true,
                        })
                    }
                }
                MouseClickButton::Right => {
                    self.last_left_click = None;
                    Some(MenuAction::Pickup {
                        slot,
                        primary: false,
                    })
                }
            },
        }
    }

    pub(crate) fn on_hotbar_key(
        &mut self,
        hovered_slot: Option<u8>,
        hotbar_index: u8,
        carried_empty: bool,
    ) -> Option<MenuAction> {
        if !carried_empty {
            return None;
        }
        let slot = hovered_slot?;
        let hotbar = HotbarSlot::new(hotbar_index).ok()?;
        self.last_left_click = None;
        Some(MenuAction::Swap { slot, hotbar })
    }

    pub(crate) fn on_throw_key(
        &mut self,
        hovered_slot: Option<u8>,
        whole: bool,
        carried_empty: bool,
    ) -> Option<MenuAction> {
        if !carried_empty {
            return None;
        }
        let slot = hovered_slot?;
        self.last_left_click = None;
        Some(MenuAction::ThrowSlot { slot, whole })
    }
}
