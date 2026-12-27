use ::client::input::{ContainerToken, CraftingViewToken};
use domain::ContainerRef;

/// Single source of truth for desktop modal UI state, cursor capture, and world-input gating.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DesktopUiMode {
    #[default]
    Playing,
    Paused,
    Inventory,
    Workbench {
        token: CraftingViewToken,
    },
    Container {
        reference: ContainerRef,
        token: ContainerToken,
    },
    Chat,
    Dead,
}

impl DesktopUiMode {
    /// Returns true when world movement, camera look, and world click actions must be blocked.
    pub(crate) fn blocks_world_input(&self) -> bool {
        !matches!(self, Self::Playing)
    }

    /// Returns true when a crafting or external container panel is open.
    pub(crate) fn is_container_screen(&self) -> bool {
        matches!(
            self,
            Self::Inventory | Self::Workbench { .. } | Self::Container { .. }
        )
    }

    /// Returns true when hotbar key selection should be suppressed.
    pub(crate) fn blocks_hud_hotbar(&self) -> bool {
        !matches!(self, Self::Playing)
    }

    /// Resolves pressing Escape: closes active panels/chat, toggles pause while playing.
    pub(crate) fn on_escape(&mut self) -> EscapeOutcome {
        match self {
            Self::Playing => {
                *self = Self::Paused;
                EscapeOutcome::OpenedPause
            }
            Self::Paused => {
                *self = Self::Playing;
                EscapeOutcome::ResumedGame
            }
            Self::Chat => {
                *self = Self::Playing;
                EscapeOutcome::ClosedChat
            }
            Self::Inventory => {
                *self = Self::Playing;
                EscapeOutcome::ClosedInventory
            }
            Self::Workbench { token } => {
                let token = *token;
                *self = Self::Playing;
                EscapeOutcome::ClosedWorkbench(token)
            }
            Self::Container { token, .. } => {
                let token = *token;
                *self = Self::Playing;
                EscapeOutcome::ClosedContainer(token)
            }
            Self::Dead => EscapeOutcome::Ignored,
        }
    }

    /// Resolves pressing E: opens inventory while playing, or closes an open container/inventory screen.
    pub(crate) fn on_inventory_toggle(&mut self) -> InventoryToggleOutcome {
        match self {
            Self::Playing => {
                *self = Self::Inventory;
                InventoryToggleOutcome::OpenedInventory
            }
            Self::Inventory => {
                *self = Self::Playing;
                InventoryToggleOutcome::ClosedInventory
            }
            Self::Workbench { token } => {
                let token = *token;
                *self = Self::Playing;
                InventoryToggleOutcome::ClosedWorkbench(token)
            }
            Self::Container { token, .. } => {
                let token = *token;
                *self = Self::Playing;
                InventoryToggleOutcome::ClosedContainer(token)
            }
            Self::Paused | Self::Chat | Self::Dead => InventoryToggleOutcome::Ignored,
        }
    }

    /// Opens chat when playing; ignored when another modal is active.
    pub(crate) fn open_chat(&mut self) -> bool {
        if matches!(self, Self::Playing) {
            *self = Self::Chat;
            true
        } else {
            false
        }
    }

    /// Transitions into server-confirmed workbench mode.
    pub(crate) fn open_workbench(&mut self, token: CraftingViewToken) {
        if !matches!(self, Self::Dead) {
            *self = Self::Workbench { token };
        }
    }

    /// Transitions into server-confirmed chest or furnace mode.
    pub(crate) fn open_container(&mut self, reference: ContainerRef, token: ContainerToken) {
        if !matches!(self, Self::Dead) {
            *self = Self::Container { reference, token };
        }
    }

    /// Clears open container/workbench state when the server closes the view.
    pub(crate) fn on_server_container_closed(&mut self) {
        if matches!(self, Self::Container { .. } | Self::Workbench { .. }) {
            *self = Self::Playing;
        }
    }

    /// Synchronizes player mortality with the death overlay state.
    pub(crate) fn sync_alive(&mut self, alive: bool) {
        if !alive {
            *self = Self::Dead;
        } else if matches!(self, Self::Dead) {
            *self = Self::Playing;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EscapeOutcome {
    OpenedPause,
    ResumedGame,
    ClosedChat,
    ClosedInventory,
    ClosedWorkbench(CraftingViewToken),
    ClosedContainer(ContainerToken),
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InventoryToggleOutcome {
    OpenedInventory,
    ClosedInventory,
    ClosedWorkbench(CraftingViewToken),
    ClosedContainer(ContainerToken),
    Ignored,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::client::contracts::{ConfirmedRevision, SessionEpoch};
    use domain::{ChunkPos, ContainerKind, CraftingSize};

    fn epoch() -> SessionEpoch {
        SessionEpoch::try_new(1).expect("epoch")
    }

    fn container_ref() -> ContainerRef {
        ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).expect("ref")
    }

    #[test]
    fn escape_and_inventory_transitions_follow_modal_precedence() {
        let mut mode = DesktopUiMode::Playing;
        assert!(!mode.blocks_world_input());
        assert_eq!(mode.on_escape(), EscapeOutcome::OpenedPause);
        assert!(mode.blocks_world_input());
        assert!(!mode.open_chat());
        assert_eq!(mode.on_escape(), EscapeOutcome::ResumedGame);
        assert_eq!(mode, DesktopUiMode::Playing);

        assert!(mode.open_chat());
        assert_eq!(mode, DesktopUiMode::Chat);
        assert_eq!(mode.on_inventory_toggle(), InventoryToggleOutcome::Ignored);
        assert_eq!(mode.on_escape(), EscapeOutcome::ClosedChat);
        assert_eq!(mode, DesktopUiMode::Playing);

        let token =
            ContainerToken::try_new(epoch(), container_ref(), ConfirmedRevision::new(4)).unwrap();
        mode.open_container(container_ref(), token);
        assert!(mode.is_container_screen());
        assert_eq!(
            mode.on_inventory_toggle(),
            InventoryToggleOutcome::ClosedContainer(token)
        );
        assert_eq!(mode, DesktopUiMode::Playing);

        let craft =
            CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(5), CraftingSize::Workbench)
                .unwrap();
        mode.open_workbench(craft);
        assert_eq!(mode.on_escape(), EscapeOutcome::ClosedWorkbench(craft));
        assert_eq!(mode, DesktopUiMode::Playing);

        mode.sync_alive(false);
        assert_eq!(mode, DesktopUiMode::Dead);
        assert_eq!(mode.on_escape(), EscapeOutcome::Ignored);
        mode.sync_alive(true);
        assert_eq!(mode, DesktopUiMode::Playing);
    }
}
