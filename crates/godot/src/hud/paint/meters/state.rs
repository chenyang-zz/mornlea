use crate::hud::model::{Survival, field, key_text};
use godot::prelude::*;

const MAX_HEALTH: u8 = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::hud) enum HeartKind {
    Normal,
    Poisoned,
    Withered,
    Frozen,
    Absorption,
    Mount,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Mount {
    pub(super) health: u8,
    pub(super) max_health: u8,
}

impl Mount {
    pub(super) fn hearts(self) -> u8 {
        self.max_health / 2
    }

    fn parse(value: &VarDictionary) -> Option<Self> {
        let health: u8 = field(value, "health")?;
        let max_health: u8 = field(value, "max_health")?;
        (value.len() == 2 && (2..=MAX_HEALTH).contains(&max_health) && health <= max_health)
            .then_some(Self { health, max_health })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::hud) struct Vitals {
    pub(in crate::hud) max_air: u16,
    pub(in crate::hud) max_health: u8,
    pub(super) absorption: u8,
    pub(in crate::hud) heart: HeartKind,
    pub(super) hardcore: bool,
    pub(super) regeneration: bool,
    pub(super) hunger_effect: bool,
    pub(super) mount: Option<Mount>,
    damage_cooldown: bool,
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            max_air: 300,
            max_health: 20,
            absorption: 0,
            heart: HeartKind::Normal,
            hardcore: false,
            regeneration: false,
            hunger_effect: false,
            mount: None,
            damage_cooldown: true,
        }
    }
}

impl Vitals {
    pub(in crate::hud) fn set_frozen(&mut self, frozen: bool) {
        self.heart = if frozen {
            HeartKind::Frozen
        } else {
            HeartKind::Normal
        };
    }

    #[cfg(test)]
    pub(in crate::hud) fn is_frozen(&self) -> bool {
        self.heart == HeartKind::Frozen
    }

