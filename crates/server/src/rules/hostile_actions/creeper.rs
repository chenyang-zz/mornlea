use domain::{Dimension, HostileId, SurvivalState, SurvivalStateParts};
use world::BlockInteraction;

use super::shots::{hostile_aux, runtime_for};
use super::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, AuthorityReadView, HostileKind,
    RuleEffect, ServerError, TickContext, checked_floor, line_of_sight,
};
use crate::core::contracts::SessionKey;
use crate::rules::explosions::{ExplosionSource, ExplosionSpec, explode};
use crate::rules::hostile_actors::PlayerFact;
use crate::rules::mobs::distance_sq_3d;

const CREEPER_SWELL_START_DIST_SQ: f32 = 9.0;
const CREEPER_SWELL_STOP_DIST_SQ: f32 = 49.0;
const CREEPER_MAX_SWELL: i16 = 30;
const CREEPER_RADIUS: f32 = 3.0;
const CHARGED_CREEPER_RADIUS: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct CreeperSwellUpdate {
    pub(super) key: ActorKey,
    pub(super) swell: i16,
    pub(super) swell_dir: i8,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CreeperDetonation {
    pub(super) key: ActorKey,
    pub(super) id: HostileId,
    pub(super) dimension: Dimension,
    pub(super) center: [f64; 3],
    pub(super) radius: f32,
}

pub(super) enum CreeperDecision {
    Unchanged,
    Update(CreeperSwellUpdate),
    Detonate(CreeperDetonation),
}

pub(super) fn evaluate_creeper(
    view: &AuthorityReadView<'_>,
    key: ActorKey,
    dimension: Dimension,
    body: &storage::HostileMob,
    target: Option<&PlayerFact>,
    player_eye_height: f32,
) -> Result<CreeperDecision, ServerError> {
    let aux = hostile_aux(view, key, body);
    let profile = HostileKind::Creeper.profile();

    let sees = if let Some(target) = target {
        let eye = [
            body.position[0],
            body.position[1] + profile.eye_height,
            body.position[2],
        ];
        let target_eye_h = crate::core::actor_motion::actor_eye_height(
            view,
            ActorKey::Player(target.session),
            player_eye_height,
        );
        let target_eye = [
            target.position[0],
            target.position[1] + target_eye_h,
            target.position[2],
        ];
        for component in eye.into_iter().chain(target_eye) {
            checked_floor(component)?;
        }
        let delta_sq = distance_sq_3d(eye, target_eye);
        if delta_sq < 1.0e-6 {
            true
        } else {
            line_of_sight(view, dimension, eye, target_eye)?
        }
    } else {
        false
    };

    let next_dir = if aux.ignited {
        1
    } else if aux.swell > 0 || aux.swell_dir > 0 {
        match target {
            Some(target)
                if distance_sq_3d(body.position, target.position) <= CREEPER_SWELL_STOP_DIST_SQ
                    && sees =>
            {
                1
            }
            _ => -1,
        }
    } else {
        match target {
            Some(target)
                if distance_sq_3d(body.position, target.position) < CREEPER_SWELL_START_DIST_SQ
                    && sees =>
            {
                1
            }
            _ => -1,
        }
    };

    let next_swell = (aux.swell + i16::from(next_dir)).max(0);
    if next_swell >= CREEPER_MAX_SWELL {
        let id = HostileId::try_new(body.id).map_err(|_| ServerError::Internal {
            invariant: "creeper detonation id",
        })?;
        let radius = if aux.charged {
            CHARGED_CREEPER_RADIUS
        } else {
            CREEPER_RADIUS
        };
        return Ok(CreeperDecision::Detonate(CreeperDetonation {
            key,
            id,
            dimension,
            center: body.position.map(f64::from),
            radius,
        }));
    }

    if (next_swell, next_dir) != (aux.swell, aux.swell_dir) {
        Ok(CreeperDecision::Update(CreeperSwellUpdate {
            key,
            swell: next_swell,
            swell_dir: next_dir,
        }))
    } else {
        Ok(CreeperDecision::Unchanged)
    }
}

pub(super) fn apply_swell_update(
    ctx: &mut TickContext<'_>,
    update: CreeperSwellUpdate,
) -> Result<(), ServerError> {
    let runtime = {
        let view = ctx.read();
        let Some(record) = view.actor(update.key) else {
            return Ok(());
        };
        if record.lifecycle != ActorLifecycle::Active {
            return Ok(());
        }
        let ActorBody::Hostile(body) = &record.body else {
            return Ok(());
        };
        if HostileKind::from_wire(body.kind) != Some(HostileKind::Creeper) || body.health <= 0.0 {
            return Ok(());
        }
        let mut rt = runtime_for(&view, update.key, body);
        if let ActorAux::Hostile(aux) = &mut rt.aux {
            aux.swell = update.swell;
            aux.swell_dir = update.swell_dir;
        }
        rt
    };
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "creeper swell staging",
        })
}

pub(super) fn settle_detonation(
    ctx: &mut TickContext<'_>,
    detonation: CreeperDetonation,
    damaged_players: &mut Vec<SessionKey>,
) -> Result<bool, ServerError> {
    let dead_actor = {
        let view = ctx.read();
        let Some(record) = view.actor(detonation.key) else {
            return Ok(false);
        };
        if record.lifecycle != ActorLifecycle::Active {
            return Ok(false);
        }
        let ActorBody::Hostile(body) = &record.body else {
            return Ok(false);
        };
        if HostileKind::from_wire(body.kind) != Some(HostileKind::Creeper) || body.health <= 0.0 {
            return Ok(false);
        }
        let mut dead_body = body.clone();
        dead_body.health = 0.0;
        let survival = SurvivalState::try_new(SurvivalStateParts {
            health: 0,
            oxygen: record.survival.oxygen(),
            hunger: record.survival.hunger(),
            saturation_zero: record.survival.saturation_zero(),
            armor_points: record.survival.armor_points(),
            attack_ticker: record.survival.attack_ticker(),
            freeze_ticks: record.survival.freeze_ticks(),
        })
        .map_err(|_| ServerError::Internal {
            invariant: "creeper detonation survival",
        })?;
        ActorRecord::try_new(
            record.key,
            ActorLifecycle::Dead,
            record.dimension,
            record.motion,
            record.look,
            survival,
            ActorBody::Hostile(dead_body),
        )
        .map_err(|_| ServerError::Internal {
            invariant: "creeper detonation actor",
        })?
    };

    ctx.stage(RuleEffect::Actor(dead_actor))
        .map_err(|_| ServerError::Internal {
            invariant: "creeper detonation self-destruct stage",
        })?;
    let outcome = explode(
        ctx,
        ExplosionSpec {
            dimension: detonation.dimension,
            center: detonation.center,
            radius: detonation.radius,
            interaction: BlockInteraction::DestroyWithDecay,
            fire: false,
            source: ExplosionSource::Creeper { id: detonation.id },
        },
    )?;
    damaged_players.extend(outcome.damaged_players);
    Ok(true)
}
