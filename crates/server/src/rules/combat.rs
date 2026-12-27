use domain::items::{
    ITEM_IRON_HOE, ITEM_IRON_PICKAXE, ITEM_IRON_SHOVEL, ITEM_IRON_SWORD, ITEM_STONE_HOE,
    ITEM_STONE_PICKAXE, ITEM_STONE_SHOVEL, ITEM_STONE_SWORD, ITEM_WOODEN_SWORD,
};

use crate::core::interaction::look_direction;
use crate::rules::player_survival::SurvivalDifficulty;

pub const INVULNERABLE_DURATION: u32 = 20;
pub const INVULNERABLE_HALF: u32 = 10;

pub const BASE_ATTACK_SPEED: f64 = 4.0;
pub const ATTACKER_SLOWDOWN: f32 = 0.6;
pub const BASE_KNOCKBACK: f32 = 0.4;
pub const SPRINT_KNOCKBACK_BONUS: f32 = 0.5;
pub const MAX_KNOCKBACK_Y: f32 = 0.4;
pub const CRIT_MULTIPLIER: f32 = 1.5;
pub const FULL_STRENGTH_THRESHOLD: f32 = 0.9;

pub const BOW_MIN_POWER: f32 = 0.1;
pub const BOW_MAX_SPEED: f32 = 3.0;
pub const ARROW_BASE_DAMAGE: f32 = 2.0;
pub const ARROW_GRAVITY: f32 = 0.05;
pub const ARROW_AIR_DRAG: f32 = 0.99;
pub const ARROW_WATER_DRAG: f32 = 0.6;
pub const ARROW_IN_GROUND_DESPAWN_TICKS: u16 = 1200;
pub const PROJECTILE_MAX_AGE: u32 = 1200;
pub const ARROW_DEFLECT_FACTOR: f32 = -0.1;
pub const ARROW_MIN_SPEED_SQUARED: f32 = 1.0e-7;

pub const HOSTILE_MELEE_DAMAGE: f32 = 3.0;
pub const HOSTILE_SHARD_DAMAGE: f32 = 3.0;
pub const HOSTILE_SHARD_SPEED: f32 = 1.1;

