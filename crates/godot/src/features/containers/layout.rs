use domain::items::{ARMOR_SLOTS, BACKPACK_SLOTS, HOTBAR_SLOTS};
use domain::{CHEST_MENU_SLOTS, FURNACE_MENU_SLOTS, INVENTORY_MENU_SLOTS, WORKBENCH_MENU_SLOTS};

pub(crate) const PANEL_WIDTH: f32 = 176.0;
pub(crate) const SLOT_PITCH: f32 = 18.0;
pub(crate) const SLOT_INNER: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScreenKind {
    Inventory,
    Workbench,
    Chest,
    Furnace,
}

impl ScreenKind {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Inventory => "Inventory",
            Self::Workbench => "Crafting",
            Self::Chest => "Chest",
            Self::Furnace => "Furnace",
        }
    }

    pub(crate) fn panel_height(self) -> f32 {
        match self {
            Self::Inventory | Self::Workbench | Self::Furnace => 166.0,
            Self::Chest => 168.0,
        }
    }

    pub(crate) fn pack_top(self) -> f32 {
        match self {
            Self::Inventory | Self::Workbench | Self::Furnace => 84.0,
            Self::Chest => 85.0,
        }
    }

    pub(crate) fn slot_count(self) -> usize {
        match self {
            Self::Inventory => usize::from(INVENTORY_MENU_SLOTS),
            Self::Workbench => usize::from(WORKBENCH_MENU_SLOTS),
            Self::Chest => usize::from(CHEST_MENU_SLOTS),
            Self::Furnace => usize::from(FURNACE_MENU_SLOTS),
        }
    }

    pub(crate) fn slot_role(self, slot: u8) -> Option<SlotRole> {
        let index = usize::from(slot);
        if index >= self.slot_count() {
            return None;
        }
        Some(match self {
            Self::Inventory => match index {
                0 => SlotRole::CraftResult,
                1..=4 => SlotRole::CraftInput(index - 1),
                5..=8 => SlotRole::Armor(index - 5),
                9..=35 => SlotRole::Backpack(index - 9),
                _ => SlotRole::Hotbar(index - 36),
            },
            Self::Workbench => match index {
                0 => SlotRole::CraftResult,
                1..=9 => SlotRole::CraftInput(index - 1),
                10..=36 => SlotRole::Backpack(index - 10),
                _ => SlotRole::Hotbar(index - 37),
            },
            Self::Chest => match index {
                0..=26 => SlotRole::Chest(index),
                27..=53 => SlotRole::Backpack(index - 27),
                _ => SlotRole::Hotbar(index - 54),
            },
            Self::Furnace => match index {
                0 => SlotRole::FurnaceInput,
                1 => SlotRole::FurnaceFuel,
                2 => SlotRole::FurnaceOutput,
                3..=29 => SlotRole::Backpack(index - 3),
                _ => SlotRole::Hotbar(index - 30),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotRole {
    CraftResult,
    CraftInput(usize),
    Armor(usize),
    Backpack(usize),
    Hotbar(usize),
    Chest(usize),
    FurnaceInput,
    FurnaceFuel,
    FurnaceOutput,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GuiRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl GuiRect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SlotEntry {
    pub slot: u8,
    pub role: SlotRole,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitTarget {
    Slot(u8),
    Panel,
    Outside,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContainerLayout {
    pub kind: ScreenKind,
    pub scale: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub panel_w: f32,
    pub panel_h: f32,
    pub slots: Vec<SlotEntry>,
}

impl ContainerLayout {
    pub(crate) fn build(kind: ScreenKind, viewport_w: f32, viewport_h: f32) -> Option<Self> {
        if viewport_w < 1.0 || viewport_h < 1.0 {
            return None;
        }
        let scale = (viewport_w / 320.0)
            .min(viewport_h / 240.0)
            .floor()
            .max(1.0);
        let panel_w = PANEL_WIDTH;
        let panel_h = kind.panel_height();
        let origin_x = ((viewport_w - panel_w * scale) * 0.5).floor();
        let origin_y = ((viewport_h - panel_h * scale) * 0.5).floor();
        let slots = build_slots(kind);
        debug_assert_eq!(slots.len(), kind.slot_count());
        Some(Self {
            kind,
            scale,
            origin_x,
            origin_y,
            panel_w,
            panel_h,
            slots,
        })
    }

    pub(crate) fn screen_to_panel(&self, sx: f32, sy: f32) -> (f32, f32) {
        (
            (sx - self.origin_x) / self.scale,
            (sy - self.origin_y) / self.scale,
        )
    }

    pub(crate) fn panel_to_screen(&self, px: f32, py: f32) -> (f32, f32) {
        (
            self.origin_x + px * self.scale,
            self.origin_y + py * self.scale,
        )
    }

    pub(crate) fn hit_test(&self, sx: f32, sy: f32) -> HitTarget {
        let (px, py) = self.screen_to_panel(sx, sy);
        if px < 0.0 || py < 0.0 || px >= self.panel_w || py >= self.panel_h {
            return HitTarget::Outside;
        }
        for entry in &self.slots {
            if GuiRect::new(entry.x, entry.y, SLOT_PITCH, SLOT_PITCH).contains(px, py) {
                return HitTarget::Slot(entry.slot);
            }
        }
        HitTarget::Panel
    }

    pub(crate) fn craft_arrow_rect(&self) -> Option<GuiRect> {
        match self.kind {
            ScreenKind::Inventory => Some(GuiRect::new(131.0, 30.0, 16.0, 12.0)),
            ScreenKind::Workbench => Some(GuiRect::new(90.0, 37.0, 24.0, 14.0)),
            ScreenKind::Furnace => Some(GuiRect::new(79.0, 35.0, 24.0, 16.0)),
            ScreenKind::Chest => None,
        }
    }

    pub(crate) fn furnace_flame_rect(&self) -> Option<GuiRect> {
        match self.kind {
            ScreenKind::Furnace => Some(GuiRect::new(58.0, 37.0, 14.0, 14.0)),
            _ => None,
        }
    }

    pub(crate) fn inventory_preview_rect(&self) -> Option<GuiRect> {
        match self.kind {
            ScreenKind::Inventory => Some(GuiRect::new(28.0, 8.0, 52.0, 72.0)),
            _ => None,
        }
    }
}

fn push_player_pack(slots: &mut Vec<SlotEntry>, first_backpack_slot: u8, pack_y: f32) {
    for index in 0..BACKPACK_SLOTS {
        let row = index / 9;
        let col = index % 9;
        slots.push(SlotEntry {
            slot: first_backpack_slot + index as u8,
            role: SlotRole::Backpack(index),
            x: 8.0 + col as f32 * SLOT_PITCH,
            y: pack_y + row as f32 * SLOT_PITCH,
        });
    }
    let first_hotbar = first_backpack_slot + BACKPACK_SLOTS as u8;
    for index in 0..HOTBAR_SLOTS {
        slots.push(SlotEntry {
            slot: first_hotbar + index as u8,
            role: SlotRole::Hotbar(index),
            x: 8.0 + index as f32 * SLOT_PITCH,
            y: pack_y + 58.0,
        });
    }
}

fn build_slots(kind: ScreenKind) -> Vec<SlotEntry> {
    let mut slots = Vec::with_capacity(kind.slot_count());
    let pack_y = kind.pack_top();
    match kind {
        ScreenKind::Inventory => {
            slots.push(SlotEntry {
                slot: 0,
                role: SlotRole::CraftResult,
                x: 150.0,
                y: 27.0,
            });
            for index in 0..4 {
                let row = index / 2;
                let col = index % 2;
                slots.push(SlotEntry {
                    slot: 1 + index as u8,
                    role: SlotRole::CraftInput(index),
                    x: 92.0 + col as f32 * SLOT_PITCH,
                    y: 18.0 + row as f32 * SLOT_PITCH,
                });
            }
            for index in 0..ARMOR_SLOTS {
                slots.push(SlotEntry {
                    slot: 5 + index as u8,
                    role: SlotRole::Armor(index),
                    x: 8.0,
                    y: 8.0 + index as f32 * SLOT_PITCH,
                });
            }
            push_player_pack(&mut slots, 9, pack_y);
        }
        ScreenKind::Workbench => {
            slots.push(SlotEntry {
                slot: 0,
                role: SlotRole::CraftResult,
                x: 124.0,
                y: 35.0,
            });
            for index in 0..9 {
                let row = index / 3;
                let col = index % 3;
                slots.push(SlotEntry {
                    slot: 1 + index as u8,
                    role: SlotRole::CraftInput(index),
                    x: 30.0 + col as f32 * SLOT_PITCH,
                    y: 17.0 + row as f32 * SLOT_PITCH,
                });
            }
            push_player_pack(&mut slots, 10, pack_y);
        }
        ScreenKind::Chest => {
            for index in 0..27 {
                let row = index / 9;
                let col = index % 9;
                slots.push(SlotEntry {
                    slot: index as u8,
                    role: SlotRole::Chest(index),
                    x: 8.0 + col as f32 * SLOT_PITCH,
                    y: 18.0 + row as f32 * SLOT_PITCH,
                });
            }
            push_player_pack(&mut slots, 27, pack_y);
        }
        ScreenKind::Furnace => {
            slots.push(SlotEntry {
                slot: 0,
                role: SlotRole::FurnaceInput,
                x: 56.0,
                y: 17.0,
            });
            slots.push(SlotEntry {
                slot: 1,
                role: SlotRole::FurnaceFuel,
                x: 56.0,
                y: 53.0,
            });
            slots.push(SlotEntry {
                slot: 2,
                role: SlotRole::FurnaceOutput,
                x: 116.0,
                y: 35.0,
            });
            push_player_pack(&mut slots, 3, pack_y);
        }
    }
    slots
}
