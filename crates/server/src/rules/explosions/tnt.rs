use std::convert::Infallible;

use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3, MAX_RESIDENT_PRIMED_TNT, PrimedTntId};
use engine::native::collision::resolve_box_move_world;
use engine::native::contracts::collision::{CellBoxes, CollisionWorld};
use world::BlockInteraction;

use super::blast::explode;
use super::{ExplosionSource, ExplosionSpec, TntStepOutcome};
use crate::core::contracts::{
    ActorKey, ChunkKey, PhaseReport, PrimedTntRecord, RuleEffect, ServerError,
};
use crate::core::state::{AuthorityCollisionReader, AuthorityReadView, TickContext};
use crate::rules::mobs::{roll_f32, splitmix64};

pub const DEFAULT_TNT_FUSE: u16 = 80;
pub const DEFAULT_TNT_POWER: f32 = 4.0;
const TNT_GRAVITY: f32 = 0.04;
const TNT_AIR_DRAG: f32 = 0.98;
const TNT_GROUND_HORIZONTAL_DRAG: f32 = 0.7;
const TNT_GROUND_BOUNCE_Y: f32 = -0.5;
const TNT_BOX_SIZE: f64 = 0.98;
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;
const TNT_ID_SALT: u64 = 0x5052_494d_4544_544e;
const TNT_VEL_SALT: u64 = 0x544e_5456_454c_4f43;
const TNT_FUSE_SALT: u64 = 0x544e_5446_5553_4531;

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

