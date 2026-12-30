pub(crate) mod despawn;
pub(crate) mod light;
pub(crate) mod loot;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostileKind {
    Nightwalker,
    BoneThrower,
    Creeper,
}

impl HostileKind {
    pub(crate) const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Nightwalker),
            1 => Some(Self::BoneThrower),
            2 => Some(Self::Creeper),
            _ => None,
        }
    }

    pub(crate) const fn to_wire(self) -> u8 {
        match self {
            Self::Nightwalker => 0,
            Self::BoneThrower => 1,
            Self::Creeper => 2,
        }
    }

    pub(crate) const fn profile(self) -> &'static MobProfile {
        match self {
            Self::Nightwalker => &NIGHTWALKER_PROFILE,
            Self::BoneThrower => &BONE_THROWER_PROFILE,
            Self::Creeper => &CREEPER_PROFILE,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PassiveKind {
    Cow,
    Chicken,
}

impl PassiveKind {
    pub(crate) const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Cow),
            1 => Some(Self::Chicken),
            _ => None,
        }
    }

    pub(crate) const fn to_wire(self) -> u8 {
        match self {
            Self::Cow => 0,
            Self::Chicken => 1,
        }
    }

    pub(crate) const fn profile(self) -> &'static MobProfile {
        match self {
            Self::Cow => &COW_PROFILE,
            Self::Chicken => &CHICKEN_PROFILE,
        }
    }

    pub(crate) const fn tempt_item(self) -> u16 {
        match self {
            Self::Cow => domain::items::ITEM_WHEAT,
            Self::Chicken => domain::items::ITEM_WHEAT_SEEDS,
        }
    }

    pub(crate) const fn panic_speed_mult(self) -> f32 {
        match self {
            Self::Cow => 2.0,
            Self::Chicken => 1.4,
        }
    }

    pub(crate) const fn tempt_speed_mult(self) -> f32 {
        match self {
            Self::Cow => 1.25,
            Self::Chicken => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MobProfile {
    pub(crate) max_health: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) eye_height: f32,
    pub(crate) follow_range: f32,
    pub(crate) burns_in_daylight: bool,
    pub(crate) removed_when_far: bool,
    pub(crate) attr_speed: f32,
}

impl MobProfile {
    pub(crate) fn scaled_walk_speed(self, player_walk_speed: f32, goal_multiplier: f32) -> f32 {
        let eff = (self.attr_speed * goal_multiplier).max(0.0);
        player_walk_speed * (eff * eff.min(1.0) / 0.098)
    }
}

pub(crate) const NIGHTWALKER_PROFILE: MobProfile = MobProfile {
    max_health: 20.0,
    width: 0.6,
    height: 1.95,
    eye_height: 1.74,
    follow_range: 35.0,
    burns_in_daylight: true,
    removed_when_far: true,
    attr_speed: 0.23,
};

pub(crate) const BONE_THROWER_PROFILE: MobProfile = MobProfile {
    max_health: 20.0,
    width: 0.6,
    height: 1.99,
    eye_height: 1.74,
    follow_range: 16.0,
    burns_in_daylight: true,
    removed_when_far: true,
    attr_speed: 0.25,
};

pub(crate) const CREEPER_PROFILE: MobProfile = MobProfile {
    max_health: 20.0,
    width: 0.6,
    height: 1.7,
    eye_height: 1.445,
    follow_range: 16.0,
    burns_in_daylight: false,
    removed_when_far: true,
    attr_speed: 0.25,
};

pub(crate) const COW_PROFILE: MobProfile = MobProfile {
    max_health: 10.0,
    width: 0.9,
    height: 1.4,
    eye_height: 1.3,
    follow_range: 16.0,
    burns_in_daylight: false,
    removed_when_far: false,
    attr_speed: 0.20,
};

pub(crate) const CHICKEN_PROFILE: MobProfile = MobProfile {
    max_health: 4.0,
    width: 0.4,
    height: 0.7,
    eye_height: 0.644,
    follow_range: 16.0,
    burns_in_daylight: false,
    removed_when_far: false,
    attr_speed: 0.25,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActorHitbox {
    pub(crate) half_width: f32,
    pub(crate) height: f32,
}

pub(crate) fn actor_hitbox(
    view: &crate::core::state::AuthorityReadView<'_>,
    actor: &crate::core::contracts::ActorRecord,
) -> ActorHitbox {
    match &actor.body {
        crate::core::contracts::ActorBody::Player(_) => ActorHitbox {
            half_width: crate::rules::combat::PLAYER_HALF_WIDTH,
            height: crate::core::actor_motion::actor_body_height(view, actor.key),
        },
        crate::core::contracts::ActorBody::Hostile(body) => {
            let profile = HostileKind::from_wire(body.kind)
                .unwrap_or(HostileKind::Nightwalker)
                .profile();
            ActorHitbox {
                half_width: profile.width * 0.5,
                height: profile.height,
            }
        }
        crate::core::contracts::ActorBody::Passive(body) => {
            let profile = PassiveKind::from_wire(body.kind)
                .unwrap_or(PassiveKind::Cow)
                .profile();
            ActorHitbox {
                half_width: profile.width * 0.5,
                height: profile.height,
            }
        }
        crate::core::contracts::ActorBody::Companion(_) => ActorHitbox {
            half_width: crate::rules::combat::PLAYER_HALF_WIDTH,
            height: crate::core::actor_motion::DEFAULT_BODY_HEIGHT,
        },
    }
}

pub(crate) const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub(crate) fn roll_f32(hash: u64) -> f32 {
    ((hash >> 40) as u32) as f32 / (1u32 << 24) as f32
}

pub(crate) use crate::core::actor_motion::normalize_yaw;

pub(crate) fn horizontal_distance_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    dx * dx + dz * dz
}

pub(crate) fn distance_sq_3d(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let dz = to[2] - from[2];
    dx * dx + dy * dy + dz * dz
}

pub(crate) fn within_melee_range(
    attacker_pos: [f32; 3],
    attacker_width: f32,
    attacker_height: f32,
    target_pos: [f32; 3],
    target_width: f32,
    target_height: f32,
) -> bool {
    let inflate = f64::from(2.04_f32.sqrt()) - 0.6;
    let a_half_w = f64::from(attacker_width) * 0.5 + inflate;
    let t_half_w = f64::from(target_width) * 0.5;
    let ax = f64::from(attacker_pos[0]);
    let ay = f64::from(attacker_pos[1]);
    let az = f64::from(attacker_pos[2]);
    let tx = f64::from(target_pos[0]);
    let ty = f64::from(target_pos[1]);
    let tz = f64::from(target_pos[2]);

    (ax - a_half_w) < (tx + t_half_w)
        && (ax + a_half_w) > (tx - t_half_w)
        && ay < (ty + f64::from(target_height))
        && (ay + f64::from(attacker_height)) > ty
        && (az - a_half_w) < (tz + t_half_w)
        && (az + a_half_w) > (tz - t_half_w)
}

pub(crate) const fn spawn_category_cap(
    category_limit: usize,
    spawnable_chunks: usize,
    hard_ceiling: usize,
) -> usize {
    if spawnable_chunks == 0 || hard_ceiling == 0 {
        return 0;
    }
    let scaled = category_limit.saturating_mul(spawnable_chunks) / 289;
    let floored = if scaled == 0 { 1 } else { scaled };
    if floored < hard_ceiling {
        floored
    } else {
        hard_ceiling
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_kind_round_trips_wire_values_and_profiles() {
        assert_eq!(HostileKind::from_wire(0), Some(HostileKind::Nightwalker));
        assert_eq!(HostileKind::from_wire(1), Some(HostileKind::BoneThrower));
        assert_eq!(HostileKind::from_wire(2), Some(HostileKind::Creeper));
        assert_eq!(HostileKind::from_wire(3), None);
        assert_eq!(HostileKind::Nightwalker.to_wire(), 0);
        assert_eq!(HostileKind::BoneThrower.to_wire(), 1);
        assert_eq!(HostileKind::Creeper.to_wire(), 2);
        assert_eq!(HostileKind::Nightwalker.profile(), &NIGHTWALKER_PROFILE);
        assert_eq!(HostileKind::BoneThrower.profile(), &BONE_THROWER_PROFILE);
        assert_eq!(HostileKind::Creeper.profile(), &CREEPER_PROFILE);
    }

    #[test]
    fn passive_kind_round_trips_wire_values_and_profiles() {
        assert_eq!(PassiveKind::from_wire(0), Some(PassiveKind::Cow));
        assert_eq!(PassiveKind::from_wire(1), Some(PassiveKind::Chicken));
        assert_eq!(PassiveKind::from_wire(2), None);
        assert_eq!(PassiveKind::Cow.to_wire(), 0);
        assert_eq!(PassiveKind::Chicken.to_wire(), 1);
        assert_eq!(PassiveKind::Cow.profile(), &COW_PROFILE);
        assert_eq!(PassiveKind::Chicken.profile(), &CHICKEN_PROFILE);
        assert_eq!(PassiveKind::Cow.tempt_item(), domain::items::ITEM_WHEAT);
        assert_eq!(
            PassiveKind::Chicken.tempt_item(),
            domain::items::ITEM_WHEAT_SEEDS
        );
        assert_eq!(CHICKEN_PROFILE.max_health, 4.0);
        assert_eq!(CHICKEN_PROFILE.width, 0.4);
        assert_eq!(CHICKEN_PROFILE.height, 0.7);
        assert_eq!(CHICKEN_PROFILE.eye_height, 0.644);
        assert_eq!(CHICKEN_PROFILE.follow_range, 16.0);
        assert_eq!(CHICKEN_PROFILE.attr_speed, 0.25);
        const {
            assert!(!CHICKEN_PROFILE.burns_in_daylight);
            assert!(!CHICKEN_PROFILE.removed_when_far);
        }
    }

    #[test]
    fn mob_profiles_match_horizon_stats() {
        assert_eq!(NIGHTWALKER_PROFILE.max_health, 20.0);
        assert_eq!(NIGHTWALKER_PROFILE.width, 0.6);
        assert_eq!(NIGHTWALKER_PROFILE.height, 1.95);
        assert_eq!(NIGHTWALKER_PROFILE.eye_height, 1.74);
        assert_eq!(NIGHTWALKER_PROFILE.follow_range, 35.0);
        const {
            assert!(NIGHTWALKER_PROFILE.burns_in_daylight);
        }
        const {
            assert!(NIGHTWALKER_PROFILE.removed_when_far);
        }

        assert_eq!(BONE_THROWER_PROFILE.max_health, 20.0);
        assert_eq!(BONE_THROWER_PROFILE.width, 0.6);
        assert_eq!(BONE_THROWER_PROFILE.height, 1.99);
        assert_eq!(BONE_THROWER_PROFILE.eye_height, 1.74);
        assert_eq!(BONE_THROWER_PROFILE.follow_range, 16.0);
        const {
            assert!(BONE_THROWER_PROFILE.burns_in_daylight);
        }
        const {
            assert!(BONE_THROWER_PROFILE.removed_when_far);
        }

        assert_eq!(COW_PROFILE.max_health, 10.0);
        assert_eq!(COW_PROFILE.width, 0.9);
        assert_eq!(COW_PROFILE.height, 1.4);
        assert_eq!(COW_PROFILE.eye_height, 1.3);
        assert_eq!(COW_PROFILE.follow_range, 16.0);
        const {
            assert!(!COW_PROFILE.burns_in_daylight);
        }
        const {
            assert!(!COW_PROFILE.removed_when_far);
        }
        assert_eq!(NIGHTWALKER_PROFILE.attr_speed, 0.23);
        assert_eq!(BONE_THROWER_PROFILE.attr_speed, 0.25);
        assert_eq!(COW_PROFILE.attr_speed, 0.20);
        let expected_walker = 4.3 * (0.23 * 0.23 / 0.098);
        assert!((NIGHTWALKER_PROFILE.scaled_walk_speed(4.3, 1.0) - expected_walker).abs() < 1e-5);
        assert_eq!(NIGHTWALKER_PROFILE.scaled_walk_speed(4.3, -1.0), 0.0);
        let clamped_eff = 1.25_f32;
        assert!(
            (BONE_THROWER_PROFILE.scaled_walk_speed(4.3, 5.0) - 4.3 * (clamped_eff * 1.0 / 0.098))
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn roll_f32_yaw_and_distance_primitives_hold_bounds() {
        assert_eq!(roll_f32(0), 0.0);
        let max_roll = roll_f32(u64::MAX);
        assert!((0.0..1.0).contains(&max_roll));
        assert_eq!(roll_f32(1u64 << 63), 0.5);

        let pi = std::f32::consts::PI;
        assert!((normalize_yaw(0.0)).abs() < 1e-6);
        assert!((normalize_yaw(2.5 * pi) - 0.5 * pi).abs() < 1e-5);
        assert!((normalize_yaw(-2.5 * pi) + 0.5 * pi).abs() < 1e-5);
        assert!((-pi..=pi).contains(&normalize_yaw(3.0 * pi)));
        assert!((-pi..=pi).contains(&normalize_yaw(-3.0 * pi)));
        assert!(normalize_yaw(1.5 * pi) < 0.0);

        assert_eq!(
            horizontal_distance_sq([1.0, 10.0, 2.0], [4.0, 50.0, 6.0]),
            25.0
        );
        assert_eq!(distance_sq_3d([1.0, 2.0, 3.0], [4.0, 6.0, 15.0]), 169.0);
    }

    #[test]
    fn melee_reach_matches_horizon_inflated_aabb_intersection() {
        let reach = 2.04_f32.sqrt();
        assert!(within_melee_range(
            [0.0, 64.0, 0.0],
            0.6,
            1.95,
            [reach - 0.01, 64.0, 0.0],
            0.6,
            1.8,
        ));
        assert!(!within_melee_range(
            [0.0, 64.0, 0.0],
            0.6,
            1.95,
            [reach + 0.01, 64.0, 0.0],
            0.6,
            1.8,
        ));
        assert!(!within_melee_range(
            [0.0, 64.0, 0.0],
            0.6,
            1.95,
            [0.0, 66.0, 0.0],
            0.6,
            1.8,
        ));
        assert!(within_melee_range(
            [0.0, 64.0, 0.0],
            0.6,
            1.95,
            [0.0, 65.5, 0.0],
            0.6,
            1.8,
        ));
    }

    #[test]
    fn spawn_category_cap_scales_floors_and_clamps() {
        assert_eq!(spawn_category_cap(70, 0, 64), 0);
        assert_eq!(spawn_category_cap(70, 10, 0), 0);
        assert_eq!(spawn_category_cap(70, 1, 64), 1);
        assert_eq!(spawn_category_cap(10, 28, 32), 1);
        assert_eq!(spawn_category_cap(70, 289, 64), 64);
        assert_eq!(spawn_category_cap(70, 100, 64), (70 * 100) / 289);
        assert_eq!(spawn_category_cap(10, 289, 32), 10);
    }
}
