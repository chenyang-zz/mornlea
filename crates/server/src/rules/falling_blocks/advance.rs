use std::convert::Infallible;

use domain::{BlockPos, Dimension, FiniteVec3};
use engine::native::collision::resolve_box_move_world;
use engine::native::contracts::collision::{CellBoxes, CollisionWorld};

use super::impact::{apply_anvil_wear, apply_landing_impact_damage};
use super::landing::{LandingOutcome, settle_landing, settle_timeout};
use super::schedule::GravitySchedule;
use super::spawn::{chunk_key, drain_due_schedule};
use crate::core::contracts::{
    FallingBlockRecord, PhaseReport, RuleEffect, ServerError, SessionKey,
};
use crate::core::state::{AuthorityCollisionReader, AuthorityReadView, TickContext};

const GRAVITY_ACCEL: f32 = 0.04;
const AIR_DRAG: f32 = 0.98;
const BOX_SIZE: f64 = 0.98;
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;

pub struct FallingBlockOutcome {
    pub report: PhaseReport,
    pub damaged_players: Vec<SessionKey>,
}

struct VoidPassThroughCollisionWorld<'a> {
    inner: AuthorityCollisionReader<'a>,
}

impl<'a> VoidPassThroughCollisionWorld<'a> {
    fn new(view: &'a AuthorityReadView<'a>, dimension: Dimension) -> Self {
        Self {
            inner: AuthorityCollisionReader::new(view, dimension),
        }
    }
}

impl CollisionWorld for VoidPassThroughCollisionWorld<'_> {
    type Error = Infallible;

    fn cell(&mut self, pos: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error> {
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&pos[1]) {
            return Ok(CellBoxes::Empty);
        }
        self.inner.cell(pos)
    }

    fn section_is_empty(&mut self, chunk: [i32; 2], section_y: i32) -> bool {
        if !(0..24).contains(&(section_y + 4)) {
            return true;
        }
        self.inner.section_is_empty(chunk, section_y)
    }
}

