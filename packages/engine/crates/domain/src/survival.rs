use crate::items::{
    ITEM_BREAD, ITEM_CARROT, ITEM_COOKED_BEEF, ITEM_POISONOUS_POTATO, ITEM_POTATO, ITEM_RAW_BEEF,
    ITEM_ROTTEN_FLESH,
};

pub const MAX_HEALTH: f32 = 20.0;
pub const MAX_HUNGER: u8 = 20;
pub const INITIAL_SATURATION: f32 = 5.0;
pub const MAX_EXHAUSTION: f32 = 40.0;
pub const EXHAUSTION_THRESHOLD: f32 = 4.0;
pub const MAX_AIR_SUPPLY: i16 = 300;
pub const DROWN_AIR_THRESHOLD: i16 = -20;
pub const DROWN_DAMAGE: f32 = 2.0;
pub const AIR_REFILL_PER_TICK: i16 = 4;
pub const SAFE_FALL_DISTANCE: f32 = 3.0;
pub const MINING_EXHAUSTION: f32 = 0.005;
pub const TILL_EXHAUSTION: f32 = 0.005;
pub const MELEE_EXHAUSTION: f32 = 0.1;
pub const JUMP_EXHAUSTION: f32 = 0.05;
pub const SPRINT_JUMP_EXHAUSTION: f32 = 0.2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurvivalDifficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

impl SurvivalDifficulty {
    pub fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Normal),
            1 => Some(Self::Peaceful),
            2 => Some(Self::Hard),
            3 => Some(Self::Easy),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodData {
    pub food: u8,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: u16,
}

