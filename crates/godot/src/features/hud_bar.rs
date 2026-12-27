use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use ::client::presentation::{InventoryUiView, WorldUiView};
use domain::items::{HOTBAR_SLOTS, ItemStack};
use godot::classes::{Control, IControl, Node};
use godot::prelude::*;

use crate::host::feature_host::MornleaFeatureHost;
use crate::hud::MornleaHud;
use crate::hud::atlas::item_name;
use crate::hud::model::{Hotbar, Label as HudLabel, Survival};

use super::frame_admitted;

pub(crate) fn hotbar_from_inventory(state: &domain::InventoryState) -> Option<Hotbar> {
    let selected = usize::from(state.selected().get());
    if selected >= HOTBAR_SLOTS || state.hotbar().len() != HOTBAR_SLOTS {
        return None;
    }
    let mut slots = [ItemStack::EMPTY; HOTBAR_SLOTS];
    slots.copy_from_slice(state.hotbar());
    let selected_name = HudLabel::from_str(item_name(slots[selected].item()));
    Some(Hotbar {
        selected,
        selected_name,
        slots,
    })
}

#[derive(GodotClass)]
#[class(base=Control)]
pub(crate) struct MornleaHudBar {
    canvas: Option<Gd<MornleaHud>>,
    host: Option<Gd<Node>>,
    active: bool,
    admitted: bool,
    blocked: bool,
    container_open: bool,
    host_blocked: bool,
    canvas_blocked: Option<bool>,
    #[base]
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaHudBar {
    fn init(base: Base<Control>) -> Self {
        Self {
            canvas: None,
            host: None,
            active: false,
            admitted: false,
            blocked: false,
            container_open: false,
            host_blocked: false,
            canvas_blocked: None,
            base,
        }
    }

    fn ready(&mut self) {
        self.canvas = self.base().try_get_node_as::<MornleaHud>("Canvas");
        self.base_mut().set_process(false);
    }

    fn process(&mut self, _delta: f64) {
        if !self.active {
            return;
        }
        let next = self.host_blocks_hotbar();
        if next != self.host_blocked {
            self.host_blocked = next;
            self.sync_blocked();
        }
    }

    fn exit_tree(&mut self) {
        self.active = false;
        self.blocked = false;
        self.host_blocked = false;
        self.base_mut().set_process(false);
        self.clear();
        self.sync_blocked();
        self.host = None;
        self.canvas = None;
    }
}

#[godot_api]
impl MornleaHudBar {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "ui" {
            GString::new()
        } else {
            GString::from("unexpected HUD feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, _services_path: GString) -> GString {
        match self.bind_parent_host() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        self.activate(epoch);
        GString::new()
    }

    #[func]
    fn reset_feature(&mut self, _epoch: i64) {
        self.reset();
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn set_ui_blocked(&mut self, blocked: bool) {
        self.blocked = blocked;
        self.sync_blocked();
    }

    #[func]
    fn request_slot(&mut self, slot: i64) {
        let host_blocked = self.host_blocks_hotbar();
        if host_blocked != self.host_blocked {
            self.host_blocked = host_blocked;
            self.sync_blocked();
        }
        let queued = self.active
            && self.admitted
            && !self.blocked
            && !self.container_open
            && !self.host_blocked
            && self.forward_select_hotbar(slot);
        if !queued && let Some(canvas) = self.canvas.as_mut() {
            canvas.bind_mut().reject_slot_typed(slot);
        }
    }

    #[func]
    fn on_bubble_popped(&mut self, volume: f64, pitch: f64) {
        if !self.active || !self.admitted {
            return;
        }
        if let Some(host) = self.host.as_mut()
            && host.has_method("play_bubble_pop")
        {
            host.call_deferred(
                "play_bubble_pop",
                &[volume.to_variant(), pitch.to_variant()],
            );
        }
    }

    #[func]
    fn apply_typed_frame(&mut self, frame: VarDictionary) {
        if !self.active || self.canvas.is_none() {
            return;
        }
        let Some(families) = frame
            .get("families")
            .and_then(|v| v.try_to::<VarArray>().ok())
        else {
            return;
        };
        let mut admitted = false;
        let mut container = self.container_open;
        let mut patch: Option<VarDictionary> = None;
        for entry in families.iter_shared() {
            let Ok(family) = entry.try_to::<VarDictionary>() else {
                continue;
            };
            let name = family
                .get("key")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|k| k.get("logical_name"))
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string());
            let Some(records) = family
                .get("records")
                .and_then(|v| v.try_to::<VarArray>().ok())
            else {
                continue;
            };
            if name.as_deref() == Some("session") && records.len() == 1 {
                if let Ok(session) = records.at(0).try_to::<VarDictionary>() {
                    let phase = session
                        .get("phase")
                        .and_then(|v| v.try_to::<GString>().ok())
                        .map(|s| s.to_string());
                    let terminal_nil = session.get("terminal").is_none_or(|v| v.is_nil());
                    admitted = phase.as_deref() == Some("Admitted") && terminal_nil;
                }
                continue;
            }
            let Some(family_name) = name.as_deref() else {
                continue;
            };
            if !matches!(family_name, "inventory-ui" | "world-ui") {
                continue;
            }
            for item in records.iter_shared() {
                let Ok(record) = item.try_to::<VarDictionary>() else {
                    continue;
                };
                let Some(view) = record
                    .get("view")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                else {
                    continue;
                };
                let tag = view
                    .get("tag")
                    .and_then(|v| v.try_to::<GString>().ok())
                    .map(|s| s.to_string());
                let operation = record
                    .get("header")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .and_then(|h| h.get("operation"))
                    .and_then(|v| v.try_to::<GString>().ok())
                    .map(|s| s.to_string());
                let Some(tag_str) = tag.as_deref() else {
                    continue;
                };
                if family_name == "inventory-ui"
                    && matches!(tag_str, "Chest" | "Furnace" | "Closed")
                {
                    container = tag_str != "Closed" && operation.as_deref() == Some("Upsert");
                }
                if !((family_name == "inventory-ui" && tag_str == "Inventory")
                    || (family_name == "world-ui" && tag_str == "Survival"))
                {
                    continue;
                }
                let dict = patch.get_or_insert_with(VarDictionary::new);
                let value = if operation.as_deref() == Some("Remove") {
                    VarDictionary::new().to_variant()
                } else {
                    view.get("value").unwrap_or_else(Variant::nil)
                };
                dict.set(tag_str.to_ascii_lowercase().as_str(), &value);
            }
        }
        if !admitted {
            if self.admitted {
                self.clear();
            }
            return;
        }
        if !self.admitted || container != self.container_open {
            self.container_open = container;
            self.sync_blocked();
        }
        if let Some(patch) = patch {
            let applied = self.canvas.as_mut().is_some_and(|c| {
                c.call("apply_hud", &[patch.to_variant()])
                    .try_to::<bool>()
                    .unwrap_or(false)
            });
            if !applied {
                self.clear();
                return;
            }
        }
        self.admitted = true;
    }
}

impl MornleaHudBar {
    pub(crate) fn bind_parent_host(&mut self) -> Result<(), &'static str> {
        let Some(host) = self.base().get_parent() else {
            return Err("HUD selection handler unavailable");
        };
        if !host.has_method("select_hotbar") {
            return Err("HUD selection handler unavailable");
        }
        let Some(canvas) = self.canvas.as_ref() else {
            return Err("HUD atlas unavailable");
        };
        if !canvas.bind().assets_ready_typed() {
            return Err("HUD atlas unavailable");
        }
        self.host = Some(host);
        Ok(())
    }

