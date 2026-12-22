use domain::items::{ITEM_NONE, item_stack_limit};
use domain::{DragMode, HotbarSlot, MenuAction, RejectReason};
use storage::ItemStack;

use super::{MenuSession, same_stack_kind, split_stack, tidy_stack};

impl MenuSession {
    pub(crate) fn apply_action(&mut self, action: MenuAction) -> Result<(), RejectReason> {
        let is_drag = matches!(
            action,
            MenuAction::QuickCraftStart { .. }
                | MenuAction::QuickCraftAdd { .. }
                | MenuAction::QuickCraftEnd
        );
        if !is_drag && self.drag.is_some() {
            self.reset_drag();
            return Ok(());
        }
        match action {
            MenuAction::QuickCraftStart { mode } => {
                if self.inventory.carried.item == ITEM_NONE {
                    self.reset_drag();
                } else {
                    self.start_drag(mode);
                }
            }
            MenuAction::QuickCraftAdd { slot } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                self.drag_add(slot);
            }
            MenuAction::QuickCraftEnd => {
                self.drag_end()?;
            }
            MenuAction::Pickup { slot, primary } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                self.pickup(slot, primary);
            }
            MenuAction::ThrowCarried { primary } => {
                if self.inventory.carried.item != ITEM_NONE {
                    if primary {
                        let dropped = std::mem::take(&mut self.inventory.carried);
                        self.push_drop(dropped);
                    } else {
                        let one = split_stack(&mut self.inventory.carried, 1);
                        self.push_drop(one);
                    }
                }
            }
            MenuAction::QuickMove { slot } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                let mut moved = self.quick_move_once(slot);
                let mut loops = 0usize;
                while let Some(prev) = moved {
                    loops += 1;
                    if loops >= 64 {
                        break;
                    }
                    let now = self.get(slot);
                    if now.item == ITEM_NONE || now.item != prev.item {
                        break;
                    }
                    moved = self.quick_move_once(slot);
                }
            }
            MenuAction::Swap { slot, hotbar } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                self.swap_with_hotbar(slot, hotbar);
            }
            MenuAction::ThrowSlot { slot, whole } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                self.throw_slot(slot, whole);
            }
            MenuAction::PickupAll { slot } => {
                let slot = usize::from(slot);
                if slot >= self.kind.slot_count() {
                    return Err(RejectReason::InvalidSlot);
                }
                self.pickup_all(slot);
            }
        }
        Ok(())
    }

    fn pickup(&mut self, slot: usize, primary: bool) {
        let Some(role) = self.role(slot) else {
            return;
        };
        if role.is_result() {
            let Some(output) = self.current_craft_output() else {
                return;
            };
            let carried = self.inventory.carried;
            if carried.item == ITEM_NONE {
                if let Some(taken) = self.consume_craft_once() {
                    self.inventory.carried = taken;
                }
                return;
            }
            let max = item_stack_limit(carried.item).unwrap_or(0);
            if same_stack_kind(carried, output)
                && carried.count.saturating_add(output.count) <= max
                && let Some(taken) = self.consume_craft_once()
            {
                self.inventory.carried.count += taken.count;
            }
            return;
        }
        let clicked = self.get(slot);
        let carried = self.inventory.carried;
        match (clicked.item == ITEM_NONE, carried.item == ITEM_NONE) {
            (true, true) => {}
            (true, false) => {
                if !self.may_place(slot, carried) {
                    return;
                }
                let max = self.slot_max(slot, carried);
                let want = if primary { carried.count } else { 1 };
                let placed = split_stack(&mut self.inventory.carried, want.min(max));
                self.set(slot, placed);
            }
            (false, true) => {
                let take = if primary {
                    clicked.count
                } else {
                    clicked.count.div_ceil(2)
                };
                let mut source = clicked;
                let taken = split_stack(&mut source, take);
                self.set(slot, source);
                self.inventory.carried = taken;
            }
            (false, false) => {
                if !self.may_place(slot, carried) {
                    let max = item_stack_limit(carried.item).unwrap_or(0);
                    if same_stack_kind(clicked, carried) && carried.count < max {
                        let mut source = clicked;
                        let moved = split_stack(&mut source, max - carried.count);
                        self.set(slot, source);
                        self.inventory.carried.count += moved.count;
                    }
                    return;
                }
                if same_stack_kind(clicked, carried) {
                    let max = self.slot_max(slot, carried);
                    let want = if primary { carried.count } else { 1 };
                    let room = max.saturating_sub(clicked.count);
                    let moved = split_stack(&mut self.inventory.carried, want.min(room));
                    if moved.count > 0 {
                        self.set(
                            slot,
                            ItemStack {
                                item: clicked.item,
                                count: clicked.count + moved.count,
                                durability: clicked.durability,
                            },
                        );
                    }
                } else if carried.count <= self.slot_max(slot, carried) {
                    self.set(slot, carried);
                    self.inventory.carried = clicked;
                }
            }
        }
    }

    fn swap_with_hotbar(&mut self, slot: usize, hotbar: HotbarSlot) {
        let hotbar_index = usize::from(hotbar.get());
        let hotbar_slot = self.kind.hotbar_menu_slot(hotbar_index);
        if hotbar_slot == slot {
            return;
        }
        let Some(role) = self.role(slot) else {
            return;
        };
        let in_hotbar = self.inventory.slots[hotbar_index];
        if role.is_result() {
            if in_hotbar.item == ITEM_NONE
                && let Some(taken) = self.consume_craft_once()
            {
                self.inventory.slots[hotbar_index] = taken;
            }
            return;
        }
        let target = self.get(slot);
        match (in_hotbar.item == ITEM_NONE, target.item == ITEM_NONE) {
            (true, true) => {}
            (true, false) => {
                self.inventory.slots[hotbar_index] = target;
                self.set(slot, ItemStack::default());
            }
            (false, true) => {
                if !self.may_place(slot, in_hotbar) {
                    return;
                }
                let max = self.slot_max(slot, in_hotbar);
                let mut source = in_hotbar;
                let take = source.count.min(max);
                let placed = split_stack(&mut source, take);
                self.inventory.slots[hotbar_index] = tidy_stack(source);
                self.set(slot, placed);
            }
            (false, false) => {
                if self.may_place(slot, in_hotbar)
                    && in_hotbar.count <= self.slot_max(slot, in_hotbar)
                {
                    self.inventory.slots[hotbar_index] = target;
                    self.set(slot, in_hotbar);
                }
            }
        }
    }

    fn throw_slot(&mut self, slot: usize, whole: bool) {
        if self.inventory.carried.item != ITEM_NONE {
            return;
        }
        let Some(role) = self.role(slot) else {
            return;
        };
        if role.is_result() {
            if let Some(first) = self.consume_craft_once() {
                let first_item = first.item;
                self.push_drop(first);
                if whole {
                    for _ in 1..64 {
                        if self.current_craft_output().map(|s| s.item) != Some(first_item) {
                            break;
                        }
                        match self.consume_craft_once() {
                            Some(next) => self.push_drop(next),
                            None => break,
                        }
                    }
                }
            }
            return;
        }
        let mut source = self.get(slot);
        if source.item == ITEM_NONE {
            return;
        }
        let amount = if whole { source.count } else { 1 };
        let dropped = split_stack(&mut source, amount);
        self.set(slot, source);
        self.push_drop(dropped);
    }

    fn drag_add(&mut self, slot: usize) {
        let carried = self.inventory.carried;
        let Some(state) = self.drag else {
            return;
        };
        if carried.item == ITEM_NONE {
            self.reset_drag();
            return;
        }
        let len = usize::from(state.len);
        if len >= state.slots.len()
            || state.slots[..len].contains(&(slot as u8))
            || !self.can_drag_to(slot)
            || !self.may_place(slot, carried)
            || !self.quick_replace(slot, carried)
            || usize::from(carried.count) <= len
        {
            return;
        }
        if let Some(state) = &mut self.drag {
            state.slots[len] = slot as u8;
            state.len += 1;
        }
    }

    fn drag_end(&mut self) -> Result<(), RejectReason> {
        let Some(state) = self.drag.take() else {
            return Ok(());
        };
        let len = usize::from(state.len);
        if len == 0 || self.inventory.carried.item == ITEM_NONE {
            return Ok(());
        }
        if len == 1 {
            let slot = usize::from(state.slots[0]);
            let primary = matches!(state.mode, DragMode::EvenSplit);
            self.pickup(slot, primary);
            return Ok(());
        }
        let carried = self.inventory.carried;
        let carried_max = item_stack_limit(carried.item).unwrap_or(0);
        let place = match state.mode {
            DragMode::EvenSplit => carried.count / len as u8,
            DragMode::SingleEach => 1,
        };
        if place == 0 {
            return Ok(());
        }
        let mut remaining = i32::from(carried.count);
        for &raw in &state.slots[..len] {
            let slot = usize::from(raw);
            if !self.can_drag_to(slot)
                || !self.may_place(slot, carried)
                || !self.quick_replace(slot, carried)
            {
                continue;
            }
            let have = self.get(slot).count;
            let max = carried_max.min(self.slot_max(slot, carried));
            let next_count = have.saturating_add(place).min(max);
            let added = i32::from(next_count) - i32::from(have);
            if added <= 0 || added > remaining {
                continue;
            }
            remaining -= added;
            self.set(
                slot,
                ItemStack {
                    item: carried.item,
                    count: next_count,
                    durability: carried.durability,
                },
            );
        }
        self.inventory.carried = if remaining <= 0 {
            ItemStack::default()
        } else {
            ItemStack {
                item: carried.item,
                count: remaining as u8,
                durability: carried.durability,
            }
        };
        Ok(())
    }

    fn pickup_all(&mut self, clicked_slot: usize) {
        if self.inventory.carried.item == ITEM_NONE {
            return;
        }
        if self.get(clicked_slot).item != ITEM_NONE {
            return;
        }
        let max = item_stack_limit(self.inventory.carried.item).unwrap_or(0);
        let total = self.kind.slot_count();
        for pass in 0..2 {
            for slot in 0..total {
                if self.inventory.carried.count >= max {
                    return;
                }
                let Some(role) = self.role(slot) else {
                    continue;
                };
                if !role.can_pick_all_from() {
                    continue;
                }
                let item = self.get(slot);
                if item.item == ITEM_NONE || !same_stack_kind(item, self.inventory.carried) {
                    continue;
                }
                let item_max = item_stack_limit(item.item).unwrap_or(0);
                if pass == 0 && item.count == item_max {
                    continue;
                }
                let room = max - self.inventory.carried.count;
                let mut source = item;
                let take = source.count.min(room);
                let moved = split_stack(&mut source, take);
                self.set(slot, source);
                self.inventory.carried.count += moved.count;
            }
        }
    }
}