fn sort_bottom_up_for_settlement(records: &mut [FallingBlockRecord]) {
    records.sort_by(|a, b| {
        a.dimension
            .cmp(&b.dimension)
            .then_with(|| a.position.get()[1].total_cmp(&b.position.get()[1]))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn step_active_records(
    ctx: &mut TickContext<'_>,
    tick: u64,
    damaged_players: &mut Vec<SessionKey>,
) -> Result<(usize, usize, usize), ServerError> {
    let mut records = ctx.read().falling_blocks().to_vec();
    if records.is_empty() {
        return Ok((0, 0, 0));
    }
    sort_bottom_up_for_settlement(&mut records);

    let examined = records.len();
    let mut applied = 0usize;
    let mut deferred = 0usize;
    for before in records {
        let step_result = {
            let view = ctx.read();
            let prev_pos = before.position.get();
            let col_pos = BlockPos::new(prev_pos[0].floor() as i32, 0, prev_pos[2].floor() as i32);
            if !view.ready_chunk(chunk_key(before.dimension, col_pos)) {
                continue;
            }
            let mut vel = before.velocity.get();
            vel[1] -= GRAVITY_ACCEL;
            let vel_before_len_sq = vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2];

            let mut collision_world = VoidPassThroughCollisionWorld::new(&view, before.dimension);
            let res =
                resolve_box_move_world(&mut collision_world, prev_pos, vel, BOX_SIZE, BOX_SIZE)
                    .map_err(|_| ServerError::Internal {
                        invariant: "falling block collision sweep",
                    })?;
            let next_pos = res.position;
            let on_ground = res.on_ground;
            for axis in 0..3 {
                if res.clipped[axis] {
                    vel[axis] = 0.0;
                }
            }
            let moved_y = next_pos[1] - prev_pos[1];
            let next_cell = BlockPos::new(
                next_pos[0].floor() as i32,
                next_pos[1].floor() as i32,
                next_pos[2].floor() as i32,
            );
            let prev_y = prev_pos[1].floor() as i32;
            let next_y = next_cell.y();

            let entered_water = if moved_y < 0.0 && prev_y >= next_y {
                (next_y..=prev_y).any(|y| {
                    (WORLD_MIN_Y..WORLD_MAX_Y).contains(&y)
                        && view
                            .block(
                                before.dimension,
                                BlockPos::new(next_cell.x(), y, next_cell.z()),
                            )
                            .is_some_and(world::is_water)
                })
            } else {
                (WORLD_MIN_Y..WORLD_MAX_Y).contains(&next_cell.y())
                    && view
                        .block(before.dimension, next_cell)
                        .is_some_and(world::is_water)
            };
            let fall_distance = if entered_water {
                0.0
            } else if moved_y < 0.0 {
                before.fall_distance + (-moved_y)
            } else {
                before.fall_distance
            };

            let mut landing_pos = next_cell;
            let mut stuck_in_water = false;
            if world::concrete_solid_block(before.block_state).is_some() {
                if vel_before_len_sq > 1.0 && prev_y >= next_y {
                    for y in (next_y..=prev_y).rev() {
                        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&y) {
                            continue;
                        }
                        let candidate = BlockPos::new(landing_pos.x(), y, landing_pos.z());
                        if view
                            .block(before.dimension, candidate)
                            .is_some_and(world::is_water_source)
                        {
                            landing_pos = candidate;
                            stuck_in_water = true;
                            break;
                        }
                    }
                }
                if !stuck_in_water
                    && (WORLD_MIN_Y..WORLD_MAX_Y).contains(&landing_pos.y())
                    && view
                        .block(before.dimension, landing_pos)
                        .is_some_and(world::is_water)
                {
                    stuck_in_water = true;
                }
            }
            (
                next_pos,
                vel,
                on_ground,
                fall_distance,
                landing_pos,
                stuck_in_water,
            )
        };

        let (next_pos, vel, on_ground, fall_distance, landing_pos, stuck_in_water) = step_result;
        let mut updated = before.clone();
        updated.age = before.age.saturating_add(1);
        updated.position = FiniteVec3::try_new(next_pos).map_err(|_| ServerError::Internal {
            invariant: "falling block finite position",
        })?;
        updated.velocity = FiniteVec3::try_new(vel).map_err(|_| ServerError::Internal {
            invariant: "falling block finite velocity",
        })?;
        updated.fall_distance = fall_distance;

        if on_ground
            && fall_distance > 0.0
            && let Some(steps) = apply_landing_impact_damage(
                ctx,
                &updated,
                next_pos,
                fall_distance,
                damaged_players,
            )?
        {
            apply_anvil_wear(ctx, tick, &mut updated, steps);
        }

        let outside = landing_pos.y() <= WORLD_MIN_Y || landing_pos.y() >= WORLD_MAX_Y;
        if !on_ground && !stuck_in_water && (updated.age > 600 || (updated.age > 100 && outside)) {
            match settle_timeout(ctx, tick, &before, &updated, landing_pos)? {
                LandingOutcome::Settled => applied += 1,
                LandingOutcome::Deferred => deferred += 1,
            }
            continue;
        }

        if on_ground || stuck_in_water {
            match settle_landing(ctx, tick, &before, &updated, landing_pos, stuck_in_water)? {
                LandingOutcome::Settled => applied += 1,
                LandingOutcome::Deferred => deferred += 1,
            }
            continue;
        }

        let dragged = [vel[0] * AIR_DRAG, vel[1] * AIR_DRAG, vel[2] * AIR_DRAG];
        updated.velocity = FiniteVec3::try_new(dragged).map_err(|_| ServerError::Internal {
            invariant: "falling block dragged velocity",
        })?;
        ctx.stage(RuleEffect::FallingBlock {
            before: Some(before),
            after: Some(updated),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "falling block step stage",
        })?;
        applied += 1;
    }
    Ok((examined, applied, deferred))
}

/// Drains due gravity schedule entries and steps all active falling blocks.
pub fn advance(
    ctx: &mut TickContext<'_>,
    tick: u64,
    schedule: &mut GravitySchedule,
) -> Result<FallingBlockOutcome, ServerError> {
    let mut damaged_players = Vec::new();
    let (sched_examined, sched_applied) = drain_due_schedule(ctx, tick, schedule)?;
    let (step_examined, step_applied, step_deferred) =
        step_active_records(ctx, tick, &mut damaged_players)?;
    damaged_players.sort_unstable();
    damaged_players.dedup();
    Ok(FallingBlockOutcome {
        report: PhaseReport {
            examined: sched_examined + step_examined,
            applied: sched_applied + step_applied,
            carried: schedule.len() + step_deferred,
            rejected: 0,
        },
        damaged_players,
    })
}