    pub(crate) fn activate(&mut self, _epoch: i64) {
        self.reset();
        self.active = true;
        self.base_mut().set_process(true);
    }

    pub(crate) fn reset(&mut self) {
        self.blocked = false;
        self.host_blocked = false;
        self.clear();
        self.sync_blocked();
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.blocked = false;
        self.host_blocked = false;
        self.base_mut().set_process(false);
        self.clear();
        self.sync_blocked();
        self.host = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active || self.canvas.is_none() {
            return;
        }
        if !frame_admitted(frame) {
            if self.admitted {
                self.clear();
            }
            return;
        }
        let mut container = self.container_open;
        let mut inventory: Option<Option<Hotbar>> = None;
        let mut survival: Option<Option<Survival>> = None;
        for family in frame.families() {
            match family.records() {
                FamilyRecords::InventoryUi(records) => {
                    for record in records {
                        let upsert = record.header().operation() == FamilyOperation::Upsert;
                        match record.view() {
                            InventoryUiView::Chest(_) | InventoryUiView::Furnace(_) => {
                                container = upsert;
                            }
                            InventoryUiView::Closed(_) => {
                                container = false;
                            }
                            InventoryUiView::Inventory(state) => {
                                if upsert {
                                    if let Some(bar) = hotbar_from_inventory(state) {
                                        inventory = Some(Some(bar));
                                    }
                                } else {
                                    inventory = Some(None);
                                }
                            }
                            InventoryUiView::Crafting(_) | InventoryUiView::Rejected(_) => {}
                        }
                    }
                }
                FamilyRecords::WorldUi(records) => {
                    for record in records {
                        if let WorldUiView::Survival(state) = record.view() {
                            if record.header().operation() == FamilyOperation::Upsert {
                                survival = Some(Some(Survival {
                                    health: state.health(),
                                    hunger: state.hunger(),
                                    oxygen: state.oxygen(),
                                    armor: state.armor_points(),
                                    saturation_zero: state.saturation_zero(),
                                }));
                            } else {
                                survival = Some(None);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !self.admitted || container != self.container_open {
            self.container_open = container;
            self.sync_blocked();
        }
        if (inventory.is_some() || survival.is_some())
            && let Some(canvas) = self.canvas.as_mut()
            && !MornleaHud::apply_rust_patch(canvas, inventory, survival)
        {
            self.clear();
            return;
        }
        self.admitted = true;
    }

    fn forward_select_hotbar(&mut self, slot: i64) -> bool {
        let Some(host) = self.host.as_mut() else {
            return false;
        };
        if let Ok(mut feature_host) = host.clone().try_cast::<MornleaFeatureHost>() {
            return feature_host.bind_mut().select_hotbar_typed(slot);
        }
        host.call("select_hotbar", &[slot.to_variant()])
            .try_to::<bool>()
            .unwrap_or(false)
    }

    fn host_blocks_hotbar(&self) -> bool {
        self.host
            .as_ref()
            .and_then(|host| host.clone().try_cast::<MornleaFeatureHost>().ok())
            .is_some_and(|feature_host| feature_host.bind().ui_mode().blocks_hud_hotbar())
    }

    fn clear(&mut self) {
        self.admitted = false;
        self.container_open = false;
        if let Some(canvas) = self.canvas.as_mut() {
            canvas.bind_mut().clear_hud_typed();
        }
        self.sync_blocked();
    }

    fn sync_blocked(&mut self) {
        let effective = self.blocked || self.container_open || self.host_blocked;
        if self.canvas_blocked != Some(effective)
            && let Some(canvas) = self.canvas.as_mut()
        {
            self.canvas_blocked = Some(effective);
            canvas.bind_mut().set_ui_blocked_typed(effective);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{HotbarSlot, InventoryState, InventoryStateParts, items};

    #[test]
    fn hotbar_populates_selected_item_name_and_clears_for_empty_slot() {
        let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
        hotbar[0] = ItemStack::try_new(items::ITEM_STONE, 4, 0).unwrap();
        let with_stone = InventoryState::try_new(InventoryStateParts {
            selected: HotbarSlot::new(0).unwrap(),
            hotbar,
            backpack: [ItemStack::EMPTY; items::BACKPACK_SLOTS],
            armor: [ItemStack::EMPTY; items::ARMOR_SLOTS],
            carried: ItemStack::EMPTY,
        })
        .unwrap();
        let built = hotbar_from_inventory(&with_stone).unwrap();
        assert!(built.selected_name == HudLabel::from_str("Stone"));

        let empty_sel = InventoryState::try_new(InventoryStateParts {
            selected: HotbarSlot::new(1).unwrap(),
            hotbar,
            backpack: [ItemStack::EMPTY; items::BACKPACK_SLOTS],
            armor: [ItemStack::EMPTY; items::ARMOR_SLOTS],
            carried: ItemStack::EMPTY,
        })
        .unwrap();
        let built_empty = hotbar_from_inventory(&empty_sel).unwrap();
        assert!(built_empty.selected_name.is_none());
    }
}
