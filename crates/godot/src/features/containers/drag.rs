use domain::items::{
    ARMOR_SLOTS, ItemStack, armor_slot_for_item, is_furnace_fuel, item_stack_limit,
};
use domain::{CHEST_MENU_SLOTS, DragMode, HotbarSlot, MenuAction};

use super::input::ContainersState;
use super::layout::{HitTarget, ScreenKind, SlotRole};

pub(crate) const DOUBLE_CLICK_WINDOW_MS: u64 = 250;
pub(crate) const MAX_DRAG_SLOTS: usize = CHEST_MENU_SLOTS as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseClickButton {
    Left,
    Right,
}

impl MouseClickButton {
    pub(crate) fn drag_mode(self) -> DragMode {
        match self {
            Self::Left => DragMode::EvenSplit,
            Self::Right => DragMode::SingleEach,
        }
    }

    pub(crate) fn is_primary(self) -> bool {
        matches!(self, Self::Left)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveDrag {
    mode: DragMode,
    slots: Vec<u8>,
}

impl ActiveDrag {
    pub(crate) fn button(&self) -> MouseClickButton {
        match self.mode {
            DragMode::EvenSplit => MouseClickButton::Left,
            DragMode::SingleEach => MouseClickButton::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DragSlotPreview {
    pub slot: u8,
    pub count: u8,
    pub capped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DragPreview {
    pub carried: ItemStack,
    pub slots: Vec<DragSlotPreview>,
    pub remaining: u8,
}

impl DragPreview {
    pub(crate) fn slot(&self, slot: u8) -> Option<DragSlotPreview> {
        self.slots.iter().copied().find(|entry| entry.slot == slot)
    }
}

fn same_stack_kind(a: ItemStack, b: ItemStack) -> bool {
    a != ItemStack::EMPTY && a.item() == b.item() && a.durability() == b.durability()
}

pub(crate) fn slot_max(role: SlotRole, carried: ItemStack) -> u8 {
    if carried == ItemStack::EMPTY {
        return 0;
    }
    let item_max = item_stack_limit(carried.item()).unwrap_or(0);
    match role {
        SlotRole::Armor(_) => item_max.min(1),
        _ => item_max,
    }
}

fn may_place(role: SlotRole, carried: ItemStack) -> bool {
    if carried == ItemStack::EMPTY {
        return false;
    }
    match role {
        SlotRole::CraftResult | SlotRole::FurnaceOutput => false,
        SlotRole::Armor(index) => {
            index < ARMOR_SLOTS
                && armor_slot_for_item(carried.item())
                    .is_some_and(|(expected, _)| expected == index)
        }
        SlotRole::FurnaceFuel => is_furnace_fuel(carried.item()),
        SlotRole::CraftInput(_)
        | SlotRole::Backpack(_)
        | SlotRole::Hotbar(_)
        | SlotRole::Chest(_)
        | SlotRole::FurnaceInput => true,
    }
}

pub(crate) fn slot_accepts_drag(
    kind: ScreenKind,
    state: &ContainersState,
    slot: u8,
    collected: &[u8],
) -> bool {
    let carried = state.carried();
    if carried == ItemStack::EMPTY {
        return false;
    }
    if collected.len() >= usize::from(carried.count())
        || collected.len() >= MAX_DRAG_SLOTS
        || collected.contains(&slot)
    {
        return false;
    }
    let Some(role) = kind.slot_role(slot) else {
        return false;
    };
    if !may_place(role, carried) {
        return false;
    }
    let max = slot_max(role, carried);
    if max == 0 {
        return false;
    }
    let existing = state.stack_for(kind, role);
    existing == ItemStack::EMPTY || (same_stack_kind(existing, carried) && existing.count() < max)
}

pub(crate) fn compute_drag_preview(
    kind: ScreenKind,
    state: &ContainersState,
    drag: &ActiveDrag,
) -> Option<DragPreview> {
    let carried = state.carried();
    let len = drag.slots.len();
    if carried == ItemStack::EMPTY || len < 2 || len > MAX_DRAG_SLOTS {
        return None;
    }
    let place = match drag.mode {
        DragMode::EvenSplit => carried.count() / len as u8,
        DragMode::SingleEach => 1,
    };
    if place == 0 {
        return None;
    }
    let mut remaining = i32::from(carried.count());
    let mut slots = Vec::with_capacity(len);
    for &slot in &drag.slots {
        let Some(role) = kind.slot_role(slot) else {
            continue;
        };
        if !may_place(role, carried) {
            continue;
        }
        let max = slot_max(role, carried);
        if max == 0 {
            continue;
        }
        let existing = state.stack_for(kind, role);
        let quick_replace = existing == ItemStack::EMPTY
            || (same_stack_kind(existing, carried) && existing.count() <= max);
        if !quick_replace {
            continue;
        }
        let have = existing.count();
        let uncapped = u16::from(have) + u16::from(place);
        let next_count = have.saturating_add(place).min(max);
        let added = i32::from(next_count) - i32::from(have);
        if added <= 0 || added > remaining {
            continue;
        }
        remaining -= added;
        slots.push(DragSlotPreview {
            slot,
            count: next_count,
            capped: uncapped > u16::from(max),
        });
    }
    if slots.is_empty() {
        return None;
    }
    Some(DragPreview {
        carried,
        slots,
        remaining: remaining.max(0) as u8,
    })
}

fn single_slot_action(slot: u8, primary: bool, shift: bool) -> MenuAction {
    if shift {
        MenuAction::QuickMove { slot }
    } else {
        MenuAction::Pickup { slot, primary }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContainerClickState {
    last_left_click: Option<(u64, u8)>,
    drag: Option<ActiveDrag>,
    skip_next_release: bool,
}

impl Default for ContainerClickState {
    fn default() -> Self {
        Self {
            last_left_click: None,
            drag: None,
            // Match Horizon/vanilla AbstractContainerScreen: swallow a stray release
            // from the click that opened or switched the screen.
            skip_next_release: true,
        }
    }
}

impl ContainerClickState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn drag_preview(
        &self,
        kind: ScreenKind,
        state: &ContainersState,
    ) -> Option<DragPreview> {
        let drag = self.drag.as_ref()?;
        compute_drag_preview(kind, state, drag)
    }

    pub(crate) fn on_mouse_press(
        &mut self,
        kind: ScreenKind,
        state: &ContainersState,
        target: HitTarget,
        button: MouseClickButton,
        shift: bool,
        now_ms: u64,
    ) -> Option<MenuAction> {
        self.skip_next_release = false;
        if self.drag.is_some() {
            return None;
        }
        if state.carried() == ItemStack::EMPTY {
            self.skip_next_release = true;
            return match target {
                HitTarget::Outside | HitTarget::Panel => {
                    self.last_left_click = None;
                    None
                }
                HitTarget::Slot(slot) => match button {
                    MouseClickButton::Left => {
                        if shift {
                            self.last_left_click = None;
                            Some(MenuAction::QuickMove { slot })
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
            };
        }

        match target {
            HitTarget::Panel => {
                self.last_left_click = None;
                self.skip_next_release = true;
                None
            }
            HitTarget::Outside => {
                self.last_left_click = None;
                self.drag = Some(ActiveDrag {
                    mode: button.drag_mode(),
                    slots: Vec::new(),
                });
                None
            }
            HitTarget::Slot(slot) => {
                if button == MouseClickButton::Left && !shift {
                    let is_double = self.last_left_click.is_some_and(|(at, prev_slot)| {
                        prev_slot == slot && now_ms.saturating_sub(at) < DOUBLE_CLICK_WINDOW_MS
                    });
                    if is_double {
                        self.last_left_click = None;
                        self.skip_next_release = true;
                        return Some(MenuAction::PickupAll { slot });
                    }
                    self.last_left_click = Some((now_ms, slot));
                } else {
                    self.last_left_click = None;
                }
                let mut slots = Vec::new();
                if !shift && slot_accepts_drag(kind, state, slot, &slots) {
                    slots.push(slot);
                }
                self.drag = Some(ActiveDrag {
                    mode: button.drag_mode(),
                    slots,
                });
                None
            }
        }
    }

    pub(crate) fn on_mouse_move(
        &mut self,
        kind: ScreenKind,
        state: &ContainersState,
        target: HitTarget,
    ) -> bool {
        let HitTarget::Slot(slot) = target else {
            return false;
        };
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        if !slot_accepts_drag(kind, state, slot, &drag.slots) {
            return false;
        }
        drag.slots.push(slot);
        true
    }

    pub(crate) fn on_mouse_release(
        &mut self,
        state: &ContainersState,
        target: HitTarget,
        button: MouseClickButton,
        shift: bool,
    ) -> Vec<MenuAction> {
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.button() != button)
        {
            self.reset();
            return Vec::new();
        }
        if self.skip_next_release {
            self.skip_next_release = false;
            return Vec::new();
        }
        let Some(drag) = self.drag.take() else {
            return Vec::new();
        };
        if state.carried() == ItemStack::EMPTY {
            return Vec::new();
        }
        let primary = button.is_primary();
        match drag.slots.as_slice() {
            [] => match target {
                HitTarget::Outside => vec![MenuAction::ThrowCarried { primary }],
                HitTarget::Slot(slot) => vec![single_slot_action(slot, primary, shift)],
                HitTarget::Panel => Vec::new(),
            },
            &[slot] => vec![single_slot_action(slot, primary, shift)],
            slots => {
                self.last_left_click = None;
                let mut actions = Vec::with_capacity(slots.len() + 2);
                actions.push(MenuAction::QuickCraftStart { mode: drag.mode });
                actions.extend(slots.iter().map(|&slot| MenuAction::QuickCraftAdd { slot }));
                actions.push(MenuAction::QuickCraftEnd);
                actions
            }
        }
    }

    pub(crate) fn on_hotbar_key(
        &mut self,
        hovered_slot: Option<u8>,
        hotbar_index: u8,
        carried_empty: bool,
    ) -> Option<MenuAction> {
        if !carried_empty || self.drag.is_some() {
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
        if !carried_empty || self.drag.is_some() {
            return None;
        }
        let slot = hovered_slot?;
        self.last_left_click = None;
        Some(MenuAction::ThrowSlot { slot, whole })
    }
}
