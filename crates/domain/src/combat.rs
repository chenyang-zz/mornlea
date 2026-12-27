use crate::items::{
    ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_STONE_HOE,
    ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
};

pub const BASE_ATTACK_SPEED: f64 = 4.0;
pub const MAX_ATTACK_TICKER: u8 = 32;
pub const MELEE_REACH: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponStats {
    pub damage: f32,
    pub attack_speed: f64,
    pub durability_wear: u16,
}

pub fn weapon_stats(item: u16) -> WeaponStats {
    match item {
        ITEM_WOODEN_SWORD => WeaponStats {
            damage: 4.0,
            attack_speed: 1.6,
            durability_wear: 1,
        },
        ITEM_STONE_SWORD => WeaponStats {
            damage: 5.0,
            attack_speed: 1.6,
            durability_wear: 1,
        },
        ITEM_IRON_SWORD => WeaponStats {
            damage: 6.0,
            attack_speed: 1.6,
            durability_wear: 1,
        },
        ITEM_STONE_PICKAXE => WeaponStats {
            damage: 3.0,
            attack_speed: 1.2,
            durability_wear: 2,
        },
        ITEM_IRON_PICKAXE => WeaponStats {
            damage: 4.0,
            attack_speed: 1.2,
            durability_wear: 2,
        },
        ITEM_STONE_HOE => WeaponStats {
            damage: 1.0,
            attack_speed: 2.0,
            durability_wear: 2,
        },
        ITEM_IRON_HOE => WeaponStats {
            damage: 1.0,
            attack_speed: 3.0,
            durability_wear: 2,
        },
        ITEM_STONE_SHOVEL => WeaponStats {
            damage: 3.5,
            attack_speed: 1.0,
            durability_wear: 2,
        },
        ITEM_IRON_SHOVEL => WeaponStats {
            damage: 4.5,
            attack_speed: 1.0,
            durability_wear: 2,
        },
        _ => WeaponStats {
            damage: 1.0,
            attack_speed: BASE_ATTACK_SPEED,
            durability_wear: 0,
        },
    }
}

pub fn attack_strength_delay(attack_speed: f64) -> f32 {
    (1.0 / attack_speed * 20.0) as f32
}

pub fn attack_strength_scale(ticker: u32, partial: f32, attack_speed: f64) -> f32 {
    ((ticker as f32 + partial) / attack_strength_delay(attack_speed)).clamp(0.0, 1.0)
}

pub fn ray_hits_aabb_within(
    origin: [f32; 3],
    direction: [f32; 3],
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
        || !direction.iter().all(|v| v.is_finite())
        || !foot_pos.iter().all(|v| v.is_finite())
        || direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]
            < 1e-12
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
        if direction[axis].abs() < 1e-6 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let mut entry = (min[axis] - origin[axis]) / direction[axis];
        let mut exit = (max[axis] - origin[axis]) / direction[axis];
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{ITEM_NONE, ITEM_STONE};

    #[test]
    fn weapon_table_and_attack_strength_match_horizon() {
        for (item, damage, speed, wear) in [
            (ITEM_WOODEN_SWORD, 4.0, 1.6, 1),
            (ITEM_STONE_SWORD, 5.0, 1.6, 1),
            (ITEM_IRON_SWORD, 6.0, 1.6, 1),
            (ITEM_STONE_PICKAXE, 3.0, 1.2, 2),
            (ITEM_IRON_PICKAXE, 4.0, 1.2, 2),
            (ITEM_STONE_HOE, 1.0, 2.0, 2),
            (ITEM_IRON_HOE, 1.0, 3.0, 2),
            (ITEM_STONE_SHOVEL, 3.5, 1.0, 2),
            (ITEM_IRON_SHOVEL, 4.5, 1.0, 2),
            (ITEM_NONE, 1.0, BASE_ATTACK_SPEED, 0),
            (ITEM_STONE, 1.0, BASE_ATTACK_SPEED, 0),
        ] {
            assert_eq!(
                weapon_stats(item),
                WeaponStats {
                    damage,
                    attack_speed: speed,
                    durability_wear: wear,
                }
            );
        }
        assert_eq!(attack_strength_delay(1.6), 12.5);
        assert_eq!(attack_strength_delay(BASE_ATTACK_SPEED), 5.0);
        assert_eq!(attack_strength_scale(0, 0.0, 1.6), 0.0);
        assert_eq!(attack_strength_scale(6, 0.25, 1.6), 0.5);
        assert_eq!(attack_strength_scale(12, 0.5, 1.6), 1.0);
        assert_eq!(attack_strength_scale(13, 0.0, 1.6), 1.0);
        assert_eq!(
            attack_strength_scale(u32::from(MAX_ATTACK_TICKER), 0.0, 1.0),
            1.0
        );
    }
}