    pub(in crate::hud) fn parse(value: &VarDictionary) -> Option<Self> {
        if value.len() > 11 {
            return None;
        }
        let mut vitals = Self::default();
        let (mut poisoned, mut withered, mut frozen) = (false, false, false);
        for (key, value) in value.iter_shared() {
            match key_text(key)?.as_str() {
                "max_health" => vitals.max_health = value.try_to().ok()?,
                "max_air" => vitals.max_air = value.try_to().ok()?,
                "absorption" => vitals.absorption = value.try_to().ok()?,
                "poisoned" => poisoned = value.try_to().ok()?,
                "withered" => withered = value.try_to().ok()?,
                "frozen" => frozen = value.try_to().ok()?,
                "hardcore" => vitals.hardcore = value.try_to().ok()?,
                "regeneration" => vitals.regeneration = value.try_to().ok()?,
                "hunger_effect" => vitals.hunger_effect = value.try_to().ok()?,
                "mount" => vitals.mount = Some(Mount::parse(&value.try_to().ok()?)?),
                "damage_cooldown" => vitals.damage_cooldown = value.try_to().ok()?,
                _ => return None,
            }
        }
        vitals.heart = match (poisoned, withered, frozen) {
            (true, _, _) => HeartKind::Poisoned,
            (_, true, _) => HeartKind::Withered,
            (_, _, true) => HeartKind::Frozen,
            _ => HeartKind::Normal,
        };
        (vitals.max_air > 0
            && (1..=MAX_HEALTH).contains(&vitals.max_health)
            && vitals.absorption <= MAX_HEALTH)
            .then_some(vitals)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bubble {
    Full,
    Burst,
    Empty,
}

pub(super) struct Bubbles {
    full: i32,
    burst: Option<i32>,
    empty: i32,
}

impl Bubbles {
    pub(super) fn new(air: u16, max_air: u16, underwater: bool) -> Option<Self> {
        if !underwater && air >= max_air {
            return None;
        }
        let air = i32::from(air.min(max_air));
        let max_air = i32::from(max_air);
        let count = |offset: i32| -((-(air + offset) * 10).div_euclid(max_air));
        let full = count(-2);
        let popping = count(0);
        let delay = i32::from(air > 0 && underwater);
        Some(Self {
            full,
            burst: (underwater && full != popping && popping > 0).then_some(popping),
            empty: 10 - count(delay),
        })
    }

    pub(super) fn at(&self, slot: i32) -> Option<Bubble> {
        if slot <= self.full {
            Some(Bubble::Full)
        } else if Some(slot) == self.burst {
            Some(Bubble::Burst)
        } else if slot > 10 - self.empty {
            Some(Bubble::Empty)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::hud) struct BubblePop {
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Default)]
struct Motion {
    hearts: bool,
    food_period: Option<u32>,
    air: bool,
    regeneration_health: Option<u8>,
}

impl Motion {
    fn new(s: Survival, v: Vitals, underwater: bool) -> Self {
        Self {
            hearts: s.health.saturating_add(v.absorption) <= 4,
            food_period: (v.mount.is_none() && s.saturation_zero)
                .then_some(u32::from(s.hunger) * 3 + 1),
            air: underwater && s.oxygen == 0,
            regeneration_health: v.regeneration.then_some(v.max_health.max(s.health)),
        }
    }
}

#[derive(Clone, Copy)]
struct Flash {
    previous: u8,
    blink_ticks: u8,
    hold_ticks: u8,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Frame {
    pub(super) previous_health: Option<u8>,
    pub(super) hearts: Option<u32>,
    pub(super) food: Option<u32>,
    pub(super) air: Option<u32>,
    pub(super) raised_heart: Option<u8>,
}

#[derive(Default)]
pub(in crate::hud) struct Pulse {
    tick: u32,
    fractional_tick: f64,
    flash: Option<Flash>,
    motion: Motion,
    popped_bubble: Option<i32>,
}

impl Pulse {
    pub(in crate::hud) fn transition(
        &mut self,
        old: Option<Survival>,
        new: Option<Survival>,
        vitals: Vitals,
        underwater: bool,
    ) -> Option<BubblePop> {
        let Some(now) = new else {
            *self = Self::default();
            return None;
        };
        self.motion = Motion::new(now, vitals, underwater);
        if old.is_none() {
            self.flash = None;
        }
        if let Some(old) = old
            && old.health != now.health
            && vitals.damage_cooldown
        {
            self.flash = Some(Flash {
                previous: self.flash.map_or(old.health, |flash| flash.previous),
                blink_ticks: if now.health < old.health { 20 } else { 10 },
                hold_ticks: 20,
            });
        }
        if !underwater {
            self.popped_bubble = None;
            return None;
        }
        let bubbles = Bubbles::new(now.oxygen, vitals.max_air, underwater)?;
        let index = bubbles.burst?;
        if self.popped_bubble == Some(index) {
            return None;
        }
        self.popped_bubble = Some(index);
        Some(BubblePop {
            volume: 0.5 + 0.1 * (bubbles.empty - 2).max(0) as f32,
            pitch: 1. + 0.1 * (bubbles.empty - 4).max(0) as f32,
        })
    }

    pub(in crate::hud) fn active(&self) -> bool {
        let motion = &self.motion;
        self.flash.is_some()
            || motion.hearts
            || motion.food_period.is_some()
            || motion.air
            || motion.regeneration_health.is_some()
    }

    pub(in crate::hud) fn tick(&mut self, seconds: f32) -> bool {
        if !self.active() || !seconds.is_finite() || seconds <= 0. {
            return false;
        }
        let time = self.fractional_tick + f64::from(seconds) * 20.;
        let elapsed = time.floor() as u32;
        self.fractional_tick = time.fract();
        if elapsed == 0 {
            return false;
        }

        let before = self.frame();
        self.tick = self.tick.wrapping_add(elapsed);
        if let Some(mut flash) = self.flash {
            let elapsed = elapsed.min(20) as u8;
            flash.hold_ticks = flash.hold_ticks.saturating_sub(elapsed);
            flash.blink_ticks = flash.blink_ticks.saturating_sub(elapsed);
            self.flash = (flash.hold_ticks != 0).then_some(flash);
        }
        before != self.frame()
    }

    pub(super) fn frame(&self) -> Frame {
        let tick = self.tick;
        let motion = &self.motion;
        Frame {
            previous_health: self
                .flash
                .filter(|flash| flash.blink_ticks / 3 % 2 == 1)
                .map(|flash| flash.previous),
            hearts: motion.hearts.then_some(tick),
            food: motion
                .food_period
                .filter(|&period| tick.is_multiple_of(period))
                .map(|_| tick),
            air: (motion.air && tick.is_multiple_of(2)).then_some(tick),
            raised_heart: motion.regeneration_health.and_then(|health| {
                let i = (tick % (u32::from(health) + 5)) as u8;
                (i < health.div_ceil(2)).then_some(i)
            }),
        }
    }
}
