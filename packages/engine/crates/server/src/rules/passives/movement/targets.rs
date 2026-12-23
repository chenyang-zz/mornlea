use super::*;

const PANIC_TARGET_SALT: u64 = 0x434F_5750_414E_4943;
const STROLL_TARGET_SALT: u64 = 0x434F_5753_5452_5447;
const TEMPT_RADIUS_SQ: f32 = 10.0 * 10.0;
const LOOK_AT_PLAYER_RADIUS_SQ: f32 = 6.0 * 6.0;

/// Online player snapshot collected once per passive phase and shared across
/// spawn admission, no-action tracking, temptation, and idle look-at queries.
#[derive(Clone, Copy, Debug)]
pub(in crate::rules::passives) struct PassivePlayerFact {
    pub(in crate::rules::passives) session: SessionKey,
    pub(in crate::rules::passives) dimension: Dimension,
    pub(in crate::rules::passives) position: [f32; 3],
    pub(in crate::rules::passives) alive: bool,
    pub(in crate::rules::passives) holding_wheat: bool,
}

/// Collects online players once in ascending session order.
pub(in crate::rules::passives) fn collect_passive_players(
    view: &AuthorityReadView<'_>,
) -> Vec<PassivePlayerFact> {
    let mut players: Vec<PassivePlayerFact> = view
        .online_players()
        .filter_map(|actor| {
            let ActorKey::Player(session) = actor.key else {
                return None;
            };
            let holding_wheat = view.inventory(actor.key).is_some_and(|inventory| {
                inventory.slots[usize::from(inventory.selected.get())].item == ITEM_WHEAT
            });
            Some(PassivePlayerFact {
                session,
                dimension: actor.dimension,
                position: actor.motion.position().get(),
                alive: actor.survival.health() != 0,
                holding_wheat,
            })
        })
        .collect();
    players.sort_by_key(|player| player.session);
    players
}

/// Minimum 3D squared distance to any active same-dimension player.
pub(super) fn nearest_player_dist_sq_3d(
    players: &[PassivePlayerFact],
    dimension: Dimension,
    position: [f32; 3],
) -> Option<f32> {
    let mut best: Option<f32> = None;
    for player in players {
        if player.dimension != dimension {
            continue;
        }
        let dist_sq = distance_sq_3d(position, player.position);
        best = Some(match best {
            Some(current) if current <= dist_sq => current,
            _ => dist_sq,
        });
    }
    best
}

/// Nearest alive same-dimension player holding wheat within 10.0 blocks (3D),
/// breaking ties by ascending `SessionKey`.
pub(super) fn tempt_target(
    players: &[PassivePlayerFact],
    dimension: Dimension,
    position: [f32; 3],
) -> Option<([f32; 3], f32)> {
    let mut best: Option<([f32; 3], f32)> = None;
    for player in players {
        if !player.alive || !player.holding_wheat || player.dimension != dimension {
            continue;
        }
        let dist_sq = distance_sq_3d(position, player.position);
        if dist_sq > TEMPT_RADIUS_SQ {
            continue;
        }
        if best.is_some_and(|(_, best_sq)| dist_sq >= best_sq) {
            continue;
        }
        best = Some((player.position, dist_sq));
    }
    best
}

/// Nearest alive same-dimension player within 6.0 blocks (3D) for `LookAtPlayer(6.0)`,
/// breaking ties by ascending `SessionKey`.
pub(super) fn look_at_player_target(
    players: &[PassivePlayerFact],
    dimension: Dimension,
    position: [f32; 3],
) -> Option<[f32; 3]> {
    let mut best: Option<([f32; 3], f32)> = None;
    for player in players {
        if !player.alive || player.dimension != dimension {
            continue;
        }
        let dist_sq = distance_sq_3d(position, player.position);
        if dist_sq > LOOK_AT_PLAYER_RADIUS_SQ {
            continue;
        }
        if best.is_some_and(|(_, best_sq)| dist_sq >= best_sq) {
            continue;
        }
        best = Some((player.position, dist_sq));
    }
    best.map(|(pos, _)| pos)
}

/// Horizon `Panic` (`default_random_pos(5, 4)`): deterministic standable cell
/// within `dx in -5..=5, dy in -4..=4, dz in -5..=5`.
pub(super) fn pick_panic_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    feet: BlockPos,
    seed: i64,
    now: u64,
    id: u64,
) -> Option<BlockPos> {
    pick_random_standable(
        view,
        dimension,
        feet,
        5,
        4,
        false,
        splitmix64(splitmix64(splitmix64((seed as u64) ^ PANIC_TARGET_SALT) ^ now) ^ id),
    )
}