fn chunk_key(dimension: Dimension, pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn pos_mix(dimension: Dimension, pos: BlockPos) -> u64 {
    u64::from(dimension.get()).rotate_left(48)
        ^ ((pos.x() as u32 as u64) << 40)
        ^ ((pos.y() as u32 as u64) << 20)
        ^ (pos.z() as u32 as u64)
}

fn derive_tnt_id(
    view: &AuthorityReadView<'_>,
    tick: u64,
    dimension: Dimension,
    pos: BlockPos,
) -> PrimedTntId {
    let seed = view.environment().map_or(0, |env| env.seed as u64);
    let base =
        seed ^ TNT_ID_SALT ^ tick.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ pos_mix(dimension, pos);
    let mut salt = 0u64;
    loop {
        let raw = splitmix64(base ^ salt);
        if let Ok(id) = PrimedTntId::try_new(raw)
            && !view.primed_tnts().iter().any(|record| record.id == id)
        {
            return id;
        }
        salt = salt.wrapping_add(1);
    }
}

/// Spawns a primed TNT entity centered at the bottom of `pos` with Horizon's
/// initial hop velocity and either the 80-tick default or 10..=29-tick short fuse.
pub fn prime_tnt(
    ctx: &mut TickContext<'_>,
    dimension: Dimension,
    pos: BlockPos,
    short_fuse: bool,
    owner: Option<ActorKey>,
) -> Result<Option<PrimedTntRecord>, ServerError> {
    let record = {
        let view = ctx.read();
        if view.primed_tnts().len() >= MAX_RESIDENT_PRIMED_TNT {
            return Ok(None);
        }
        let tick = view.tick();
        let seed = view.environment().map_or(0, |env| env.seed as u64);
        let id = derive_tnt_id(&view, tick, dimension, pos);
        let mix = seed ^ tick ^ pos_mix(dimension, pos) ^ id.get();
        let rot = f64::from(roll_f32(splitmix64(mix ^ TNT_VEL_SALT))) * std::f64::consts::TAU;
        let velocity = FiniteVec3::try_new([
            (-rot.sin() * 0.02) as f32,
            0.2_f32,
            (-rot.cos() * 0.02) as f32,
        ])
        .map_err(|_| ServerError::Internal {
            invariant: "primed tnt initial velocity",
        })?;
        let position =
            FiniteVec3::try_new([pos.x() as f32 + 0.5, pos.y() as f32, pos.z() as f32 + 0.5])
                .map_err(|_| ServerError::Internal {
                    invariant: "primed tnt initial position",
                })?;
        let fuse = if short_fuse {
            10 + (splitmix64(mix ^ TNT_FUSE_SALT) % 20) as u16
        } else {
            DEFAULT_TNT_FUSE
        };
        PrimedTntRecord {
            id,
            dimension,
            position,
            velocity,
            fuse,
            power: DEFAULT_TNT_POWER,
            owner,
            on_ground: false,
        }
    };
    ctx.stage(RuleEffect::PrimedTnt {
        before: None,
        after: Some(record.clone()),
    })
    .map_err(|_| ServerError::Internal {
        invariant: "primed tnt spawn stage",
    })?;
    Ok(Some(record))
}

/// Advances all primed TNT present at tick start by one physics and fuse tick.
/// Chain-primed TNT created during detonation starts ticking on the next tick.
pub fn advance(ctx: &mut TickContext<'_>, _tick: u64) -> Result<TntStepOutcome, ServerError> {
    let mut ids: Vec<PrimedTntId> = ctx
        .read()
        .primed_tnts()
        .iter()
        .map(|record| record.id)
        .collect();
    if ids.is_empty() {
        return Ok(TntStepOutcome {
            report: PhaseReport {
                examined: 0,
                applied: 0,
                carried: 0,
                rejected: 0,
            },
            damaged_players: Vec::new(),
        });
    }
    ids.sort_unstable();

    let examined = ids.len();
    let mut applied = 0usize;
    let mut damaged_players = Vec::new();

    for id in ids {
        let step = {
            let view = ctx.read();
            let Some(live) = view
                .primed_tnts()
                .iter()
                .find(|record| record.id == id)
                .cloned()
            else {
                continue;
            };
            let prev_pos = live.position.get();
            let col = BlockPos::new(prev_pos[0].floor() as i32, 0, prev_pos[2].floor() as i32);
            if !view.ready_chunk(chunk_key(live.dimension, col)) {
                continue;
            }
            let mut vel = live.velocity.get();
            vel[1] -= TNT_GRAVITY;
            let mut collision_world = VoidPassThroughCollisionWorld::new(&view, live.dimension);
            let res = resolve_box_move_world(
                &mut collision_world,
                prev_pos,
                vel,
                TNT_BOX_SIZE,
                TNT_BOX_SIZE,
            )
            .map_err(|_| ServerError::Internal {
                invariant: "primed tnt collision sweep",
            })?;
            for axis in 0..3 {
                if res.clipped[axis] {
                    vel[axis] = 0.0;
                }
            }
            vel = [
                vel[0] * TNT_AIR_DRAG,
                vel[1] * TNT_AIR_DRAG,
                vel[2] * TNT_AIR_DRAG,
            ];
            if res.on_ground {
                vel[0] *= TNT_GROUND_HORIZONTAL_DRAG;
                vel[1] *= TNT_GROUND_BOUNCE_Y;
                vel[2] *= TNT_GROUND_HORIZONTAL_DRAG;
            }
            (live, res.position, vel, res.on_ground)
        };

        let (live, next_pos, vel, on_ground) = step;
        let next_fuse = live.fuse.saturating_sub(1);
        if next_fuse == 0 {
            ctx.stage(RuleEffect::PrimedTnt {
                before: Some(live.clone()),
                after: None,
            })
            .map_err(|_| ServerError::Internal {
                invariant: "primed tnt despawn stage",
            })?;
            let center = [
                f64::from(next_pos[0]),
                f64::from(next_pos[1]) + TNT_BOX_SIZE * 0.0625,
                f64::from(next_pos[2]),
            ];
            let outcome = explode(
                ctx,
                ExplosionSpec {
                    dimension: live.dimension,
                    center,
                    radius: live.power,
                    interaction: BlockInteraction::DestroyWithDecay,
                    fire: false,
                    source: ExplosionSource::PrimedTnt {
                        id,
                        owner: live.owner,
                    },
                },
            )?;
            damaged_players.extend(outcome.damaged_players);
            applied += 1;
            continue;
        }

        let Some(position) = FiniteVec3::try_new(next_pos).ok() else {
            ctx.stage(RuleEffect::PrimedTnt {
                before: Some(live),
                after: None,
            })
            .map_err(|_| ServerError::Internal {
                invariant: "primed tnt invalid position despawn",
            })?;
            applied += 1;
            continue;
        };
        let velocity = FiniteVec3::try_new(vel).unwrap_or(live.velocity);
        let updated = PrimedTntRecord {
            position,
            velocity,
            fuse: next_fuse,
            on_ground,
            ..live.clone()
        };
        ctx.stage(RuleEffect::PrimedTnt {
            before: Some(live),
            after: Some(updated),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "primed tnt step stage",
        })?;
        applied += 1;
    }

    damaged_players.sort_unstable();
    damaged_players.dedup();
    Ok(TntStepOutcome {
        report: PhaseReport {
            examined,
            applied,
            carried: ctx.read().primed_tnts().len(),
            rejected: 0,
        },
        damaged_players,
    })
}
