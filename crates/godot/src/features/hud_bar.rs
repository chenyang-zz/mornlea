use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use ::client::presentation::{InventoryUiView, WorldUiView};
use domain::items::{HOTBAR_SLOTS, ItemStack};
use domain::survival::FREEZING_TEMPERATURE_C;
use godot::classes::{Control, IControl, InputEvent, Node};
use godot::prelude::*;

use crate::host::feature_host::MornleaFeatureHost;
use crate::hud::atlas::item_name;
use crate::hud::attack::AttackCooldownTracker;
use crate::hud::model::{Hotbar, Label as HudLabel, Survival};
use crate::hud::{LiveHudExtras, MornleaHud, UnderwaterTracker};

use super::frame_admitted;

fn dict_get<T: godot::meta::FromGodot>(dict: &VarDictionary, key: &str) -> Option<T> {
    dict.get(key)?.try_to::<T>().ok()
}

fn dict_str(dict: &VarDictionary, key: &str) -> Option<String> {
    dict_get::<GString>(dict, key).map(|s| s.to_string())
}

pub(crate) fn hotbar_from_inventory(state: &domain::InventoryState) -> Option<Hotbar> {
    let selected = usize::from(state.selected().get());
    if selected >= HOTBAR_SLOTS || state.hotbar().len() != HOTBAR_SLOTS {
        return None;
    }
    let mut slots = [ItemStack::EMPTY; HOTBAR_SLOTS];
    slots.copy_from_slice(state.hotbar());
    Some(Hotbar {
        selected,
        selected_name: HudLabel::from_str(item_name(slots[selected].item())),
        slots,
    })
}