pub const DROP_HALF_WIDTH: f32 = 0.125;
pub const DROP_HEIGHT: f32 = 0.25;
pub const PICKUP_INFLATE_XZ: f32 = 1.0;
pub const PICKUP_INFLATE_Y: f32 = 0.5;
pub const PLAYER_HALF_WIDTH: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponStats {
    pub damage: f32,
    pub attack_speed: f64,
    pub durability_wear: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HurtGate {
    pub damage: f32,
    pub fresh: bool,
    pub next_cooldown: u32,
    pub next_last_hurt: f32,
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

pub fn broken_weapon_item(item: u16) -> Option<u16> {
    use domain::items::{
        ITEM_BROKEN_IRON_HOE, ITEM_BROKEN_IRON_PICKAXE, ITEM_BROKEN_IRON_SHOVEL,
        ITEM_BROKEN_IRON_SWORD, ITEM_BROKEN_STONE_HOE, ITEM_BROKEN_STONE_PICKAXE,
        ITEM_BROKEN_STONE_SHOVEL, ITEM_BROKEN_STONE_SWORD, ITEM_BROKEN_WOODEN_SWORD,
    };
    match item {
        ITEM_WOODEN_SWORD => Some(ITEM_BROKEN_WOODEN_SWORD),
        ITEM_STONE_SWORD => Some(ITEM_BROKEN_STONE_SWORD),
        ITEM_IRON_SWORD => Some(ITEM_BROKEN_IRON_SWORD),
        ITEM_STONE_PICKAXE => Some(ITEM_BROKEN_STONE_PICKAXE),
        ITEM_IRON_PICKAXE => Some(ITEM_BROKEN_IRON_PICKAXE),
        ITEM_STONE_HOE => Some(ITEM_BROKEN_STONE_HOE),
        ITEM_IRON_HOE => Some(ITEM_BROKEN_IRON_HOE),
        ITEM_STONE_SHOVEL => Some(ITEM_BROKEN_STONE_SHOVEL),
        ITEM_IRON_SHOVEL => Some(ITEM_BROKEN_IRON_SHOVEL),
        _ => None,
    }
}

pub fn attack_strength_delay(attack_speed: f64) -> f32 {
    (1.0 / attack_speed * 20.0) as f32
}

pub fn attack_strength_scale(ticker: u32, partial: f32, attack_speed: f64) -> f32 {
    ((ticker as f32 + partial) / attack_strength_delay(attack_speed)).clamp(0.0, 1.0)
}

pub fn scaled_melee_damage(base: f32, strength: f32) -> f32 {
    base * (0.2 + strength * strength * 0.8)
}

pub fn is_critical_hit(
    strength: f32,
    fall_distance: f32,
    on_ground: bool,
    in_water: bool,
    sprinting: bool,
) -> bool {
    strength > FULL_STRENGTH_THRESHOLD
        && fall_distance > 0.0
        && !on_ground
        && !in_water
        && !sprinting
}

pub fn sprint_knockback(strength: f32, sprinting: bool) -> (f32, bool) {
    let active = strength > FULL_STRENGTH_THRESHOLD && sprinting;
    let bonus = if active { SPRINT_KNOCKBACK_BONUS } else { 0.0 };
    (BASE_KNOCKBACK + bonus, active)
}

pub fn after_armor(damage: f32, armor_points: f32, toughness: f32) -> f32 {
    if !damage.is_finite() || damage <= 0.0 {
        return 0.0;
    }
    let divisor = 2.0 + toughness / 4.0;
    let protection = (armor_points - damage / divisor).clamp(armor_points * 0.2, 20.0);
    damage * (1.0 - protection / 25.0)
}

pub fn armor_wear_amount(damage: f32) -> u16 {
    if !damage.is_finite() || damage <= 0.0 {
        0
    } else {
        (damage / 4.0).max(1.0) as u16
    }
}

pub fn scale_hostile_damage(damage: f32, difficulty: SurvivalDifficulty) -> f32 {
    if !damage.is_finite() || damage <= 0.0 {
        return 0.0;
    }
    match difficulty {
        SurvivalDifficulty::Peaceful => 0.0,
        SurvivalDifficulty::Easy => (damage / 2.0 + 1.0).min(damage),
        SurvivalDifficulty::Normal => damage,
        SurvivalDifficulty::Hard => damage * 3.0 / 2.0,
    }
}

pub fn evaluate_hurt(incoming: f32, cooldown: u32, last_hurt: f32) -> Option<HurtGate> {
    if !incoming.is_finite() || incoming <= 0.0 {
        return None;
    }
    if cooldown > INVULNERABLE_HALF {
        if incoming <= last_hurt {
            return None;
        }
        Some(HurtGate {
            damage: incoming - last_hurt,
            fresh: false,
            next_cooldown: cooldown,
            next_last_hurt: incoming,
        })
    } else {
        Some(HurtGate {
            damage: incoming,
            fresh: true,
            next_cooldown: INVULNERABLE_DURATION,
            next_last_hurt: incoming,
        })
    }
}

pub fn apply_knockback(
    velocity: [f32; 3],
    on_ground: bool,
    power: f32,
    from: [f32; 3],
    to: [f32; 3],
    fallback_yaw: f32,
) -> [f32; 3] {
    if !power.is_finite() || power <= 0.0 {
        return velocity;
    }
    let mut xd = from[0] - to[0];
    let mut zd = from[2] - to[2];
    if xd * xd + zd * zd < 1.0e-5 {
        let look = look_direction(fallback_yaw, 0.0);
        xd = -look[0];
        zd = -look[2];
    }
    let len = (xd * xd + zd * zd).sqrt();
    if len <= 0.0 || !len.is_finite() {
        return velocity;
    }
    [
        velocity[0] * 0.5 - (xd / len) * power,
        if on_ground {
            (velocity[1] * 0.5 + power).min(MAX_KNOCKBACK_Y)
        } else {
            velocity[1]
        },
        velocity[2] * 0.5 - (zd / len) * power,
    ]
}

pub fn apply_projectile_knockback(
    velocity: [f32; 3],
    on_ground: bool,
    power: f32,
    projectile_velocity: [f32; 3],
) -> [f32; 3] {
    if !power.is_finite() || power <= 0.0 {
        return velocity;
    }
    let len = projectile_velocity[0].hypot(projectile_velocity[2]);
    if len <= 1.0e-5 || !len.is_finite() {
        return velocity;
    }
    [
        velocity[0] * 0.5 + (projectile_velocity[0] / len) * power,
        if on_ground {
            (velocity[1] * 0.5 + power).min(MAX_KNOCKBACK_Y)
        } else {
            velocity[1]
        },
        velocity[2] * 0.5 + (projectile_velocity[2] / len) * power,
    ]
}

pub fn bow_power(charge_ticks: u16) -> f32 {
    let f = f32::from(charge_ticks) / 20.0;
    ((f * f + f * 2.0) / 3.0).min(1.0)
}

pub fn arrow_impact_damage(speed: f32, base_damage: f32, critical: bool, roll: u64) -> f32 {
    if !speed.is_finite() || !base_damage.is_finite() || speed <= 0.0 || base_damage <= 0.0 {
        return 0.0;
    }
    let base = (f64::from(speed) * f64::from(base_damage)).ceil() as i64;
    let bonus = if critical {
        let span = (base / 2).saturating_add(2).max(1) as u64;
        (roll % span) as i64
    } else {
        0
    };
    (base.saturating_add(bonus)).clamp(0, i64::from(u16::MAX)) as f32
}

pub fn projectile_hit_margin(age: u32) -> f32 {
    ((age as i32 - 2) as f32 / 20.0).clamp(0.0, 0.3)
}

pub fn drop_in_pickup_area(drop_pos: [f32; 3], player_feet: [f32; 3], player_height: f32) -> bool {
    let p_min = [
        player_feet[0] - PLAYER_HALF_WIDTH - PICKUP_INFLATE_XZ,
        player_feet[1] - PICKUP_INFLATE_Y,
        player_feet[2] - PLAYER_HALF_WIDTH - PICKUP_INFLATE_XZ,
    ];
    let p_max = [
        player_feet[0] + PLAYER_HALF_WIDTH + PICKUP_INFLATE_XZ,
        player_feet[1] + player_height + PICKUP_INFLATE_Y,
        player_feet[2] + PLAYER_HALF_WIDTH + PICKUP_INFLATE_XZ,
    ];
    let d_min = [
        drop_pos[0] - DROP_HALF_WIDTH,
        drop_pos[1],
        drop_pos[2] - DROP_HALF_WIDTH,
    ];
    let d_max = [
        drop_pos[0] + DROP_HALF_WIDTH,
        drop_pos[1] + DROP_HEIGHT,
        drop_pos[2] + DROP_HALF_WIDTH,
    ];
    p_min[0] < d_max[0]
        && p_max[0] > d_min[0]
        && p_min[1] < d_max[1]
        && p_max[1] > d_min[1]
        && p_min[2] < d_max[2]
        && p_max[2] > d_min[2]
}

pub fn damage_to_wire(damage: f32) -> Option<u8> {
    if !damage.is_finite() || damage <= 0.0 {
        return None;
    }
    Some(damage.ceil().clamp(1.0, domain::survival::MAX_HEALTH) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armor_reduction_matches_horizon_formula() {
        assert!((after_armor(10.0, 15.0, 0.0) - 6.0).abs() < 1e-6);
        assert!((after_armor(40.0, 15.0, 0.0) - 35.2).abs() < 1e-5);
        assert!((after_armor(1.0, 15.0, 0.0) - 0.42).abs() < 1e-6);
        assert_eq!(after_armor(5.0, 0.0, 0.0), 5.0);
        assert_eq!(armor_wear_amount(0.0), 0);
        assert_eq!(armor_wear_amount(3.5), 1);
        assert_eq!(armor_wear_amount(8.0), 2);
        assert_eq!(armor_wear_amount(19.9), 4);
    }

    #[test]
    fn difficulty_scaling_matches_horizon_player_hurt() {
        assert_eq!(scale_hostile_damage(3.0, SurvivalDifficulty::Peaceful), 0.0);
        assert_eq!(scale_hostile_damage(3.0, SurvivalDifficulty::Easy), 2.5);
        assert_eq!(scale_hostile_damage(1.0, SurvivalDifficulty::Easy), 1.0);
        assert_eq!(scale_hostile_damage(3.0, SurvivalDifficulty::Normal), 3.0);
        assert_eq!(scale_hostile_damage(3.0, SurvivalDifficulty::Hard), 4.5);
    }

    #[test]
    fn invulnerability_allows_higher_damage_diff_without_resetting_knockback() {
        let first = evaluate_hurt(4.0, 0, 0.0).expect("fresh hit");
        assert_eq!(first.damage, 4.0);
        assert!(first.fresh);
        assert_eq!(first.next_cooldown, 20);
        assert_eq!(first.next_last_hurt, 4.0);

        assert!(evaluate_hurt(4.0, 15, 4.0).is_none());
        let higher = evaluate_hurt(7.0, 15, 4.0).expect("higher diff hit");
        assert_eq!(higher.damage, 3.0);
        assert!(!higher.fresh);
        assert_eq!(higher.next_cooldown, 15);
        assert_eq!(higher.next_last_hurt, 7.0);

        let expired = evaluate_hurt(2.0, 10, 7.0).expect("i-frames expired at <= 10");
        assert_eq!(expired.damage, 2.0);
        assert!(expired.fresh);
        assert_eq!(expired.next_cooldown, 20);
    }

    #[test]
    fn attack_strength_and_bow_power_match_horizon() {
        let delay = attack_strength_delay(1.6);
        assert_eq!(delay, 12.5);
        assert_eq!(attack_strength_scale(12, 0.5, 1.6), 1.0);
        let half = attack_strength_scale(6, 0.5, 1.6);
        assert!((scaled_melee_damage(6.0, half) - 6.0 * (0.2 + half * half * 0.8)).abs() < 1e-6);

        assert!(bow_power(2) < BOW_MIN_POWER);
        assert!(bow_power(3) >= BOW_MIN_POWER);
        assert_eq!(bow_power(20), 1.0);
        assert_eq!(arrow_impact_damage(3.0, 2.0, false, 99), 6.0);
        assert_eq!(arrow_impact_damage(3.0, 2.0, true, 0), 6.0);
        assert_eq!(arrow_impact_damage(3.0, 2.0, true, 4), 10.0);
    }

    #[test]
    fn knockback_halves_velocity_and_lifts_grounded_target() {
        let pushed = apply_knockback(
            [0.2, 0.0, 0.0],
            true,
            0.4,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            0.0,
        );
        assert!((pushed[0] - 0.5).abs() < 1e-6);
        assert!((pushed[1] - 0.4).abs() < 1e-6);
        assert_eq!(pushed[2], 0.0);

        let airborne = apply_knockback(
            [0.0, -0.3, 0.0],
            false,
            0.4,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            0.0,
        );
        assert_eq!(airborne[1], -0.3);
    }

    #[test]
    fn pickup_area_covers_head_height_and_inflated_box() {
        assert!(drop_in_pickup_area([1.0, 1.6, 0.0], [0.0, 0.0, 0.0], 1.8));
        assert!(!drop_in_pickup_area([2.0, 0.5, 0.0], [0.0, 0.0, 0.0], 1.8));
    }
}
