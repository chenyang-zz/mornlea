use domain::BlockPos;
use domain::combat::{attack_strength_delay, attack_strength_scale, weapon_stats};
use domain::items::{ITEM_BOW, ITEM_BROKEN_BOW};

pub(crate) const MELEE_REACH: f32 = 3.0;

pub(crate) fn is_melee_item(item: u16) -> bool {
    !matches!(item, ITEM_BOW | ITEM_BROKEN_BOW)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LiveAttackState;

impl LiveAttackState {
    pub(crate) fn from_confirmed(attack_ticker: u8, held_item: u16) -> (f32, f32) {
        let speed = weapon_stats(held_item).attack_speed;
        let delay = attack_strength_delay(speed);
        let scale = attack_strength_scale(u32::from(attack_ticker), 0.0, speed);
        (scale, delay)
    }

    pub(crate) fn indicator_for(attack_ticker: u8, held_item: u16) -> (Option<f32>, f32) {
        if !is_melee_item(held_item) {
            return (None, 0.0);
        }
        let (scale, delay) = Self::from_confirmed(attack_ticker, held_item);
        (Some(scale), delay)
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

    use domain::combat::MAX_ATTACK_TICKER;
    use domain::items::{
        ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_NONE, ITEM_STONE,
        ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
    };

    use super::*;

    #[test]
    fn confirmed_attack_state_tracks_domain_combat_without_client_estimation() {
        for (item, expected_delay) in [
            (ITEM_WOODEN_SWORD, 12.5),
            (ITEM_STONE_SWORD, 12.5),
            (ITEM_IRON_SWORD, 12.5),
            (ITEM_STONE_PICKAXE, (20.0_f64 / 1.2) as f32),
            (ITEM_IRON_PICKAXE, (20.0_f64 / 1.2) as f32),
            (ITEM_STONE_HOE, 10.0),
            (ITEM_IRON_HOE, (20.0_f64 / 3.0) as f32),
            (ITEM_STONE_SHOVEL, 20.0),
            (ITEM_IRON_SHOVEL, 20.0),
            (ITEM_NONE, 5.0),
            (ITEM_STONE, 5.0),
        ] {
            let (empty, delay) = LiveAttackState::from_confirmed(0, item);
            assert_eq!(empty, 0.0);
            assert!((delay - expected_delay).abs() < 1e-5);
            let full_tick = expected_delay.ceil() as u8;
            let (before_full, _) = LiveAttackState::from_confirmed(full_tick - 1, item);
            assert!(before_full > 0.0 && before_full < 1.0);
            let (at_full, _) = LiveAttackState::from_confirmed(full_tick, item);
            assert_eq!(at_full, 1.0);
            let (at_max, _) = LiveAttackState::from_confirmed(MAX_ATTACK_TICKER, item);
            assert_eq!(at_max, 1.0);
        }

        assert_eq!(
            LiveAttackState::indicator_for(6, ITEM_IRON_SWORD),
            (Some(6.0 / 12.5), 12.5)
        );
        assert_eq!(
            LiveAttackState::indicator_for(13, ITEM_IRON_SWORD),
            (Some(1.0), 12.5)
        );
        assert_eq!(LiveAttackState::indicator_for(13, ITEM_BOW), (None, 0.0));
        assert_eq!(
            LiveAttackState::indicator_for(13, ITEM_BROKEN_BOW),
            (None, 0.0)
        );
    }

    #[test]
    fn melee_ray_aabb_and_block_clamp_respect_direction_bounds_and_occlusion() {
        let north = look_direction(0.0, 0.0);
        assert!((north[2] + 1.0).abs() < 1e-6);
        let west = look_direction(FRAC_PI_2, 0.0);
        assert!((west[0] + 1.0).abs() < 1e-6);

        let eye = [0.5, 65.62, 0.5];
        let hit = ray_hits_aabb_within(eye, north, [0.5, 64.0, -1.5], 0.3, 1.95, MELEE_REACH)
            .expect("target ahead within reach");
        assert!((hit - 1.7).abs() < 1e-5);
        assert!(
            ray_hits_aabb_within(eye, north, [0.5, 64.0, -3.5], 0.3, 1.95, MELEE_REACH).is_none()
        );
        assert!(
            ray_hits_aabb_within(eye, north, [0.5, 64.0, 2.5], 0.3, 1.95, MELEE_REACH).is_none()
        );
        assert!(
            ray_hits_aabb_within(
                eye,
                [0.0, 0.0, 0.0],
                [0.5, 64.0, -1.5],
                0.3,
                1.95,
                MELEE_REACH
            )
            .is_none()
        );

        let clamped =
            clamp_melee_reach_for_block(eye, north, BlockPos::new(0, 65, -1), MELEE_REACH);
        assert!((clamped - 0.5).abs() < 1e-5);
        assert!(ray_hits_aabb_within(eye, north, [0.5, 64.0, -1.5], 0.3, 1.95, clamped).is_none());
        let unoccluded =
            clamp_melee_reach_for_block(eye, north, BlockPos::new(0, 65, -5), MELEE_REACH);
        assert_eq!(unoccluded, MELEE_REACH);
    }
}
