use super::super::{Layout, PITCH, Painter, WIDTH, rect, tint};
use crate::hud::model::{Label, field};
use domain::items::{HOTBAR_SLOTS, item_stack_limit};
use godot::prelude::*;

const SHOW_TIME: f32 = 5.;
const FADE_TIME: f32 = 2.;
const CLOSE_SLOT: usize = HOTBAR_SLOTS - 1;
#[derive(Clone, Copy, PartialEq, Eq)]
struct SpectatorAction {
    id: i64,
    item: u16,
    enabled: bool,
    label: Label,
}

#[derive(Clone, Copy)]
enum Entry {
    Action(SpectatorAction),
    Close,
}

impl Entry {
    fn enabled(self) -> bool {
        match self {
            Self::Action(action) => action.enabled,
            Self::Close => true,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::hud) struct SpectatorPage {
    slots: [Option<SpectatorAction>; CLOSE_SLOT],
}

impl SpectatorPage {
    pub(super) fn parse(value: &VarDictionary) -> Option<Self> {
        if value.len() != 1 {
            return None;
        }
        let slots: VarArray = field(value, "slots")?;
        if slots.len() != CLOSE_SLOT {
            return None;
        }
        let mut page = Self::default();
        for (slot, entry) in slots.iter_shared().zip(&mut page.slots) {
            if slot.get_type() == VariantType::NIL {
                continue;
            }
            let slot = slot.try_to::<VarDictionary>().ok()?;
            if slot.len() != 4 {
                return None;
            }
            let item = field(&slot, "item")?;
            item_stack_limit(item)?;
            *entry = Some(SpectatorAction {
                id: field(&slot, "action")?,
                item,
                enabled: field(&slot, "enabled")?,
                label: Label::parse(field(&slot, "label")?)?,
            });
        }
        Some(page)
    }

    fn entry(&self, slot: usize) -> Option<Entry> {
        if slot == CLOSE_SLOT {
            Some(Entry::Close)
        } else {
            self.slots.get(slot).copied().flatten().map(Entry::Action)
        }
    }
}

#[derive(Default)]
pub(in crate::hud) struct SpectatorMenu {
    open: Option<OpenMenu>,
}

struct OpenMenu {
    left: f32,
    selected: Option<usize>,
}

impl SpectatorMenu {
    pub fn active(&self) -> bool {
        self.open.is_some()
    }

    pub fn tick(&mut self, seconds: f32) -> bool {
        let before = self.alpha();
        if let Some(menu) = &mut self.open {
            menu.left -= seconds;
            if menu.left <= 0. {
                self.open = None;
            }
        }
        self.alpha() != before
    }

    fn alpha(&self) -> f32 {
        self.open
            .as_ref()
            .map_or(0., |menu| (menu.left / FADE_TIME).min(1.))
    }

    pub fn page_changed(&mut self, old: SpectatorPage, new: SpectatorPage) {
        if let Some(menu) = &mut self.open
            && let Some(slot) = menu.selected
            && slot < CLOSE_SLOT
            && old.slots[slot].map(|a| a.id) != new.slots[slot].map(|a| a.id)
        {
            menu.selected = None;
        }
    }

    pub fn select(&mut self, page: SpectatorPage, slot: usize) -> Option<i64> {
        if slot >= HOTBAR_SLOTS {
            return None;
        }
        let Some(menu) = &mut self.open else {
            self.open = Some(OpenMenu {
                left: SHOW_TIME,
                selected: None,
            });
            return None;
        };
        menu.left = SHOW_TIME;
        let entry = page.entry(slot)?;
        if menu.selected != Some(slot) {
            menu.selected = Some(slot);
            return None;
        }
        match entry {
            Entry::Action(action) if action.enabled => Some(action.id),
            Entry::Action(_) => None,
            Entry::Close => {
                self.open = None;
                None
            }
        }
    }

    pub fn activate(&mut self, page: SpectatorPage) -> Option<i64> {
        match self.open.as_mut() {
            Some(menu) => {
                menu.left = SHOW_TIME;
                let slot = menu.selected?;
                self.select(page, slot)
            }
            None => self.select(page, CLOSE_SLOT),
        }
    }

    pub fn scroll(&mut self, page: SpectatorPage, direction: i32) {
        let Some(menu) = &mut self.open else { return };
        let step = direction.signum();
        if step == 0 {
            return;
        }
        let mut slot = menu.selected.map_or(-1, |slot| slot as i32) + step;
        while (0..HOTBAR_SLOTS as i32).contains(&slot) {
            if page.entry(slot as usize).is_some_and(Entry::enabled) {
                menu.selected = Some(slot as usize);
                menu.left = SHOW_TIME;
                return;
            }
            slot += step;
        }
    }

    pub fn hit(&self, layout: &Layout, position: Vector2) -> Option<usize> {
        self.open.as_ref()?;
        layout.hit(position - Vector2::new(0., self.offset() * layout.scale))
    }

    fn offset(&self) -> f32 {
        (22. * (1. - self.alpha())).floor()
    }
}

impl Painter<'_> {
    pub(in crate::hud) fn spectator(&mut self, page: SpectatorPage, menu: &SpectatorMenu) {
        let Some(open) = &menu.open else { return };
        let alpha = menu.alpha();
        let y = menu.offset();
        let fade = |rgba| {
            let mut color = tint(rgba);
            color.a *= alpha;
            color
        };
        self.canvas
            .draw_rect(rect(0., y, WIDTH, 22.), fade(0x10121bd9));
        self.canvas
            .draw_rect(rect(1., y + 1., WIDTH - 2., 1.), fade(0x9ca0b0ff));
        for slot in 0..HOTBAR_SLOTS {
            let x = PITCH * slot as f32 + 2.;
            let selected = open.selected == Some(slot);
            if selected {
                self.canvas
                    .draw_rect(rect(x - 1., y + 1., 20., 20.), fade(0xffe0a1ff));
            }
            self.canvas.draw_rect(
                rect(x, y + 2., 18., 18.),
                fade(if selected { 0x535360ff } else { 0x393e4eff }),
            );
            let Some(entry) = page.entry(slot) else {
                continue;
            };
            match entry {
                Entry::Action(action) => {
                    let color = fade(if action.enabled {
                        0xffffffff
                    } else {
                        0x737686c0
                    });
                    self.tile(
                        usize::from(action.item),
                        16.,
                        rect(x + 1., y + 3., 16., 16.),
                        color,
                    );
                }
                Entry::Close => {
                    for i in [0., 1., 2., 3., 4., 5., 6.] {
                        for offset in [i, 6. - i] {
                            self.canvas.draw_rect(
                                rect(x + 5. + offset, y + 6. + i, 2., 2.),
                                fade(0xece7ddff),
                            );
                        }
                    }
                }
            }
            if entry.enabled() {
                self.number(slot as u16 + 1, x + 17., y + 12., fade(0xfff0d7ff));
            }
        }
        let selected = open.selected.and_then(|slot| page.entry(slot));
        let label = match &selected {
            Some(Entry::Action(action)) => action.label.text(),
            Some(Entry::Close) => "Close",
            None => "Select a spectator action",
        };
        self.label(label, WIDTH / 2., -13., fade(0xffffffff));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(id: i64, enabled: bool) -> SpectatorAction {
        SpectatorAction {
            id,
            item: 1,
            enabled,
            label: Label::default(),
        }
    }

    #[test]
    fn number_opens_then_selects_and_activates_only_an_enabled_slot() {
        let mut page = SpectatorPage::default();
        page.slots[1] = Some(action(27, false));
        page.slots[3] = Some(action(91, true));
        let mut menu = SpectatorMenu::default();
        assert_eq!(menu.select(page, 3), None);
        assert!(menu.active());
        assert_eq!(menu.select(page, 1), None);
        assert_eq!(menu.activate(page), None);
        assert_eq!(menu.select(page, 3), None);
        assert_eq!(menu.select(page, 3), Some(91));
        assert_eq!(menu.select(page, CLOSE_SLOT), None);
        assert_eq!(menu.activate(page), None);
        assert!(!menu.active());
    }

    #[test]
    fn wheel_skips_disabled_and_empty_slots_and_never_activates() {
        let mut page = SpectatorPage::default();
        page.slots[0] = Some(action(27, false));
        page.slots[2] = Some(action(91, true));
        let mut menu = SpectatorMenu::default();
        menu.scroll(page, 1);
        assert!(!menu.active());
        menu.activate(page);
        menu.scroll(page, 1);
        assert_eq!(menu.activate(page), Some(91));
        menu.scroll(page, 1);
        assert!(menu.active());
        menu.scroll(page, 1);
        assert_eq!(menu.activate(page), None);
        assert!(!menu.active());
    }

    #[test]
    fn page_replacement_cannot_confirm_a_different_action_at_the_same_slot() {
        let mut before = SpectatorPage::default();
        before.slots[2] = Some(action(12, true));
        let mut after = before;
        after.slots[2] = Some(action(91, true));
        let mut menu = SpectatorMenu::default();
        menu.select(before, 2);
        menu.select(before, 2);
        menu.page_changed(before, after);
        assert_eq!(menu.activate(after), None);
        assert_eq!(menu.select(after, 2), None);
        assert_eq!(menu.activate(after), Some(91));
    }

    #[test]
    fn fading_keeps_pointer_hit_testing_aligned_and_expiration_clears_the_menu() {
        let page = SpectatorPage::default();
        let layout = Layout::new(Vector2::new(320., 240.), &Default::default()).unwrap();
        let mut menu = SpectatorMenu::default();
        menu.activate(page);
        assert_eq!(menu.hit(&layout, Vector2::new(80., 224.)), Some(0));
        assert!(!menu.tick(3.));
        assert!(menu.tick(1.));
        assert_eq!(menu.hit(&layout, Vector2::new(80., 224.)), None);
        assert_eq!(menu.hit(&layout, Vector2::new(80., 235.)), Some(0));
        assert!(menu.tick(1.));
        assert!(!menu.active());
        assert_eq!(menu.hit(&layout, Vector2::new(80., 235.)), None);
    }
}
