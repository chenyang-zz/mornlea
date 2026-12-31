use ::client::contracts::FamilyOperation;
use ::client::input::{ClientIntent, ContainerToken, CraftingViewToken, InputAction};
use ::client::presentation::InventoryUiView;
use ::client::presentation::frame::InventoryUiRecord;
use domain::items::HOTBAR_SLOTS;

use super::state::DesktopInputState;
use crate::host::ui_mode::{DesktopUiMode, EscapeOutcome, InventoryToggleOutcome};

pub(super) fn apply_inventory_ui(state: &mut DesktopInputState, records: &[InventoryUiRecord]) {
    for record in records {
        match record.view() {
            InventoryUiView::Inventory(inv) => {
                if record.header().operation() == FamilyOperation::Upsert {
                    let slot = inv.selected().get();
                    if usize::from(slot) < HOTBAR_SLOTS && inv.hotbar().len() == HOTBAR_SLOTS {
                        state.observe_inventory(slot, inv.hotbar()[usize::from(slot)].clone());
                    }
                } else {
                    state.clear_inventory();
                }
            }
            InventoryUiView::Cooldown(cooldown) => state.observe_cooldown(cooldown),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModalTransition {
    pub capture_cursor: Option<bool>,
    pub close_action: Option<InputAction>,
    pub handled: bool,
}

impl ModalTransition {
    fn ignored() -> Self {
        Self {
            capture_cursor: None,
            close_action: None,
            handled: false,
        }
    }

    fn handled(capture_cursor: Option<bool>, close_action: Option<InputAction>) -> Self {
        Self {
            capture_cursor,
            close_action,
            handled: true,
        }
    }
}

fn close_container_action(token: ContainerToken) -> InputAction {
    InputAction {
        intent: ClientIntent::CloseContainer,
        container: Some(token),
        crafting: None,
    }
}

fn close_workbench_action(token: CraftingViewToken) -> InputAction {
    InputAction {
        intent: ClientIntent::CloseContainer,
        container: None,
        crafting: Some(token),
    }
}

pub(crate) fn apply_escape_key(mode: &mut DesktopUiMode, focused: bool) -> ModalTransition {
    if matches!(mode, DesktopUiMode::TexturePacks) {
        return ModalTransition::ignored();
    }
    match mode.on_escape() {
        EscapeOutcome::OpenedPause | EscapeOutcome::Ignored | EscapeOutcome::ClosedTexturePacks => {
            ModalTransition::handled(Some(false), None)
        }
        EscapeOutcome::ResumedGame | EscapeOutcome::ClosedChat | EscapeOutcome::ClosedInventory => {
            ModalTransition::handled(focused.then_some(true), None)
        }
        EscapeOutcome::ClosedWorkbench(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_workbench_action(token)))
        }
        EscapeOutcome::ClosedContainer(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_container_action(token)))
        }
    }
}

pub(crate) fn apply_inventory_key(mode: &mut DesktopUiMode, focused: bool) -> ModalTransition {
    match mode.on_inventory_toggle() {
        InventoryToggleOutcome::OpenedInventory => ModalTransition::handled(Some(false), None),
        InventoryToggleOutcome::ClosedInventory => {
            ModalTransition::handled(focused.then_some(true), None)
        }
        InventoryToggleOutcome::ClosedWorkbench(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_workbench_action(token)))
        }
        InventoryToggleOutcome::ClosedContainer(token) => {
            ModalTransition::handled(focused.then_some(true), Some(close_container_action(token)))
        }
        InventoryToggleOutcome::Ignored => ModalTransition::ignored(),
    }
}

pub(crate) fn apply_chat_key(mode: &mut DesktopUiMode) -> ModalTransition {
    if mode.open_chat() {
        ModalTransition::handled(Some(false), None)
    } else {
        ModalTransition::ignored()
    }
}
