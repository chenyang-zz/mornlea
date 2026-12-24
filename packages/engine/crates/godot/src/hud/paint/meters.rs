mod state;

use super::{Painter, WIDTH, atlas, rect};
use crate::hud::model::Survival;
use godot::prelude::*;
use state::{Bubble, Bubbles, Frame, HeartKind, Mount};

pub(in crate::hud) use state::{BubblePop, Pulse, Vitals};

const BASE: f32 = -17.;
const ROW: f32 = 10.;
const PITCH: f32 = 8.;
const RIGHT: f32 = WIDTH - 9.;

struct HeartRows {
    normal: u8,
    total: u8,
    spacing: f32,
}

impl HeartRows {
    fn new(max_health: u8, absorption: u8) -> Self {
        let normal = max_health.div_ceil(2);
        let total = normal + absorption.div_ceil(2);
        let rows = total.div_ceil(10);
        Self {
            normal,
            total,
            spacing: (12. - f32::from(rows)).max(3.),
        }
    }

    fn y(&self, slot: u8) -> f32 {
        BASE - f32::from(slot / 10) * self.spacing
    }

    fn armor_y(&self) -> f32 {
        self.y(self.total - 1) - ROW
    }
}

fn filled(halves: u8, slot: u8) -> usize {
    usize::from(halves.saturating_sub(slot * 2).min(2))
}

// GUI jitter consumes one shared Java Random sequence in drawing order.
// A local seed keeps repeated redraws of the same visual tick identical.
struct Jitter(u64);

impl Jitter {
    const A: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;

    fn for_frame(frame: Frame) -> Self {
        let tick = frame
            .hearts
            .or(frame.food)
            .or(frame.air)
            .unwrap_or_default();
        let seed = i64::from((tick as i32).wrapping_mul(312_871));
        Self((seed as u64 ^ Self::A) & Self::MASK)
    }

    fn bits(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(Self::A).wrapping_add(11) & Self::MASK;
        (self.0 >> 17) as u32
    }

    fn binary(&mut self) -> f32 {
        (self.bits() >> 30) as f32
    }

    fn food(&mut self) -> f32 {
        loop {
            let value = self.bits();
            if value < 2_147_483_646 {
                return (value % 3) as f32 - 1.;
            }
        }
    }
}

fn heart_tile(kind: HeartKind, hardcore: bool, flash: bool) -> usize {
    let index = match kind {
        HeartKind::Normal => 0,
        HeartKind::Poisoned => 1,
        HeartKind::Withered => 2,
        HeartKind::Frozen => 3,
        HeartKind::Absorption => 4,
        HeartKind::Mount => 5,
    };
    match (hardcore, flash) {
        (true, true) => atlas::HARDCORE_HEART_FLASH + index * 3,
        (true, false) => atlas::HARDCORE_HEARTS + index * 3,
        (false, true) => atlas::HEART_FLASH + index * 3,
        (false, false) if index == 0 => atlas::HEART,
        (false, false) => atlas::HEART_VARIANTS + (index - 1) * 3,
    }
}

impl Painter<'_> {
    pub(super) fn meters(&mut self, s: Survival, fx: &Pulse, underwater: bool, v: Vitals) {
        let frame = fx.frame();
        let max_health = v
            .max_health
            .max(s.health)
            .max(frame.previous_health.unwrap_or(0));
        let rows = HeartRows::new(max_health, v.absorption);
        if s.armor > 0 {
            let y = rows.armor_y();
            for i in 0u8..10 {
                self.meter(atlas::ARMOR + filled(s.armor, i), f32::from(i) * PITCH, y);
            }
        }
        let mut jitter = Jitter::for_frame(frame);
        self.player_hearts(s, v, frame, &rows, &mut jitter);
        if let Some(mount) = v.mount {
            self.mount_hearts(mount);
        } else {
            let food = if v.hunger_effect {
                atlas::HUNGER_FOOD
            } else {
                atlas::FOOD
            };
            for i in 0u8..10 {
                let dy = frame.food.map_or(0., |_| jitter.food());
                self.meter(
                    food + filled(s.hunger, i),
                    RIGHT - f32::from(i) * PITCH,
                    BASE + dy,
                );
            }
        }
        if let Some(bubbles) = Bubbles::new(s.oxygen, v.max_air, underwater) {
            self.air_bubbles(bubbles, frame.air, v.mount, &mut jitter);
        }
    }

    fn player_hearts(
        &mut self,
        s: Survival,
        v: Vitals,
        frame: Frame,
        rows: &HeartRows,
        jitter: &mut Jitter,
    ) {
        let normal = heart_tile(v.heart, v.hardcore, false);
        let flashed = heart_tile(v.heart, v.hardcore, frame.previous_health.is_some());
        let absorbing = if v.heart == HeartKind::Withered {
            normal
        } else {
            heart_tile(HeartKind::Absorption, v.hardcore, false)
        };
        for i in (0..rows.total).rev() {
            let x = f32::from(i % 10) * PITCH;
            let mut y = rows.y(i) + frame.hearts.map_or(0., |_| jitter.binary());
            if frame.raised_heart == Some(i) {
                y -= 2.;
            }
            if i >= rows.normal {
                self.meter(absorbing + filled(v.absorption, i - rows.normal), x, y);
                continue;
            }
            let current = filled(s.health, i);
            let previous = frame.previous_health.map_or(0, |hp| filled(hp, i));
            self.meter(flashed + current.max(previous), x, y);
            if current == 1 && previous == 2 {
                // Leave the lost right half visible through the blink.
                self.meter_front_half(normal + current, x, y);
            }
        }
    }

    fn mount_hearts(&mut self, mount: Mount) {
        let heart = heart_tile(HeartKind::Mount, false, false);
        for i in 0..mount.hearts() {
            let x = RIGHT - f32::from(i % 10) * PITCH;
            let y = BASE - f32::from(i / 10) * ROW;
            self.meter(heart + filled(mount.health, i), x, y);
        }
    }

    fn air_bubbles(
        &mut self,
        bubbles: Bubbles,
        wobble: Option<u32>,
        mount: Option<Mount>,
        jitter: &mut Jitter,
    ) {
        let mount_rows = mount.map_or(0, |mount| mount.hearts().div_ceil(10));
        let y = BASE - f32::from(mount_rows.max(1)) * ROW;
        for i in 0u8..10 {
            let (tile, dy) = match bubbles.at(i32::from(i) + 1) {
                Some(Bubble::Full) => (2, 0.),
                Some(Bubble::Burst) => (1, 0.),
                Some(Bubble::Empty) => (0, wobble.map_or(0., |_| jitter.binary())),
                None => continue,
            };
            self.meter(atlas::AIR + tile, RIGHT - f32::from(i) * PITCH, y + dy);
        }
    }

    fn meter(&mut self, tile: usize, x: f32, y: f32) {
        self.tile(tile, 9., rect(x, y, 9., 9.), Color::WHITE);
    }

    fn meter_front_half(&mut self, tile: usize, x: f32, y: f32) {
        if let Some(texture) = self.sprites.tiles.get(&tile) {
            let size = texture.get_size();
            self.canvas.draw_texture_rect_region(
                texture,
                rect(x, y, 5., 9.),
                rect(0., 0., size.x * (5. / 9.), size.y),
            );
            return;
        }
        self.canvas.draw_texture_rect_region(
            self.sheet,
            rect(x, y, 5., 9.),
            rect(0., tile as f32 * 16., 5., 9.),
        );
    }
}

#[cfg(test)]
mod tests;
