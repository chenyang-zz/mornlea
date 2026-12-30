use domain::{ChunkPos, PrimedTntId};
use world::BlockInteraction;

use super::entities::{add_finite_velocity, distance_3d};
use super::rays::seen_percent;
use super::{ExplosionSource, ExplosionSpec};
use crate::core::contracts::{ChunkKey, DropRecord, RuleEffect, ServerError};
use crate::core::state::TickContext;
use crate::rules::combat;

const TNT_HALF_WIDTH: f64 = 0.49;
const TNT_HEIGHT: f64 = 0.98;
const TNT_EYE_HEIGHT: f64 = 0.15;
const ITEM_ENTITY_MAX_HEALTH: f32 = 5.0;

pub(super) fn push_primed_tnts(
    ctx: &mut TickContext<'_>,
    spec: &ExplosionSpec,
) -> Result<(), ServerError> {
    let diameter = f64::from(spec.radius * 2.0);
    let self_id = match spec.source {
        ExplosionSource::PrimedTnt { id, .. } => Some(id),
        _ => None,
    };
    let mut ids: Vec<PrimedTntId> = ctx
        .read()
        .primed_tnts()
        .iter()
        .filter(|record| record.dimension == spec.dimension && Some(record.id) != self_id)
        .map(|record| record.id)
        .collect();
    ids.sort_unstable();

    for id in ids {
        let update = {
            let view = ctx.read();
            let Some(before) = view
                .primed_tnts()
                .iter()
                .find(|record| record.id == id)
                .cloned()
            else {
                continue;
            };
            let pos = before.position.get().map(f64::from);
            let dist = distance_3d(spec.center, pos);
            if dist > diameter {
                continue;
            }
            let min = [pos[0] - TNT_HALF_WIDTH, pos[1], pos[2] - TNT_HALF_WIDTH];
            let max = [
                pos[0] + TNT_HALF_WIDTH,
                pos[1] + TNT_HEIGHT,
                pos[2] + TNT_HALF_WIDTH,
            ];
            let exposure = seen_percent(&view, spec.dimension, spec.center, min, max);
            let Some(impact) = world::explosion_impact(dist, spec.radius, exposure) else {
                continue;
            };
            let eye = [pos[0], pos[1] + TNT_EYE_HEIGHT, pos[2]];
            let kb = world::explosion_knockback(spec.center, eye, impact);
            let Some(next_vel) = add_finite_velocity(before.velocity.get(), kb) else {
                continue;
            };
            if next_vel == before.velocity {
                continue;
            }
            let mut after = before.clone();
            after.velocity = next_vel;
            (before, after)
        };
        ctx.stage(RuleEffect::PrimedTnt {
            before: Some(update.0),
            after: Some(update.1),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "explosion primed tnt push stage",
        })?;
    }
    Ok(())
}

pub(super) fn destroy_drops_in_reach(ctx: &mut TickContext<'_>, spec: &ExplosionSpec) {
    if spec.interaction == BlockInteraction::Keep {
        return;
    }
    let diameter = f64::from(spec.radius * 2.0);
    let min_cx = ((spec.center[0] - diameter).floor() as i32) >> 4;
    let max_cx = ((spec.center[0] + diameter).floor() as i32) >> 4;
    let min_cz = ((spec.center[2] - diameter).floor() as i32) >> 4;
    let max_cz = ((spec.center[2] + diameter).floor() as i32) >> 4;

    let victims: Vec<DropRecord> = {
        let view = ctx.read();
        let mut found = Vec::new();
        for cx in min_cx..=max_cx {
            for cz in min_cz..=max_cz {
                let key = ChunkKey {
                    dimension: spec.dimension,
                    pos: ChunkPos::new(cx, cz),
                };
                if !view.ready_chunk(key) {
                    continue;
                }
                for record in view.drops(key) {
                    let pos = record.position.get().map(f64::from);
                    let dist = distance_3d(spec.center, pos);
                    if dist > diameter {
                        continue;
                    }
                    let hw = f64::from(combat::DROP_HALF_WIDTH);
                    let h = f64::from(combat::DROP_HEIGHT);
                    let min = [pos[0] - hw, pos[1], pos[2] - hw];
                    let max = [pos[0] + hw, pos[1] + h, pos[2] + hw];
                    let exposure = seen_percent(&view, spec.dimension, spec.center, min, max);
                    let Some(impact) = world::explosion_impact(dist, spec.radius, exposure) else {
                        continue;
                    };
                    if world::explosion_damage(impact, spec.radius) >= ITEM_ENTITY_MAX_HEALTH {
                        found.push(record.clone());
                    }
                }
            }
        }
        found
    };

    for drop in victims {
        let _ = ctx.stage(RuleEffect::DropPatch {
            before: drop,
            after: None,
        });
    }
}
