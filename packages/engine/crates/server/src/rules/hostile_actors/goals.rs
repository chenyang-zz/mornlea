use world::block_support::{SupportFace, SupportType, is_face_sturdy};

use super::*;

const FLEE_SUN_SALT: u64 = 0x464C_4545_5355_4E21;
const STROLL_SALT: u64 = 0x5354_524F_4C4C_2121;
const LOOK_SALT: u64 = 0x4C4F_4F4B_4152_4F55;
const LOOK_AT_PLAYER_RANGE: f32 = 8.0;
const STROLL_MAX_NO_ACTION_TICKS: u16 = 100;
const STROLL_INTERVAL: u64 = 120;
const LOOK_ROLL_DENOMINATOR: u64 = 50;

/// Horizon `FleeSun::hide_pos` (`goals.rs:2659-2672`): try up to 10 deterministic
/// offsets in `dx in -10..=10, dy in -3..=3, dz in -10..=10` for an observed dry
/// standable cell that cannot see the sky.
pub(super) fn pick_flee_sun_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    feet: BlockPos,
    seed: i64,
    now: u64,
    id: u64,
) -> Option<BlockPos> {
    let mut hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ FLEE_SUN_SALT) ^ now) ^ id);
    for _ in 0..10 {
        let dx = (hash % 21) as i32 - 10;
        hash = splitmix64(hash);
        let dy = (hash % 7) as i32 - 3;
        hash = splitmix64(hash);
        let dz = (hash % 21) as i32 - 10;
        hash = splitmix64(hash);
        let Some(cx) = feet.x().checked_add(dx) else {
            continue;
        };
        let Some(cy) = feet.y().checked_add(dy) else {
            continue;
        };
        let Some(cz) = feet.z().checked_add(dz) else {
            continue;
        };
        if !(WORLD_MIN_Y + 1..WORLD_MAX_Y - 1).contains(&cy) {
            continue;
        }
        let candidate = BlockPos::new(cx, cy, cz);
        if is_dry_standable(view, dimension, candidate) && !can_see_sky(view, dimension, candidate)
        {
            return Some(candidate);
        }
    }
    None
}

/// Horizon `Stroll::avoiding_water` (`goals/stroll.rs`): when `no_action_ticks < 100`
/// and a `1/120` roll hits, pick a dry standable cell within `±10` horiz / `±7` vert.
pub(super) fn pick_stroll_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    feet: BlockPos,
    no_action_ticks: u16,
    seed: i64,
    now: u64,
    id: u64,
) -> Option<BlockPos> {
    if no_action_ticks >= STROLL_MAX_NO_ACTION_TICKS {
        return None;
    }
    let mut hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ STROLL_SALT) ^ now) ^ id);
    if !hash.is_multiple_of(STROLL_INTERVAL) {
        return None;
    }
    for _ in 0..10 {
        hash = splitmix64(hash);
        let dx = (hash % 21) as i32 - 10;
        hash = splitmix64(hash);
        let dy = (hash % 15) as i32 - 7;
        hash = splitmix64(hash);
        let dz = (hash % 21) as i32 - 10;
        if dx == 0 && dy == 0 && dz == 0 {
            continue;
        }
        let Some(cx) = feet.x().checked_add(dx) else {
            continue;
        };
        let Some(cy) = feet.y().checked_add(dy) else {
            continue;
        };
        let Some(cz) = feet.z().checked_add(dz) else {
            continue;
        };
        if !(WORLD_MIN_Y + 1..WORLD_MAX_Y - 1).contains(&cy) {
            continue;
        }
        let candidate = BlockPos::new(cx, cy, cz);
        if is_dry_standable(view, dimension, candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Idle `LookAtPlayer(8.0)` / `RandomLookAround` yaw selection when standing still.
pub(super) fn idle_look_yaw(
    players: &[PlayerFact],
    entry: &mut HostileEntry,
    seed: i64,
    now: u64,
) -> Option<f32> {
    if let Some(player) = nearest_look_player(
        players,
        entry.dimension,
        entry.body.position,
        LOOK_AT_PLAYER_RANGE,
    ) {
        if entry.aux.look_ticks != 0 {
            entry.aux.look_ticks = 0;
            entry.dirty = true;
        }
        return yaw_toward(entry.body.position, player.position);
    }
    if entry.aux.look_ticks > 0 {
        entry.aux.look_ticks -= 1;
        entry.dirty = true;
        return Some(entry.aux.look_yaw);
    }
    let hash = splitmix64(splitmix64(splitmix64((seed as u64) ^ LOOK_SALT) ^ now) ^ entry.id());
    if hash.is_multiple_of(LOOK_ROLL_DENOMINATOR) {
        let next = splitmix64(hash);
        entry.aux.look_ticks = 20 + (next % 20) as u16;
        entry.aux.look_yaw = normalize_yaw(roll_f32(splitmix64(next)) * std::f32::consts::TAU);
        entry.dirty = true;
        return Some(entry.aux.look_yaw);
    }
    None
}

fn is_dry_standable(view: &AuthorityReadView<'_>, dimension: Dimension, pos: BlockPos) -> bool {
    let Some(below) = view.block(dimension, BlockPos::new(pos.x(), pos.y() - 1, pos.z())) else {
        return false;
    };
    let Some(feet) = view.block(dimension, pos) else {
        return false;
    };
    let Some(head) = view.block(dimension, BlockPos::new(pos.x(), pos.y() + 1, pos.z())) else {
        return false;
    };
    !world::is_water(below)
        && is_face_sturdy(below, || None, SupportFace::Up, SupportType::Full)
        && is_valid_mob_spawn_clearance(feet)
        && is_valid_mob_spawn_clearance(head)
}
