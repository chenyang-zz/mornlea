//! Pure Horizon `5c0aadc` hostile mob despawn evaluator (`crates/horizon-client/src/mobs/ai.rs::check_despawn`).

use super::splitmix64;

const INSTANT_DESPAWN_DISTANCE_SQ: f32 = 128.0 * 128.0;
const NO_DESPAWN_DISTANCE_SQ: f32 = 32.0 * 32.0;
const IDLE_DESPAWN_MIN_TICKS: u16 = 600;
const IDLE_DESPAWN_DENOMINATOR: u64 = 800;
const DESPAWN_SALT: u64 = 0x484F_5354_4445_5350;

/// Result of evaluating one hostile mob's Horizon despawn check.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DespawnDecision {
    Keep { next_no_action_ticks: u16 },
    Despawn,
}

/// Evaluates Horizon `Mob.checkDespawn` for a removable hostile mob.
#[allow(dead_code)]
pub(crate) fn evaluate_hostile_despawn(
    peaceful: bool,
    nearest_player_dist_sq_3d: Option<f32>,
    no_action_ticks: u16,
    seed: i64,
    tick: u64,
    id: u64,
) -> DespawnDecision {
    if peaceful {
        return DespawnDecision::Despawn;
    }
    let Some(dist_sq) = nearest_player_dist_sq_3d else {
        return DespawnDecision::Keep {
            next_no_action_ticks: no_action_ticks.saturating_add(1),
        };
    };
    if dist_sq > INSTANT_DESPAWN_DISTANCE_SQ {
        return DespawnDecision::Despawn;
    }
    if dist_sq < NO_DESPAWN_DISTANCE_SQ {
        return DespawnDecision::Keep {
            next_no_action_ticks: 0,
        };
    }
    let next = no_action_ticks.saturating_add(1);
    let roll = splitmix64(splitmix64(splitmix64((seed as u64) ^ DESPAWN_SALT) ^ tick) ^ id);
    if next > IDLE_DESPAWN_MIN_TICKS && roll.is_multiple_of(IDLE_DESPAWN_DENOMINATOR) {
        DespawnDecision::Despawn
    } else {
        DespawnDecision::Keep {
            next_no_action_ticks: next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_tick_matching(seed: i64, id: u64, want_hit: bool) -> u64 {
        (0..100_000u64)
            .find(|&tick| {
                let roll =
                    splitmix64(splitmix64(splitmix64((seed as u64) ^ DESPAWN_SALT) ^ tick) ^ id);
                roll.is_multiple_of(IDLE_DESPAWN_DENOMINATOR) == want_hit
            })
            .expect("matching despawn roll")
    }

    #[test]
    fn peaceful_always_despawns() {
        assert_eq!(
            evaluate_hostile_despawn(true, Some(0.0), 0, 1, 0, 7),
            DespawnDecision::Despawn
        );
        assert_eq!(
            evaluate_hostile_despawn(true, None, 0, 1, 0, 7),
            DespawnDecision::Despawn
        );
    }

    #[test]
    fn no_player_keeps_and_saturates_counter() {
        assert_eq!(
            evaluate_hostile_despawn(false, None, 10, 1, 5, 7),
            DespawnDecision::Keep {
                next_no_action_ticks: 11,
            }
        );
        assert_eq!(
            evaluate_hostile_despawn(false, None, u16::MAX, 1, 5, 7),
            DespawnDecision::Keep {
                next_no_action_ticks: u16::MAX,
            }
        );
    }

    #[test]
    fn instant_despawn_and_reset_distance_boundaries() {
        // Strictly above 128 blocks despawns immediately; exact 128 stays in idle range.
        assert_eq!(
            evaluate_hostile_despawn(false, Some(128.0 * 128.0 + 0.1), 0, 1, 0, 7),
            DespawnDecision::Despawn
        );
        assert_eq!(
            evaluate_hostile_despawn(false, Some(128.0 * 128.0), 10, 1, 0, 7),
            DespawnDecision::Keep {
                next_no_action_ticks: 11,
            }
        );

        // Strictly under 32 blocks resets no_action_ticks; exact 32 increments.
        assert_eq!(
            evaluate_hostile_despawn(false, Some(32.0 * 32.0 - 0.1), 500, 1, 0, 7),
            DespawnDecision::Keep {
                next_no_action_ticks: 0,
            }
        );
        assert_eq!(
            evaluate_hostile_despawn(false, Some(32.0 * 32.0), 500, 1, 0, 7),
            DespawnDecision::Keep {
                next_no_action_ticks: 501,
            }
        );
    }

    #[test]
    fn idle_random_despawn_requires_over_six_hundred_ticks_and_hit_roll() {
        let seed = 42;
        let id = 99;
        let hit_tick = find_tick_matching(seed, id, true);
        let miss_tick = find_tick_matching(seed, id, false);
        let mid_dist = Some(64.0 * 64.0);

        // 599 -> next = 600 is not > 600, so even a hitting roll keeps the mob.
        assert_eq!(
            evaluate_hostile_despawn(false, mid_dist, 599, seed, hit_tick, id),
            DespawnDecision::Keep {
                next_no_action_ticks: 600,
            }
        );
        // 600 -> next = 601 > 600 despawns on hit, keeps on miss.
        assert_eq!(
            evaluate_hostile_despawn(false, mid_dist, 600, seed, hit_tick, id),
            DespawnDecision::Despawn
        );
        assert_eq!(
            evaluate_hostile_despawn(false, mid_dist, 600, seed, miss_tick, id),
            DespawnDecision::Keep {
                next_no_action_ticks: 601,
            }
        );
        assert_eq!(
            evaluate_hostile_despawn(false, mid_dist, u16::MAX, seed, miss_tick, id),
            DespawnDecision::Keep {
                next_no_action_ticks: u16::MAX,
            }
        );
    }
}