#[derive(GodotClass)]
#[class(base=Control, init)]
pub(crate) struct MornleaHudBar {
    canvas: Option<Gd<MornleaHud>>,
    host: Option<Gd<Node>>,
    active: bool,
    admitted: bool,
    blocked: bool,
    container_open: bool,
    host_blocked: bool,
    canvas_blocked: Option<bool>,
    underwater: UnderwaterTracker,
    attack: AttackCooldownTracker,
    frozen: bool,
    live_extras: LiveHudExtras,
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaHudBar {
    fn ready(&mut self) {
        self.canvas = self.base().try_get_node_as::<MornleaHud>("Canvas");
        self.base_mut().set_process(false);
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if !self.active
            || !self.admitted
            || event.is_echo()
            || !event.is_action_pressed("toggle_hud")
        {
            return;
        }
        let Some(mut host) = self.feature_host() else {
            return;
        };
        self.set_host_blocked(host.bind().ui_mode().blocks_hud_hotbar());
        if self.blocked || self.container_open || self.host_blocked {
            return;
        }
        let signals = {
            let mut guard = host.bind_mut();
            guard.toggle_hud_hidden();
            guard.live_hud_signals()
        };
        self.sync_extras(
            signals.third_person,
            signals.hide_hud,
            signals.living_target,
        );
        if let Some(mut viewport) = self.base().get_viewport() {
            viewport.set_input_as_handled();
        }
    }

    fn process(&mut self, delta: f64) {
        if !self.active {
            return;
        }
        let signals = self
            .feature_host()
            .map(|host| host.bind().live_hud_signals());
        self.set_host_blocked(signals.is_some_and(|s| s.blocks_hotbar));
        if self.admitted
            && let Some(signals) = signals
        {
            self.attack.observe_swing(signals.swing_counter);
            self.attack.step(delta as f32);
            self.sync_extras(
                signals.third_person,
                signals.hide_hud,
                signals.living_target,
            );
        }
    }

    fn exit_tree(&mut self) {
        self.deactivate();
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
        self.bind_parent_host()
            .err()
            .map_or_else(GString::new, GString::from)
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
        let blocked = self
            .feature_host()
            .is_some_and(|h| h.bind().ui_mode().blocks_hud_hotbar());
        self.set_host_blocked(blocked);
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
        if self.active
            && self.admitted
            && let Some(host) = self.host.as_mut()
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
        let Some(families) = (self.active && self.canvas.is_some())
            .then(|| dict_get::<VarArray>(&frame, "families"))
            .flatten()
        else {
            return;
        };
        let (mut admitted, mut container, mut patch) = (false, self.container_open, None);
        for entry in families.iter_shared() {
            if let Ok(family) = entry.try_to::<VarDictionary>()
                && let Some(name) = dict_get::<VarDictionary>(&family, "key")
                    .and_then(|k| dict_str(&k, "logical_name"))
                && let Some(records) = dict_get::<VarArray>(&family, "records")
            {
                if name == "session" && records.len() == 1 {
                    if let Ok(s) = records.at(0).try_to::<VarDictionary>() {
                        admitted = dict_str(&s, "phase").as_deref() == Some("Admitted")
                            && s.get("terminal").is_none_or(|v| v.is_nil());
                    }
                    continue;
                }
                for item in records.iter_shared() {
                    if let Ok(rec) = item.try_to::<VarDictionary>()
                        && let Some(view) = dict_get::<VarDictionary>(&rec, "view")
                        && let Some(tag) = dict_str(&view, "tag")
                    {
                        let op = dict_get::<VarDictionary>(&rec, "header")
                            .and_then(|h| dict_str(&h, "operation"));
                        match (name.as_str(), tag.as_str()) {
                            ("inventory-ui", "Chest" | "Furnace") => {
                                container = op.as_deref() == Some("Upsert")
                            }
                            ("inventory-ui", "Closed") => container = false,
                            ("inventory-ui", "Inventory") | ("world-ui", "Survival") => {
                                let val = if op.as_deref() == Some("Remove") {
                                    VarDictionary::new().to_variant()
                                } else {
                                    view.get("value").unwrap_or_else(Variant::nil)
                                };
                                patch
                                    .get_or_insert_with(VarDictionary::new)
                                    .set(tag.to_ascii_lowercase().as_str(), &val);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !self.accept_admitted(admitted, container) {
            return;
        }
        if let Some(patch) = patch
            && !self.canvas.as_mut().is_some_and(|c| {
                c.call("apply_hud", &[patch.to_variant()])
                    .try_to::<bool>()
                    .unwrap_or(false)
            })
        {
            self.clear();
            return;
        }
        self.admitted = true;
    }
}

impl MornleaHudBar {
    pub(crate) fn bind_parent_host(&mut self) -> Result<(), &'static str> {
        let host = self
            .base()
            .get_parent()
            .filter(|h| h.has_method("select_hotbar"))
            .ok_or("HUD selection handler unavailable")?;
        self.canvas
            .as_ref()
            .filter(|c| c.bind().assets_ready_typed())
            .ok_or("HUD atlas unavailable")?;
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
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.base_mut().set_process(false);
        self.reset();
        self.host = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active || self.canvas.is_none() {
            return;
        }
        if !frame_admitted(frame) {
            self.accept_admitted(false, false);
            return;
        }
        let (mut container, mut inventory, mut survival) = (self.container_open, None, None);
        for family in frame.families() {
            match family.records() {
                FamilyRecords::InventoryUi(records) => {
                    for record in records {
                        let upsert = record.header().operation() == FamilyOperation::Upsert;
                        match record.view() {
                            InventoryUiView::Chest(_) | InventoryUiView::Furnace(_) => {
                                container = upsert
                            }
                            InventoryUiView::Closed(_) => container = false,
                            InventoryUiView::Inventory(state) if upsert => {
                                if let Some(bar) = hotbar_from_inventory(state) {
                                    self.attack.observe_held(bar.slots[bar.selected].item());
                                    inventory = Some(Some(bar));
                                }
                            }
                            InventoryUiView::Inventory(_) => {
                                self.attack.reset();
                                inventory = Some(None);
                            }
                            InventoryUiView::Crafting(_) | InventoryUiView::Rejected(_) => {}
                        }
                    }
                }
                FamilyRecords::WorldUi(records) => {
                    for record in records {
                        let upsert = record.header().operation() == FamilyOperation::Upsert;
                        match record.view() {
                            WorldUiView::Survival(s) if upsert => {
                                self.underwater.observe(s.oxygen());
                                survival = Some(Some(Survival {
                                    health: s.health(),
                                    hunger: s.hunger(),
                                    oxygen: s.oxygen(),
                                    armor: s.armor_points(),
                                    saturation_zero: s.saturation_zero(),
                                }));
                            }
                            WorldUiView::Survival(_) => {
                                self.underwater.reset();
                                survival = Some(None);
                            }
                            WorldUiView::Environment(w) => {
                                self.frozen = upsert && w.temperature() <= FREEZING_TEMPERATURE_C;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        self.accept_admitted(true, container);
        let (attack, attack_delay) = self.attack.snapshot();
        let next = LiveHudExtras {
            underwater: self.underwater.is_underwater(),
            attack,
            attack_delay,
            living_target: self.live_extras.living_target && attack.is_some(),
            frozen: self.frozen,
            ..self.live_extras
        };
        let extras = (next != self.live_extras).then_some(next);
        if (inventory.is_some() || survival.is_some() || extras.is_some())
            && let Some(canvas) = self.canvas.as_mut()
        {
            if !MornleaHud::apply_rust_patch(canvas, inventory, survival, extras) {
                self.clear();
                return;
            }
            if let Some(applied) = extras {
                self.live_extras = applied;
            }
        }
        self.admitted = true;
    }

    fn feature_host(&self) -> Option<Gd<MornleaFeatureHost>> {
        self.host
            .as_ref()
            .and_then(|h| h.clone().try_cast::<MornleaFeatureHost>().ok())
    }

    fn forward_select_hotbar(&mut self, slot: i64) -> bool {
        if let Some(mut host) = self.feature_host() {
            return host.bind_mut().select_hotbar_typed(slot);
        }
        self.host.as_mut().is_some_and(|h| {
            h.call("select_hotbar", &[slot.to_variant()])
                .try_to::<bool>()
                .unwrap_or(false)
        })
    }

    fn set_host_blocked(&mut self, blocked: bool) {
        if blocked != self.host_blocked {
            self.host_blocked = blocked;
            self.sync_blocked();
        }
    }

    fn sync_extras(&mut self, third_person: bool, hide_hud: bool, living_target: bool) {
        let (attack, attack_delay) = self.attack.snapshot();
        let extras = LiveHudExtras {
            third_person,
            hide_hud,
            underwater: self.underwater.is_underwater(),
            attack,
            attack_delay,
            living_target: living_target && attack.is_some(),
            frozen: self.frozen,
        };
        if extras != self.live_extras
            && let Some(canvas) = self.canvas.as_mut()
            && MornleaHud::apply_rust_patch(canvas, None, None, Some(extras))
        {
            self.live_extras = extras;
        }
    }

    fn accept_admitted(&mut self, admitted: bool, container: bool) -> bool {
        if !admitted {
            if self.admitted {
                self.clear();
            }
            return false;
        }
        if !self.admitted || container != self.container_open {
            self.container_open = container;
            self.sync_blocked();
        }
        true
    }

    fn clear(&mut self) {
        self.admitted = false;
        self.container_open = false;
        self.underwater.reset();
        self.attack.reset();
        self.frozen = false;
        self.live_extras = LiveHudExtras::default();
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
        for (sel, want) in [(0, HudLabel::from_str("Stone")), (1, None)] {
            let state = InventoryState::try_new(InventoryStateParts {
                selected: HotbarSlot::new(sel).unwrap(),
                hotbar,
                backpack: [ItemStack::EMPTY; items::BACKPACK_SLOTS],
                armor: [ItemStack::EMPTY; items::ARMOR_SLOTS],
                carried: ItemStack::EMPTY,
            })
            .unwrap();
            assert!(hotbar_from_inventory(&state).unwrap().selected_name == want);
        }
    }
}