impl Default for FoodData {
    fn default() -> Self {
        Self {
            food: MAX_HUNGER,
            saturation: INITIAL_SATURATION,
            exhaustion: 0.0,
            timer: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FoodStepOutcome {
    pub heal: f32,
    pub starvation_damage: f32,
}

impl FoodData {
    pub fn eat_properties(&mut self, nutrition: u8, saturation: f32) {
        self.food = self.food.saturating_add(nutrition).min(MAX_HUNGER);
        let sat = if saturation.is_finite() {
            saturation
        } else {
            0.0
        };
        self.saturation = (self.saturation + sat).clamp(0.0, f32::from(self.food));
    }

    pub fn add_exhaustion(&mut self, value: f32) {
        if value.is_finite() && value > 0.0 {
            self.exhaustion = (self.exhaustion + value).min(MAX_EXHAUSTION);
        }
    }

    pub fn has_enough_food(&self) -> bool {
        self.food > 6
    }

    pub fn needs_food(&self) -> bool {
        self.food < MAX_HUNGER
    }

    pub fn tick(
        &mut self,
        health: f32,
        difficulty: SurvivalDifficulty,
        natural_regen: bool,
    ) -> FoodStepOutcome {
        let mut outcome = FoodStepOutcome::default();
        if self.exhaustion > EXHAUSTION_THRESHOLD {
            self.exhaustion -= EXHAUSTION_THRESHOLD;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else if difficulty != SurvivalDifficulty::Peaceful {
                self.food = self.food.saturating_sub(1);
            }
        }
        let is_hurt = health > 0.0 && health < MAX_HEALTH;
        if natural_regen && self.saturation > 0.0 && is_hurt && self.food >= MAX_HUNGER {
            self.timer = self.timer.saturating_add(1);
            if self.timer >= 10 {
                let amount = self.saturation.min(6.0);
                outcome.heal = amount / 6.0;
                self.add_exhaustion(amount);
                self.timer = 0;
            }
        } else if natural_regen && self.food >= 18 && is_hurt {
            self.timer = self.timer.saturating_add(1);
            if self.timer >= 80 {
                outcome.heal = 1.0;
                self.add_exhaustion(6.0);
                self.timer = 0;
            }
        } else if self.food == 0 {
            self.timer = self.timer.saturating_add(1);
            if self.timer >= 80 {
                if difficulty != SurvivalDifficulty::Peaceful
                    && (health > 10.0
                        || difficulty == SurvivalDifficulty::Hard
                        || (health > 1.0 && difficulty == SurvivalDifficulty::Normal))
                {
                    outcome.starvation_damage = 1.0;
                }
                self.timer = 0;
            }
        } else {
            self.timer = 0;
        }
        outcome
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodProperties {
    pub nutrition: u8,
    pub saturation: f32,
    pub can_always_eat: bool,
}

pub fn food_properties(item: u16) -> Option<FoodProperties> {
    let (nutrition, saturation) = match item {
        ITEM_BREAD => (5, 6.0),
        ITEM_POTATO => (1, 0.6),
        ITEM_CARROT => (3, 3.6),
        ITEM_POISONOUS_POTATO => (2, 1.2),
        ITEM_ROTTEN_FLESH => (4, 0.8),
        ITEM_RAW_BEEF => (3, 1.8),
        ITEM_COOKED_BEEF => (8, 12.8),
        _ => return None,
    };
    Some(FoodProperties {
        nutrition,
        saturation,
        can_always_eat: false,
    })
}

pub fn advance_fall_distance(
    fall_distance: f32,
    dy: f32,
    on_ground: bool,
    in_water: bool,
) -> (f32, Option<f32>) {
    if in_water {
        return (0.0, None);
    }
    let mut next = if fall_distance.is_finite() {
        fall_distance.max(0.0)
    } else {
        0.0
    };
    if dy.is_finite() && dy < 0.0 {
        let updated = next - dy;
        next = if updated.is_finite() {
            updated
        } else {
            f32::MAX
        };
    }
    if on_ground {
        (0.0, (next > 0.0).then_some(next))
    } else {
        (next, None)
    }
}

pub fn calculate_fall_damage(distance: f32) -> f32 {
    if !distance.is_finite() || distance <= 0.0 {
        return 0.0;
    }
    let power = f64::from(distance) + 1.0e-6 - f64::from(SAFE_FALL_DISTANCE);
    (power.floor() as i32).max(0) as f32
}

pub fn step_air_supply(air_supply: i16, eye_in_water: bool) -> (i16, f32) {
    if !eye_in_water {
        return (
            air_supply
                .saturating_add(AIR_REFILL_PER_TICK)
                .min(MAX_AIR_SUPPLY),
            0.0,
        );
    }
    let next = air_supply.saturating_sub(1);
    if next <= DROWN_AIR_THRESHOLD {
        (0, DROWN_DAMAGE)
    } else {
        (next, 0.0)
    }
}

pub fn health_to_wire(health: f32) -> u8 {
    if !health.is_finite() || health <= 0.0 {
        0
    } else {
        health.ceil().min(MAX_HEALTH) as u8
    }
}

pub fn resolve_health(body_health: f32, wire_health: u8) -> f32 {
    if health_to_wire(body_health) == wire_health {
        body_health
    } else {
        f32::from(wire_health)
    }
}

fn centimeters(squared: f64) -> i32 {
    (squared.sqrt() as f32 * 100.0).round() as i32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementExhaustionInput {
    pub pre_pos: [f32; 3],
    pub post_pos: [f32; 3],
    pub swimming: bool,
    pub eye_in_water: bool,
    pub in_water: bool,
    pub on_ground: bool,
    pub sprinting: bool,
    pub jumped_dry: bool,
}

pub fn movement_exhaustion(input: MovementExhaustionInput) -> f32 {
    let mut total = 0.0f32;
    if input.jumped_dry {
        total += if input.sprinting {
            SPRINT_JUMP_EXHAUSTION
        } else {
            JUMP_EXHAUSTION
        };
    }
    let dx = f64::from(input.post_pos[0]) - f64::from(input.pre_pos[0]);
    let dy = f64::from(input.post_pos[1]) - f64::from(input.pre_pos[1]);
    let dz = f64::from(input.post_pos[2]) - f64::from(input.pre_pos[2]);
    if dx == 0.0 && dy == 0.0 && dz == 0.0 {
        return total;
    }
    let (cm, rate) = if input.swimming || input.eye_in_water {
        (centimeters(dx * dx + dy * dy + dz * dz), 0.01f32)
    } else if input.in_water {
        (centimeters(dx * dx + dz * dz), 0.01f32)
    } else if input.on_ground && input.sprinting {
        (centimeters(dx * dx + dz * dz), 0.1f32)
    } else {
        (0, 0.0f32)
    };
    if cm > 0 && rate > 0.0 {
        total += rate * cm as f32 * 0.01;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn food_fast_regen_slow_regen_and_exhaustion_cap() {
        let mut food = FoodData::default();
        food.add_exhaustion(100.0);
        assert_eq!(food.exhaustion, MAX_EXHAUSTION);

        let mut fast = FoodData {
            food: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            timer: 0,
        };
        for _ in 0..9 {
            assert_eq!(
                fast.tick(10.0, SurvivalDifficulty::Normal, true),
                FoodStepOutcome::default()
            );
        }
        let healed = fast.tick(10.0, SurvivalDifficulty::Normal, true);
        assert!((healed.heal - 5.0 / 6.0).abs() < 1.0e-6);
        assert!((fast.exhaustion - 5.0).abs() < 1.0e-6);

        let mut slow = FoodData {
            food: 18,
            saturation: 0.0,
            exhaustion: 0.0,
            timer: 79,
        };
        let slow_heal = slow.tick(10.0, SurvivalDifficulty::Normal, true);
        assert_eq!(slow_heal.heal, 1.0);
        assert_eq!(slow.exhaustion, 6.0);
        assert_eq!(slow.timer, 0);
    }

    #[test]
    fn food_exhaustion_drain_and_difficulty_starvation() {
        let mut drain = FoodData {
            food: 20,
            saturation: 0.0,
            exhaustion: 4.5,
            timer: 0,
        };
        drain.tick(20.0, SurvivalDifficulty::Normal, true);
        assert_eq!(drain.food, 19);
        assert!((drain.exhaustion - 0.5).abs() < 1.0e-6);

        let mut peaceful_drain = FoodData {
            food: 20,
            saturation: 0.0,
            exhaustion: 4.5,
            timer: 0,
        };
        peaceful_drain.tick(20.0, SurvivalDifficulty::Peaceful, true);
        assert_eq!(peaceful_drain.food, 20);

        for (diff, health, expected_dmg) in [
            (SurvivalDifficulty::Peaceful, 20.0, 0.0),
            (SurvivalDifficulty::Easy, 10.0, 0.0),
            (SurvivalDifficulty::Easy, 11.0, 1.0),
            (SurvivalDifficulty::Normal, 1.0, 0.0),
            (SurvivalDifficulty::Normal, 2.0, 1.0),
            (SurvivalDifficulty::Hard, 1.0, 1.0),
        ] {
            let mut starving = FoodData {
                food: 0,
                saturation: 0.0,
                exhaustion: 0.0,
                timer: 79,
            };
            assert_eq!(
                starving.tick(health, diff, true).starvation_damage,
                expected_dmg
            );
        }
    }

    #[test]
    fn air_supply_refills_by_four_and_drowns_at_minus_twenty() {
        assert_eq!(step_air_supply(290, false), (294, 0.0));
        assert_eq!(step_air_supply(298, false), (300, 0.0));
        assert_eq!(step_air_supply(0, true), (-1, 0.0));
        assert_eq!(step_air_supply(-19, true), (0, 2.0));
    }

    #[test]
    fn fall_distance_accumulates_resets_in_water_and_matches_horizon_damage() {
        let (d, land) = advance_fall_distance(0.0, -2.0, false, false);
        assert_eq!((d, land), (2.0, None));
        let (d, land) = advance_fall_distance(d, 0.5, false, false);
        assert_eq!((d, land), (2.0, None));
        let (d, land) = advance_fall_distance(d, -2.0, true, false);
        assert_eq!((d, land), (0.0, Some(4.0)));
        assert_eq!(calculate_fall_damage(3.0), 0.0);
        assert_eq!(calculate_fall_damage(4.0), 1.0);
        assert_eq!(calculate_fall_damage(3.999_999_5), 1.0);
        assert_eq!(advance_fall_distance(5.0, -1.0, false, true), (0.0, None));
        assert_eq!(health_to_wire(0.1), 1);
        assert_eq!(health_to_wire(0.0), 0);
        assert_eq!(health_to_wire(19.2), 20);
        assert_eq!(resolve_health(19.2, 20), 19.2);
        assert_eq!(resolve_health(19.2, 10), 10.0);
        assert_eq!(resolve_health(0.0, 20), 20.0);
    }

    #[test]
    fn movement_exhaustion_and_rotten_flesh_match_horizon() {
        assert_eq!(food_properties(ITEM_ROTTEN_FLESH).unwrap().saturation, 0.8);
        assert_eq!(
            movement_exhaustion(MovementExhaustionInput {
                pre_pos: [0.0; 3],
                post_pos: [1.0, 0.0, 0.0],
                swimming: false,
                eye_in_water: false,
                in_water: false,
                on_ground: true,
                sprinting: true,
                jumped_dry: false,
            }),
            0.1f32 * 100.0 * 0.01
        );
        assert_eq!(
            movement_exhaustion(MovementExhaustionInput {
                pre_pos: [0.0; 3],
                post_pos: [0.0; 3],
                swimming: false,
                eye_in_water: false,
                in_water: false,
                on_ground: true,
                sprinting: true,
                jumped_dry: true,
            }),
            0.2
        );
        assert_eq!(
            movement_exhaustion(MovementExhaustionInput {
                pre_pos: [0.0; 3],
                post_pos: [1.0, 0.0, 0.0],
                swimming: false,
                eye_in_water: false,
                in_water: true,
                on_ground: false,
                sprinting: false,
                jumped_dry: false,
            }),
            0.01f32 * 100.0 * 0.01
        );
    }
}