/// Horizon `Stroll::avoiding_water` (`land_random_pos(10, 7)`): deterministic dry
/// standable cell within `dx in -10..=10, dy in -7..=7, dz in -10..=10`.
pub(super) fn pick_stroll_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    feet: BlockPos,
    seed: i64,
    now: u64,
    id: u64,
) -> Option<BlockPos> {
    pick_random_standable(
        view,
        dimension,
        feet,
        10,
        7,
        true,
        splitmix64(splitmix64(splitmix64((seed as u64) ^ STROLL_TARGET_SALT) ^ now) ^ id),
    )
}

fn pick_random_standable(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    feet: BlockPos,
    horiz_radius: i32,
    vert_radius: i32,
    avoid_water: bool,
    mut hash: u64,
) -> Option<BlockPos> {
    let horiz_span = (2 * horiz_radius + 1) as u64;
    let vert_span = (2 * vert_radius + 1) as u64;
    let min_y = feet.y().saturating_sub(vert_radius).max(WORLD_MIN_Y + 1);
    let max_y = feet.y().saturating_add(vert_radius).min(WORLD_MAX_Y - 2);
    if max_y < min_y {
        return None;
    }
    for _ in 0..10 {
        let dx = (hash % horiz_span) as i32 - horiz_radius;
        hash = splitmix64(hash);
        let dy = (hash % vert_span) as i32 - vert_radius;
        hash = splitmix64(hash);
        let dz = (hash % horiz_span) as i32 - horiz_radius;
        hash = splitmix64(hash);
        if dx == 0 && dz == 0 {
            continue;
        }
        let Some(cx) = feet.x().checked_add(dx) else {
            continue;
        };
        let Some(cz) = feet.z().checked_add(dz) else {
            continue;
        };
        let start_y = feet.y().saturating_add(dy).clamp(min_y, max_y);
        if let Some(cy) = snap_standable_y(
            view,
            dimension,
            cx,
            cz,
            feet.y(),
            start_y,
            min_y,
            max_y,
            avoid_water,
        ) {
            return Some(BlockPos::new(cx, cy, cz));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn snap_standable_y(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    x: i32,
    z: i32,
    origin_y: i32,
    start_y: i32,
    min_y: i32,
    max_y: i32,
    avoid_water: bool,
) -> Option<i32> {
    let valid = |y: i32| {
        let pos = BlockPos::new(x, y, z);
        if avoid_water {
            is_dry_standable(view, dimension, pos)
        } else {
            is_standable(view, dimension, pos)
        }
    };
    if valid(start_y) {
        return Some(start_y);
    }
    let scan_up = match view.block(dimension, BlockPos::new(x, start_y, z)) {
        Some(block) => !is_empty_collision_block(block),
        None => start_y < origin_y,
    };
    if scan_up {
        (start_y + 1..=max_y).find(|&y| valid(y))
    } else {
        (min_y..start_y).rev().find(|&y| valid(y))
    }
}

pub(super) fn is_standable(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    let Some(below) = view.block(dimension, BlockPos::new(pos.x(), pos.y() - 1, pos.z())) else {
        return false;
    };
    let Some(feet) = view.block(dimension, pos) else {
        return false;
    };
    let Some(head) = view.block(dimension, BlockPos::new(pos.x(), pos.y() + 1, pos.z())) else {
        return false;
    };
    !is_water(below)
        && is_face_sturdy(below, || None, SupportFace::Up, SupportType::Full)
        && is_empty_collision_block(feet)
        && is_empty_collision_block(head)
}

pub(super) fn is_dry_standable(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    pos: BlockPos,
) -> bool {
    let Some(below) = view.block(dimension, BlockPos::new(pos.x(), pos.y() - 1, pos.z())) else {
        return false;
    };
    let Some(feet) = view.block(dimension, pos) else {
        return false;
    };
    let Some(head) = view.block(dimension, BlockPos::new(pos.x(), pos.y() + 1, pos.z())) else {
        return false;
    };
    !is_water(below)
        && is_face_sturdy(below, || None, SupportFace::Up, SupportType::Full)
        && is_valid_mob_spawn_clearance(feet)
        && is_valid_mob_spawn_clearance(head)
}
