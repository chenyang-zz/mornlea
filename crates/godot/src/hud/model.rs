use super::paint::{
    context::{Context, Mode, SpectatorMenu},
    meters::{BubblePop, Pulse, Vitals},
};
use domain::items::{HOTBAR_SLOTS, ItemStack};
use godot::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Survival {
    pub health: u8,
    pub hunger: u8,
    pub oxygen: u16,
    pub armor: u8,
    pub saturation_zero: bool,
}

const LABEL_BYTES: usize = 32;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Label {
    bytes: [u8; LABEL_BYTES],
    len: usize,
}

impl Label {
    pub(crate) fn from_str(value: &str) -> Option<Self> {
        if !(1..=LABEL_BYTES).contains(&value.len()) || value.chars().any(char::is_control) {
            return None;
        }
        let len = value.len();
        let mut bytes = [0; LABEL_BYTES];
        bytes[..len].copy_from_slice(value.as_bytes());
        Some(Self { bytes, len })
    }

    pub(crate) fn from_truncated(value: &str) -> Option<Self> {
        if value.is_empty() || value.chars().any(char::is_control) {
            return None;
        }
        let mut end = value.len().min(LABEL_BYTES);
        while end > 0 && !value.is_char_boundary(end) {
            end -= 1;
        }
        (end > 0).then(|| {
            let mut bytes = [0; LABEL_BYTES];
            bytes[..end].copy_from_slice(&value.as_bytes()[..end]);
            Self { bytes, len: end }
        })
    }

    pub(super) fn parse(value: GString) -> Option<Self> {
        Self::from_str(&value.to_string())
    }

