use domain::BlockPos;
use domain::items::{
    ITEM_BOW, ITEM_BROKEN_BOW, ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SWORD, ITEM_NONE,
    ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
};

pub(crate) const MELEE_REACH: f32 = 3.0;
const BASE_ATTACK_SPEED: f64 = 4.0;
const MAX_TICKER: u32 = 32;
const SCALE_STEPS: f32 = 32.0;

pub(crate) fn item_attack_speed(item: u16) -> f64 {
    match item {
        ITEM_WOODEN_SWORD | ITEM_STONE_SWORD | ITEM_IRON_SWORD => 1.6,
        ITEM_STONE_PICKAXE | ITEM_IRON_PICKAXE => 1.2,
        ITEM_STONE_HOE => 2.0,
        ITEM_IRON_HOE => 3.0,
        _ => BASE_ATTACK_SPEED,
    }
}

pub(crate) fn attack_delay_ticks(item: u16) -> f32 {
    (1.0 / item_attack_speed(item) * 20.0) as f32
}

pub(crate) fn is_melee_item(item: u16) -> bool {
    !matches!(item, ITEM_BOW | ITEM_BROKEN_BOW)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AttackCooldownTracker {
    ticker: u32,
    fractional_ticks: f64,
    held_item: u16,
    last_swing_counter: Option<u64>,
}

impl Default for AttackCooldownTracker {
    fn default() -> Self {
        Self {
            ticker: MAX_TICKER,
            fractional_ticks: 0.0,
            held_item: ITEM_NONE,
            last_swing_counter: None,
        }
    }
}

impl AttackCooldownTracker {
    pub(crate) fn observe_held(&mut self, item: u16) {
        if item != self.held_item {
            self.held_item = item;
            self.ticker = 0;
            self.fractional_ticks = 0.0;
        }
    }

    pub(crate) fn observe_swing(&mut self, swing_counter: u64) {
        match self.last_swing_counter {
            None => self.last_swing_counter = Some(swing_counter),
            Some(prev) if prev != swing_counter => {
                self.last_swing_counter = Some(swing_counter);
                self.ticker = 0;
                self.fractional_ticks = 0.0;
            }
            Some(_) => {}
        }
    }

    pub(crate) fn step(&mut self, delta_seconds: f32) {
        if !delta_seconds.is_finite() || delta_seconds <= 0.0 {
            return;
        }
        let dt = delta_seconds.min(0.1);
        if self.ticker >= MAX_TICKER {
            self.fractional_ticks = 0.0;
            return;
        }
        let total = self.fractional_ticks + f64::from(dt) * 20.0;
        let whole = total.floor() as u32;
        self.ticker = self.ticker.saturating_add(whole).min(MAX_TICKER);
        self.fractional_ticks = if self.ticker >= MAX_TICKER {
            0.0
        } else {
            total.fract()
        };
    }

    pub(crate) fn snapshot(&self) -> (Option<f32>, f32) {
        if !is_melee_item(self.held_item) {
            return (None, 0.0);
        }
        let delay = attack_delay_ticks(self.held_item);
        let progress = (self.ticker as f32 + self.fractional_ticks as f32) / delay;
        // Quantize recharging frames to 1/32 steps and keep full charge at exact 1.0
        // so idle frames do not trigger HUD redraws.
        let scale = if progress >= 1.0 {
            1.0
        } else {
            ((progress.max(0.0) * SCALE_STEPS).floor() / SCALE_STEPS)
                .min((SCALE_STEPS - 1.0) / SCALE_STEPS)
        };
        (Some(scale), delay)
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Unit look vector matching server and engine raycast yaw/pitch sign conventions.
pub(crate) fn look_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    let cos_pitch = f64::from(pitch).cos() as f32;
    [
        -(f64::from(yaw).sin() as f32) * cos_pitch,
        f64::from(pitch).sin() as f32,
        -(f64::from(yaw).cos() as f32) * cos_pitch,
    ]
}

/// Slab ray-AABB intersection matching server melee combat hitboxes.
pub(crate) fn ray_hits_aabb_within(
    origin: [f32; 3],
    dir: [f32; 3],
    foot_pos: [f32; 3],
    half_width: f32,
    height: f32,
    max_dist: f32,
) -> Option<f32> {
    if !half_width.is_finite()
        || !height.is_finite()
        || !max_dist.is_finite()
        || half_width < 0.0
        || height < 0.0
        || max_dist < 0.0
        || !origin.iter().all(|v| v.is_finite())
        || !dir.iter().all(|v| v.is_finite())
        || !foot_pos.iter().all(|v| v.is_finite())
        || dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2] < 1e-12
    {
        return None;
    }
    let min = [
        foot_pos[0] - half_width,
        foot_pos[1],
        foot_pos[2] - half_width,
    ];
    let max = [
        foot_pos[0] + half_width,
        foot_pos[1] + height,
        foot_pos[2] + half_width,
    ];
    let (mut near, mut far) = (-f32::MAX, f32::MAX);
    for axis in 0..3 {
        if dir[axis].abs() < 1e-6 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let mut entry = (min[axis] - origin[axis]) / dir[axis];
        let mut exit = (max[axis] - origin[axis]) / dir[axis];
        if entry > exit {
            std::mem::swap(&mut entry, &mut exit);
        }
        near = near.max(entry);
        far = far.min(exit);
        if near > far {
            return None;
        }
    }
    if far < 0.0 {
        return None;
    }
    near = near.max(0.0);
    (near <= max_dist).then_some(near)
}

pub(crate) fn clamp_melee_reach_for_block(
    eye: [f32; 3],
    dir: [f32; 3],
    block: BlockPos,
    max_dist: f32,
) -> f32 {
    let foot = [
        block.x() as f32 + 0.5,
        block.y() as f32,
        block.z() as f32 + 0.5,
    ];
    ray_hits_aabb_within(eye, dir, foot, 0.5, 1.0, max_dist).unwrap_or(max_dist)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use domain::items::ITEM_STONE;
    use domain::survival::MAX_AIR_SUPPLY;

    use super::*;
    use crate::hud::{HudModelHarness, LiveHudExtras, UnderwaterTracker, test_survival};

    #[test]
    fn attack_delay_and_recharge_curve_track_weapons_swings_bows_and_reset() {
        for (item, expected_delay) in [
            (ITEM_WOODEN_SWORD, 12.5),
            (ITEM_STONE_SWORD, 12.5),
            (ITEM_IRON_SWORD, 12.5),
            (ITEM_STONE_PICKAXE, (20.0_f64 / 1.2) as f32),
            (ITEM_IRON_PICKAXE, (20.0_f64 / 1.2) as f32),
            (ITEM_STONE_HOE, 10.0),
            (ITEM_IRON_HOE, (20.0_f64 / 3.0) as f32),
            (ITEM_NONE, 5.0),
            (ITEM_STONE, 5.0),
        ] {
            assert!(is_melee_item(item));
            assert!((attack_delay_ticks(item) - expected_delay).abs() < 1e-5);
        }
        assert!(!is_melee_item(ITEM_BOW));
        assert!(!is_melee_item(ITEM_BROKEN_BOW));

        let mut tracker = AttackCooldownTracker::default();
        assert_eq!(tracker.snapshot(), (Some(1.0), 5.0));

        tracker.observe_held(ITEM_IRON_SWORD);
        assert_eq!(tracker.snapshot(), (Some(0.0), 12.5));
        for dt in [0.1, 0.1, 0.1, 0.0125] {
            tracker.step(dt);
        }
        assert_eq!(tracker.snapshot(), (Some(0.5), 12.5));
        tracker.observe_held(ITEM_IRON_SWORD);
        assert_eq!(tracker.snapshot(), (Some(0.5), 12.5));
        tracker.step(f32::NAN);
        tracker.step(-0.5);
        assert_eq!(tracker.snapshot(), (Some(0.5), 12.5));
        for dt in [0.1, 0.1, 0.1, 0.0125] {
            tracker.step(dt);
        }
        assert_eq!(tracker.snapshot(), (Some(1.0), 12.5));

        tracker.observe_swing(4);
        assert_eq!(tracker.snapshot(), (Some(1.0), 12.5));
        tracker.observe_swing(5);
        assert_eq!(tracker.snapshot(), (Some(0.0), 12.5));
        tracker.step(1.0);
        // Delta clamps to 0.1s (2 ticks out of 12.5 -> 0.16 -> 5/32).
        assert_eq!(tracker.snapshot(), (Some(5.0 / 32.0), 12.5));
        tracker.observe_swing(5);
        assert_eq!(tracker.snapshot(), (Some(5.0 / 32.0), 12.5));

        tracker.observe_held(ITEM_BOW);
        assert_eq!(tracker.snapshot(), (None, 0.0));
        tracker.observe_held(ITEM_BROKEN_BOW);
        assert_eq!(tracker.snapshot(), (None, 0.0));

        tracker.reset();
        assert_eq!(tracker.snapshot(), (Some(1.0), 5.0));
        tracker.observe_swing(9);
        assert_eq!(tracker.snapshot(), (Some(1.0), 5.0));
    }

    #[test]
    fn ray_aabb_and_block_occlusion_match_melee_reach_and_direction() {
        let forward = look_direction(0.0, 0.0);
        assert!((forward[0]).abs() < 1e-6);
        assert!((forward[1]).abs() < 1e-6);
        assert!((forward[2] + 1.0).abs() < 1e-6);

        let left = look_direction(FRAC_PI_2, 0.0);
        assert!((left[0] + 1.0).abs() < 1e-6);
        assert!((left[2]).abs() < 1e-6);

        let eye = [0.5, 65.62, 0.5];
        let hit = ray_hits_aabb_within(eye, forward, [0.5, 64.0, -2.0], 0.3, 1.95, MELEE_REACH);
        assert!((hit.unwrap() - 2.2).abs() < 1e-5);
        assert!(
            ray_hits_aabb_within(eye, forward, [0.5, 64.0, -3.0], 0.3, 1.95, MELEE_REACH).is_none()
        );
        assert!(
            ray_hits_aabb_within(eye, forward, [0.5, 64.0, 2.5], 0.3, 1.95, MELEE_REACH).is_none()
        );
        assert!(
            ray_hits_aabb_within(
                eye,
                [0.0, 0.0, 0.0],
                [0.5, 64.0, 0.5],
                0.5,
                2.0,
                MELEE_REACH
            )
            .is_none()
        );

        let occluded_dist =
            clamp_melee_reach_for_block(eye, forward, BlockPos::new(0, 65, -1), MELEE_REACH);
        assert!((occluded_dist - 0.5).abs() < 1e-5);
        assert!(
            ray_hits_aabb_within(eye, forward, [0.5, 64.0, -2.0], 0.3, 1.95, occluded_dist)
                .is_none()
        );
        let far_wall_dist =
            clamp_melee_reach_for_block(eye, forward, BlockPos::new(0, 65, -5), MELEE_REACH);
        assert_eq!(far_wall_dist, MELEE_REACH);
    }

    #[test]
    fn underwater_tracker_tracks_dive_drowning_refill_partial_dive_and_reset() {
        let max_air = MAX_AIR_SUPPLY as u16;
        let mut t = UnderwaterTracker::default();
        assert!(!t.is_underwater() && !t.observe(max_air));
        assert!((0..max_air).rev().all(|ox| t.observe(ox)));
        assert!((0..4).all(|_| t.observe(0)));
        assert!((4..=max_air).step_by(4).all(|ox| !t.observe(ox)));
        assert!([299, 250, 250].into_iter().all(|ox| t.observe(ox)));
        assert!(!t.observe(254) && t.observe(253));
        t.reset();
        assert!(!t.is_underwater() && !t.observe(250));
        assert!(t.observe(0));
    }

    #[test]
    fn live_patch_wires_attack_living_target_frozen_underwater_and_rejects_invalid_values() {
        let (mut t, mut hud) = (UnderwaterTracker::default(), HudModelHarness::default());
        for (
            ox,
            third_person,
            hide_hud,
            attack,
            attack_delay,
            living_target,
            frozen,
            pop,
            active,
        ) in [
            (
                Some(300),
                false,
                false,
                Some(1.0),
                12.5,
                true,
                true,
                false,
                false,
            ),
            (
                Some(271),
                false,
                false,
                Some(0.5),
                12.5,
                false,
                true,
                true,
                false,
            ),
            (None, true, false, None, 0.0, false, false, false, false),
            (
                Some(0),
                true,
                false,
                Some(1.0),
                5.0,
                false,
                false,
                false,
                true,
            ),
            (None, true, true, Some(1.0), 12.5, true, true, false, false),
            (
                Some(4),
                false,
                false,
                Some(0.0),
                16.666_666,
                false,
                false,
                false,
                false,
            ),
        ] {
            let underwater = ox.map_or(t.is_underwater(), |o| t.observe(o));
            let s = ox.map(|o| Some(test_survival(o)));
            let live = LiveHudExtras {
                third_person,
                hide_hud,
                underwater,
                attack,
                attack_delay,
                living_target,
                frozen,
            };
            assert_eq!(hud.apply(None, s, Some(live)).unwrap().is_some(), pop);
            assert_eq!(hud.live_extras(), live);
            assert_eq!(hud.effects_active(), active);
        }

        let stable = hud.live_extras();
        assert!(
            hud.apply(
                None,
                Some(Some(test_survival(301))),
                Some(LiveHudExtras::default())
            )
            .is_err()
        );
        assert!(
            hud.apply(
                None,
                None,
                Some(LiveHudExtras {
                    attack: Some(1.1),
                    ..Default::default()
                })
            )
            .is_err()
        );
        assert!(
            hud.apply(
                None,
                None,
                Some(LiveHudExtras {
                    attack_delay: -1.0,
                    ..Default::default()
                })
            )
            .is_err()
        );
        assert_eq!(hud.live_extras(), stable);
    }
}
