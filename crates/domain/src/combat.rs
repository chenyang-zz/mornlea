use crate::items::{
    ITEM_DIAMOND_AXE, ITEM_DIAMOND_HOE, ITEM_DIAMOND_PICKAXE, ITEM_DIAMOND_SHOVEL,
    ITEM_DIAMOND_SWORD, ITEM_GOLDEN_AXE, ITEM_GOLDEN_HOE, ITEM_GOLDEN_PICKAXE, ITEM_GOLDEN_SHOVEL,
    ITEM_GOLDEN_SWORD, ITEM_IRON_AXE, ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL,
    ITEM_IRON_SWORD, ITEM_STONE_AXE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL,
    ITEM_STONE_SWORD, ITEM_WOODEN_AXE, ITEM_WOODEN_HOE, ITEM_WOODEN_PICKAXE, ITEM_WOODEN_SHOVEL,
    ITEM_WOODEN_SWORD,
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

const fn stats(damage: f32, attack_speed: f64, durability_wear: u16) -> WeaponStats {
    WeaponStats {
        damage,
        attack_speed,
        durability_wear,
    }
}

pub fn weapon_stats(item: u16) -> WeaponStats {
    match item {
        ITEM_WOODEN_SWORD => stats(4.0, 1.6, 1),
        ITEM_STONE_SWORD => stats(5.0, 1.6, 1),
        ITEM_IRON_SWORD => stats(6.0, 1.6, 1),
        ITEM_GOLDEN_SWORD => stats(4.0, 1.6, 1),
        ITEM_DIAMOND_SWORD => stats(7.0, 1.6, 1),
        ITEM_WOODEN_AXE => stats(7.0, 0.8, 2),
        ITEM_STONE_AXE => stats(9.0, 0.8, 2),
        ITEM_IRON_AXE => stats(9.0, 0.9, 2),
        ITEM_GOLDEN_AXE => stats(7.0, 1.0, 2),
        ITEM_DIAMOND_AXE => stats(9.0, 1.0, 2),
        ITEM_WOODEN_PICKAXE => stats(2.0, 1.2, 2),
        ITEM_STONE_PICKAXE => stats(3.0, 1.2, 2),
        ITEM_IRON_PICKAXE => stats(4.0, 1.2, 2),
        ITEM_GOLDEN_PICKAXE => stats(2.0, 1.2, 2),
        ITEM_DIAMOND_PICKAXE => stats(5.0, 1.2, 2),
        ITEM_WOODEN_SHOVEL => stats(2.5, 1.0, 2),
        ITEM_STONE_SHOVEL => stats(3.5, 1.0, 2),
        ITEM_IRON_SHOVEL => stats(4.5, 1.0, 2),
        ITEM_GOLDEN_SHOVEL => stats(2.5, 1.0, 2),
        ITEM_DIAMOND_SHOVEL => stats(5.5, 1.0, 2),
        ITEM_WOODEN_HOE => stats(1.0, 1.0, 2),
        ITEM_STONE_HOE => stats(1.0, 2.0, 2),
        ITEM_IRON_HOE => stats(1.0, 3.0, 2),
        ITEM_GOLDEN_HOE => stats(1.0, 1.0, 2),
        ITEM_DIAMOND_HOE => stats(1.0, 4.0, 2),
        _ => stats(1.0, BASE_ATTACK_SPEED, 0),
    }
}

/// Returns whether a horizontal vector pointing toward the threat lies inside the
/// 180-degree frontal arc covered by a raised shield.
pub fn shield_blocks_horizontal(defender_yaw: f32, incoming_dx: f32, incoming_dz: f32) -> bool {
    if !defender_yaw.is_finite() || !incoming_dx.is_finite() || !incoming_dz.is_finite() {
        return false;
    }
    if incoming_dx * incoming_dx + incoming_dz * incoming_dz < 1e-12 {
        return true;
    }
    // Matches engine::native::raycast::look_direction horizontal forward components.
    let forward_x = -defender_yaw.sin();
    let forward_z = -defender_yaw.cos();
    forward_x * incoming_dx + forward_z * incoming_dz >= 0.0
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
            (ITEM_GOLDEN_SWORD, 4.0, 1.6, 1),
            (ITEM_DIAMOND_SWORD, 7.0, 1.6, 1),
            (ITEM_WOODEN_AXE, 7.0, 0.8, 2),
            (ITEM_STONE_AXE, 9.0, 0.8, 2),
            (ITEM_IRON_AXE, 9.0, 0.9, 2),
            (ITEM_GOLDEN_AXE, 7.0, 1.0, 2),
            (ITEM_DIAMOND_AXE, 9.0, 1.0, 2),
            (ITEM_WOODEN_PICKAXE, 2.0, 1.2, 2),
            (ITEM_STONE_PICKAXE, 3.0, 1.2, 2),
            (ITEM_IRON_PICKAXE, 4.0, 1.2, 2),
            (ITEM_GOLDEN_PICKAXE, 2.0, 1.2, 2),
            (ITEM_DIAMOND_PICKAXE, 5.0, 1.2, 2),
            (ITEM_WOODEN_SHOVEL, 2.5, 1.0, 2),
            (ITEM_STONE_SHOVEL, 3.5, 1.0, 2),
            (ITEM_IRON_SHOVEL, 4.5, 1.0, 2),
            (ITEM_GOLDEN_SHOVEL, 2.5, 1.0, 2),
            (ITEM_DIAMOND_SHOVEL, 5.5, 1.0, 2),
            (ITEM_WOODEN_HOE, 1.0, 1.0, 2),
            (ITEM_STONE_HOE, 1.0, 2.0, 2),
            (ITEM_IRON_HOE, 1.0, 3.0, 2),
            (ITEM_GOLDEN_HOE, 1.0, 1.0, 2),
            (ITEM_DIAMOND_HOE, 1.0, 4.0, 2),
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
        // yaw 0 faces -Z; +X is perpendicular.
        assert!(shield_blocks_horizontal(0.0, 0.0, -1.0));
        assert!(shield_blocks_horizontal(0.0, 1.0, 0.0));
        assert!(shield_blocks_horizontal(0.0, 0.0, 0.0));
        assert!(!shield_blocks_horizontal(0.0, 0.0, 1.0));
        assert!(!shield_blocks_horizontal(f32::NAN, 0.0, -1.0));
        assert!(!shield_blocks_horizontal(0.0, f32::INFINITY, -1.0));
    }
}