    pub(super) fn text(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).expect("validated HUD label")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Hotbar {
    pub selected: usize,
    pub selected_name: Option<Label>,
    pub slots: [ItemStack; HOTBAR_SLOTS],
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Indicator {
    #[default]
    Crosshair,
    Bar,
    Off,
}

#[derive(Default, Clone, PartialEq)]
pub(super) struct Extras {
    pub offhand: Option<ItemStack>,
    pub left_handed: bool,
    pub experience: Option<(u16, f32)>,
    pub attack: Option<f32>,
    pub indicator: Indicator,
    pub attack_delay: f32,
    pub living_target: bool,
    pub recent_experience: bool,
    pub third_person: bool,
    pub hide_hud: bool,
    pub gui_scale: u8,
    pub force_unicode: bool,
    pub underwater: bool,
}

#[derive(Default, Clone, PartialEq)]
pub(super) struct Hud {
    pub survival: Option<Survival>,
    pub inventory: Option<Hotbar>,
    pub extras: Extras,
    pub vitals: Vitals,
    pub context: Context,
}

pub(super) fn field<T: godot::meta::FromGodot>(
    dictionary: &VarDictionary,
    name: &str,
) -> Option<T> {
    dictionary.get(name)?.try_to::<T>().ok()
}

fn stack(value: &VarDictionary) -> Option<ItemStack> {
    ItemStack::try_new(
        field(value, "item")?,
        field(value, "count")?,
        field(value, "durability")?,
    )
    .ok()
}

fn survival(value: &VarDictionary) -> Option<Survival> {
    let state = Survival {
        health: field(value, "health")?,
        hunger: field(value, "hunger")?,
        oxygen: field(value, "oxygen")?,
        armor: field(value, "armor_points")?,
        saturation_zero: field(value, "saturation_zero")?,
    };
    (state.hunger <= 20 && state.armor <= 20).then_some(state)
}

fn inventory(value: &VarDictionary) -> Option<Hotbar> {
    let selected: u8 = field(value, "selected")?;
    let stacks: VarArray = field(value, "hotbar")?;
    if selected as usize >= HOTBAR_SLOTS || stacks.len() != HOTBAR_SLOTS {
        return None;
    }
    let mut slots = [ItemStack::EMPTY; HOTBAR_SLOTS];
    for (item, slot) in stacks.iter_shared().zip(&mut slots) {
        *slot = stack(&item.try_to::<VarDictionary>().ok()?)?;
    }
    Some(Hotbar {
        selected: selected as usize,
        selected_name: if value.contains_key("selected_name") {
            Some(Label::parse(field(value, "selected_name")?)?)
        } else {
            None
        },
        slots,
    })
}

pub(super) fn ratio(value: &VarDictionary, name: &str) -> Option<f32> {
    let n: f64 = field(value, name)?;
    (0.0..=1.0).contains(&n).then_some(n as f32)
}

// Dot assignment in GDScript inserts StringName keys, including on an
// otherwise string-keyed view. Do not coerce arbitrary Variant keys.
pub(super) fn key_text(key: Variant) -> Option<String> {
    match key.get_type() {
        VariantType::STRING | VariantType::STRING_NAME => {
            let text = key.stringify();
            (text.len() <= 48).then(|| text.to_string())
        }
        _ => None,
    }
}

fn extras(value: &VarDictionary) -> Option<Extras> {
    if value.len() > 13 {
        return None;
    }
    let mut next = Extras::default();
    for (key, entry) in value.iter_shared() {
        let name = key_text(key)?;
        match name.as_str() {
            "offhand" => next.offhand = Some(stack(&entry.try_to::<VarDictionary>().ok()?)?),
            "left_handed" => next.left_handed = entry.try_to().ok()?,
            "underwater" => next.underwater = entry.try_to().ok()?,
            "experience" => {
                let xp: VarDictionary = entry.try_to().ok()?;
                next.experience = Some((field(&xp, "level")?, ratio(&xp, "progress")?));
            }
            "attack" => {
                let n: f64 = entry.try_to().ok()?;
                if !(0.0..=1.0).contains(&n) {
                    return None;
                }
                next.attack = Some(n as f32);
            }
            "indicator" => {
                next.indicator = match entry.try_to::<GString>().ok()?.to_string().as_str() {
                    "crosshair" => Indicator::Crosshair,
                    "hotbar" => Indicator::Bar,
                    "off" => Indicator::Off,
                    _ => return None,
                }
            }
            "attack_delay" => {
                let delay: f64 = entry.try_to().ok()?;
                if !(0.0..=f64::from(f32::MAX)).contains(&delay) {
                    return None;
                }
                next.attack_delay = delay as f32;
            }
            "living_target" => next.living_target = entry.try_to().ok()?,
            "recent_experience" => next.recent_experience = entry.try_to().ok()?,
            "third_person" => next.third_person = entry.try_to().ok()?,
            "hide_hud" => next.hide_hud = entry.try_to().ok()?,
            "gui_scale" => next.gui_scale = entry.try_to().ok()?,
            "force_unicode" => next.force_unicode = entry.try_to().ok()?,
            _ => return None,
        }
    }
    Some(next)
}

impl Hud {
    pub fn updated(mut self, patch: &VarDictionary) -> Option<Self> {
        if patch.len() > 5 {
            return None;
        }
        for (key, value) in patch.iter_shared() {
            let group = value.try_to::<VarDictionary>().ok()?;
            match key_text(key)?.as_str() {
                "inventory" => {
                    self.inventory = if group.is_empty() {
                        None
                    } else {
                        Some(inventory(&group)?)
                    };
                }
                "survival" => {
                    self.survival = if group.is_empty() {
                        None
                    } else {
                        Some(survival(&group)?)
                    };
                }
                "extras" => self.extras = extras(&group)?,
                "vitals" => self.vitals = Vitals::parse(&group)?,
                "context" => self.context = Context::parse(&group)?,
                _ => return None,
            }
        }
        if let Some(s) = self.survival
            && (s.health > self.vitals.max_health || s.oxygen > self.vitals.max_air)
        {
            return None;
        }
        Some(self)
    }
}

#[derive(Default)]
pub(super) struct Effects {
    pub pop: [f32; HOTBAR_SLOTS + 1],
    pub name_left: f32,
    pub pulse: Pulse,
    pub menu: SpectatorMenu,
    pub cooldowns: domain::ItemCooldowns,
    cooldown_partial_tick: f32,
}

impl Effects {
    pub fn apply_cooldown(&mut self, cooldown: &domain::ItemCooldown) {
        let _ = self
            .cooldowns
            .add(cooldown.group().clone(), cooldown.duration_ticks());
        if self.cooldowns.is_empty() {
            self.cooldown_partial_tick = 0.0;
        }
    }

    pub fn cooldown_percent(&self, stack: &ItemStack) -> f32 {
        self.cooldowns
            .percent_for_stack(stack, self.cooldown_partial_tick)
    }

    pub fn transition(&mut self, old: &Hud, new: &Hud) -> Option<BubblePop> {
        if new.context.mode != Mode::Spectator {
            self.menu = SpectatorMenu::default();
        } else {
            self.menu
                .page_changed(old.context.spectator, new.context.spectator);
        }
        fn held(v: &Hud) -> &ItemStack {
            v.inventory
                .as_ref()
                .map_or(&ItemStack::EMPTY, |bar| &bar.slots[bar.selected])
        }
        let name = |v: &Hud| v.inventory.as_ref().and_then(|bar| bar.selected_name);
        if held(old).item() != held(new).item() || name(old) != name(new) {
            self.name_left = if *held(new) == ItemStack::EMPTY {
                0.
            } else {
                2.
            };
        }
        if new.context.mode == Mode::Spectator {
            self.name_left = 0.;
        }
        if let (Some(a), Some(b)) = (&old.inventory, &new.inventory) {
            for (i, (a, b)) in a.slots.iter().zip(&b.slots).enumerate() {
                self.update_slot(i, a, b);
            }
            self.update_slot(
                HOTBAR_SLOTS,
                old.extras.offhand.as_ref().unwrap_or(&ItemStack::EMPTY),
                new.extras.offhand.as_ref().unwrap_or(&ItemStack::EMPTY),
            );
        } else {
            self.pop.fill(0.);
        }
        let visible = |v: &Hud| {
            if v.context.mode == Mode::Survival && !v.extras.hide_hud {
                v.survival
            } else {
                None
            }
        };
        self.pulse.transition(
            visible(old),
            visible(new),
            new.vitals,
            new.extras.underwater,
        )
    }

    fn update_slot(&mut self, index: usize, old: &ItemStack, new: &ItemStack) {
        if *new == ItemStack::EMPTY {
            self.pop[index] = 0.;
        } else if new.count() > old.count() {
            self.pop[index] = 0.25;
        } else if old.item() != new.item() {
            self.pop[index] = 0.;
        }
    }

    pub fn active(&self) -> bool {
        self.name_left > 0.
            || self.pulse.active()
            || self.menu.active()
            || !self.cooldowns.is_empty()
            || self.pop.iter().any(|t| *t > 0.)
    }

    pub fn caption_alpha(&self) -> f32 {
        ((self.name_left * 20.).round() * 25.6).floor().min(255.) / 255.
    }

    pub fn tick(&mut self, seconds: f32) -> bool {
        if !seconds.is_finite() || seconds <= 0. {
            return false;
        }
        let alpha = self.caption_alpha();
        let pop = self.pop.iter().any(|t| *t > 0.);
        for timer in self.pop.iter_mut().chain([&mut self.name_left]) {
            *timer = (*timer - seconds).max(0.);
        }
        let mut cooldown_changed = false;
        if !self.cooldowns.is_empty() {
            cooldown_changed = true;
            self.cooldown_partial_tick += seconds * 20.0;
            while self.cooldown_partial_tick >= 1.0 {
                self.cooldown_partial_tick -= 1.0;
                self.cooldowns.tick();
                if self.cooldowns.is_empty() {
                    self.cooldown_partial_tick = 0.0;
                    break;
                }
            }
        }
        let changed = self.pulse.tick(seconds);
        let menu = self.menu.tick(seconds);
        pop || changed || menu || cooldown_changed || self.caption_alpha() != alpha
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_confirmed_change_starts_a_transient_effect() {
        let mut bar = Hotbar {
            selected: 0,
            selected_name: None,
            slots: [ItemStack::EMPTY; 9],
        };
        bar.slots[1] = ItemStack::try_new(1, 2, 0).unwrap();
        let initial = Hud {
            inventory: Some(bar.clone()),
            ..Hud::default()
        };
        let mut fx = Effects::default();
        let _ = fx.transition(&Hud::default(), &initial);
        assert!(!fx.active());
        bar.selected = 1;
        let selected = Hud {
            inventory: Some(bar.clone()),
            ..initial.clone()
        };
        let _ = fx.transition(&initial, &selected);
        assert_eq!(fx.pop, [0.; 10]);
        assert!(fx.active());
        assert!(!fx.tick(1.));
        let _ = fx.transition(&selected, &selected);
        assert_eq!(fx.name_left, 1.);
        bar.slots[1] = ItemStack::try_new(1, 3, 0).unwrap();
        let more = Hud {
            inventory: Some(bar),
            ..initial
        };
        let _ = fx.transition(&selected, &more);
        assert_eq!(fx.pop[1], 0.25);
        fx.tick(1.);
        assert!(!fx.active());
        let _ = fx.transition(&more, &Hud::default());
        assert!(!fx.active());
    }

    #[test]
    fn matching_items_do_not_restart_the_ten_tick_fade_or_pop_on_replacement() {
        let stone = ItemStack::try_new(1, 1, 0).unwrap();
        let mut bar = Hotbar {
            selected: 0,
            selected_name: None,
            slots: std::array::from_fn(|_| stone.clone()),
        };
        let old = Hud {
            inventory: Some(bar.clone()),
            ..Hud::default()
        };
        let mut fx = Effects::default();
        fx.transition(&Hud::default(), &old);
        fx.tick(1.75);
        assert_eq!(fx.caption_alpha(), 128. / 255.);
        bar.selected = 1;
        let same = Hud {
            inventory: Some(bar.clone()),
            ..old.clone()
        };
        fx.transition(&old, &same);
        assert_eq!(fx.caption_alpha(), 128. / 255.);
        bar.slots[1] = ItemStack::try_new(3, 1, 0).unwrap();
        fx.transition(
            &same,
            &Hud {
                inventory: Some(bar),
                ..old
            },
        );
        assert_eq!(fx.caption_alpha(), 1.);
        assert_eq!(fx.pop[1], 0.);
    }

    #[test]
    fn non_finite_or_non_positive_tick_does_not_corrupt_effects() {
        let mut fx = Effects {
            name_left: 1.5,
            ..Default::default()
        };
        fx.pop[0] = 0.2;
        for delta in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.5] {
            assert!(!fx.tick(delta));
            assert_eq!(fx.name_left, 1.5);
            assert_eq!(fx.pop[0], 0.2);
        }
    }

    #[test]
    fn label_truncates_on_utf8_boundary_and_effects_tick_cooldowns() {
        assert_eq!(Label::from_truncated(""), None);
        assert_eq!(Label::from_truncated("a\nb"), None);
        let truncated = Label::from_truncated(&"界".repeat(12)).unwrap();
        assert_eq!(truncated.text().len(), 30);
        let stack = ItemStack::try_new(1, 1, 0).unwrap();
        let group = domain::CooldownGroup::try_item(1).unwrap();
        let mut fx = Effects::default();
        fx.apply_cooldown(&domain::ItemCooldown::try_new(group, 4).unwrap());
        assert!(fx.active());
        assert_eq!(fx.cooldown_percent(&stack), 1.0);
        assert!(fx.tick(0.1));
        assert!((fx.cooldown_percent(&stack) - 0.5).abs() < 1e-5);
        assert!(fx.tick(0.1));
        assert_eq!(fx.cooldown_percent(&stack), 0.0);
        assert!(!fx.active());
    }
}
