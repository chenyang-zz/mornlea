use domain::{BlockPos, Dimension, FiniteVec3, ProjectileKind};
use engine::native::contracts::collision::PLAYER_WIDTH as PLAYER_WIDTH_F64;

use crate::core::actor_motion::{actor_body_height, actor_eye_height, checked_floor};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, HostileAux,
    HostileMeleeAttack, HostileMeleeBatch, PhaseReport, ProjectileRecord, RuleCall, RuleEffect,
    RulePhase, ServerError, SessionKey,
};
use crate::core::interaction::{
    RayBlockMode, RayError, RayFluidMode, RayShape, RayTraversalError, RayWorld, clip_world,
    look_direction, normalized_direction,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView, TickContext};
use crate::rules::hostile_actors::{collect_active_players, nearest_target_in};
use crate::rules::mobs::{HostileKind, normalize_yaw, splitmix64, within_melee_range};
use crate::rules::player_survival::SurvivalDifficulty;
use crate::rules::projectiles;

const SHOT_DAMAGE: f32 = crate::rules::combat::HOSTILE_SHARD_DAMAGE;
const SHOT_SPEED: f32 = crate::rules::combat::HOSTILE_SHARD_SPEED;
const HARD_ATTACK_INTERVAL: i32 = 20;
const NORMAL_ATTACK_INTERVAL: i32 = 40;
const BOW_DRAW_TICKS: u16 = 20;
const SEE_TIME_CANCEL_THRESHOLD: i32 = -60;
const SPREAD_SALT: u64 = 0x5348_4F54_5350_5244;
const SPREAD_QUANTUM: u64 = 1 << 20;
const SPREAD_PER_UNCERTAINTY: f32 = 0.0075;
const QUARTER_PI: f32 = std::f32::consts::FRAC_PI_2;
const MAX_SIGHT_CELLS: usize = 512;
const PLAYER_WIDTH: f32 = PLAYER_WIDTH_F64 as f32;

/// Tick-local hostile choices admitted from the pre-step overlay.
#[derive(Clone, Debug)]
pub struct HostileActionPlan {
    tick: u64,
    melee: HostileMeleeBatch,
    shots: Vec<ShotStaging>,
    bow_updates: Vec<BowStateUpdate>,
    creeper_swells: Vec<creeper::CreeperSwellUpdate>,
    creeper_detonations: Vec<creeper::CreeperDetonation>,
}

impl HostileActionPlan {
    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn melee_batch(&self) -> &HostileMeleeBatch {
        &self.melee
    }
}

#[derive(Clone, Copy, Debug)]
struct ShotStaging {
    key: ActorKey,
    hostile_id: u64,
    dimension: Dimension,
    eye: [f32; 3],
    aim: [f32; 3],
    difficulty: SurvivalDifficulty,
    see_time: i32,
    attack_time: i32,
}

#[derive(Clone, Copy, Debug)]
struct BowStateUpdate {
    key: ActorKey,
    see_time: i32,
    bow_draw_ticks: u16,
    attack_time: i32,
}

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    if !matches!(call.phase, RulePhase::HostileActions) {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput {
            field: "hostile_action_call",
        });
    }
    let plan = plan(ctx)?;
    apply(ctx, plan)
}

/// Pure read-only planning: evaluates walker melee reach and advances
/// BoneThrower `BowAttack` sight/draw/cooldown state against the pre-step
/// overlay, freezing any fired shots for `apply`.
pub fn plan(ctx: &TickContext<'_>) -> Result<HostileActionPlan, ServerError> {
    let view = ctx.read();
    let environment = view.environment().cloned().ok_or(ServerError::Internal {
        invariant: "hostile action environment",
    })?;
    let tick = view.tick();
    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).unwrap_or(SurvivalDifficulty::Normal);
    if difficulty == SurvivalDifficulty::Peaceful {
        return Ok(HostileActionPlan {
            tick,
            melee: HostileMeleeBatch::try_new(tick, &[])?,
            shots: Vec::new(),
            bow_updates: Vec::new(),
            creeper_swells: Vec::new(),
            creeper_detonations: Vec::new(),
        });
    }

    let eye_height = environment.tunables.eye_height();
    let players = collect_active_players(&view)?;
    let mut bodies: Vec<(ActorKey, &crate::core::contracts::ActorRecord)> = view
        .actors()
        .iter()
        .filter(|record| {
            matches!(record.key, ActorKey::Hostile(_)) && record.lifecycle == ActorLifecycle::Active
        })
        .map(|record| (record.key, record))
        .collect();
    bodies.sort_by_key(|(_, record)| hostile_id_of(record));

    let interval_min = if difficulty == SurvivalDifficulty::Hard {
        HARD_ATTACK_INTERVAL
    } else {
        NORMAL_ATTACK_INTERVAL
    };

    let mut melee = Vec::new();
    let mut shots = Vec::new();
    let mut bow_updates = Vec::new();
    let mut creeper_swells = Vec::new();
    let mut creeper_detonations = Vec::new();

    for (key, record) in bodies {
        let ActorBody::Hostile(body) = &record.body else {
            continue;
        };
        if body.health <= 0.0 || hostile_fresh(&view, key) {
            continue;
        }
        let kind = HostileKind::from_wire(body.kind).unwrap_or(HostileKind::Nightwalker);
        let profile = kind.profile();
        let target = nearest_target_in(
            &players,
            record.dimension,
            body.position,
            profile.follow_range,
        );

        match kind {
            HostileKind::Nightwalker => {
                let Some(target) = target else {
                    continue;
                };
                let target_height = actor_body_height(&view, ActorKey::Player(target.session));
                if within_melee_range(
                    body.position,
                    profile.width,
                    profile.height,
                    target.position,
                    PLAYER_WIDTH,
                    target_height,
                ) {
                    let attacker =
                        domain::HostileId::try_new(body.id).map_err(|_| ServerError::Internal {
                            invariant: "hostile melee attacker",
                        })?;
                    melee.push(HostileMeleeAttack::new(attacker, target.session));
                }
            }
            HostileKind::BoneThrower => {
                let aux = hostile_aux(&view, key, body);
                let Some(target) = target else {
                    if aux.see_time != 0 || aux.bow_draw_ticks != 0 || aux.attack_time != -1 {
                        bow_updates.push(BowStateUpdate {
                            key,
                            see_time: 0,
                            bow_draw_ticks: 0,
                            attack_time: -1,
                        });
                    }
                    continue;
                };
                let eye = [
                    body.position[0],
                    body.position[1] + profile.eye_height,
                    body.position[2],
                ];
                let target_eye_h =
                    actor_eye_height(&view, ActorKey::Player(target.session), eye_height);
                let target_eye = [
                    target.position[0],
                    target.position[1] + target_eye_h,
                    target.position[2],
                ];
                for component in eye.into_iter().chain(target_eye) {
                    checked_floor(component)?;
                }
                let delta = [
                    target_eye[0] - eye[0],
                    target_eye[1] - eye[1],
                    target_eye[2] - eye[2],
                ];
                let aim = normalized_direction(delta);
                let sees =
                    aim.is_some() && line_of_sight(&view, record.dimension, eye, target_eye)?;

                let mut next_see_time = aux.see_time;
                if sees != (next_see_time > 0) {
                    next_see_time = 0;
                }
                next_see_time = if sees {
                    next_see_time.saturating_add(1)
                } else {
                    next_see_time.saturating_sub(1)
                };

                let mut next_draw = aux.bow_draw_ticks;
                let mut next_attack = aux.attack_time;
                let mut fired = false;

                if next_draw > 0 {
                    if !sees && next_see_time < SEE_TIME_CANCEL_THRESHOLD {
                        next_draw = 0;
                    } else if sees && next_draw >= BOW_DRAW_TICKS {
                        next_draw = 0;
                        next_attack = interval_min;
                        fired = true;
                    }
                    if next_draw > 0 {
                        next_draw = next_draw.saturating_add(1);
                    }
                } else {
                    next_attack = next_attack.saturating_sub(1);
                    if next_attack <= 0 && next_see_time >= SEE_TIME_CANCEL_THRESHOLD {
                        next_draw = 1;
                    }
                }

                if fired {
                    shots.push(ShotStaging {
                        key,
                        hostile_id: body.id,
                        dimension: record.dimension,
                        eye,
                        aim: aim.expect("visible target has normalized aim"),
                        difficulty,
                        see_time: next_see_time,
                        attack_time: next_attack,
                    });
                } else if (next_see_time, next_draw, next_attack)
                    != (aux.see_time, aux.bow_draw_ticks, aux.attack_time)
                {
                    bow_updates.push(BowStateUpdate {
                        key,
                        see_time: next_see_time,
                        bow_draw_ticks: next_draw,
                        attack_time: next_attack,
                    });
                }
            }
            HostileKind::Creeper => match creeper::evaluate_creeper(
                &view,
                key,
                record.dimension,
                body,
                target.as_ref(),
                eye_height,
            )? {
                creeper::CreeperDecision::Unchanged => {}
                creeper::CreeperDecision::Update(update) => creeper_swells.push(update),
                creeper::CreeperDecision::Detonate(detonation) => {
                    creeper_detonations.push(detonation);
                }
            },
        }
    }

    let melee = HostileMeleeBatch::try_new(tick, &melee)?;
    Ok(HostileActionPlan {
        tick,
        melee,
        shots,
        bow_updates,
        creeper_swells,
        creeper_detonations,
    })
}

pub fn apply(
    ctx: &mut TickContext<'_>,
    plan: HostileActionPlan,
) -> Result<PhaseReport, ServerError> {
    apply_with_damaged(ctx, plan).map(|(report, _)| report)
}

pub(crate) fn apply_with_damaged(
    ctx: &mut TickContext<'_>,
    plan: HostileActionPlan,
) -> Result<(PhaseReport, Vec<SessionKey>), ServerError> {
    if plan.tick != ctx.read().tick() {
        return Err(ServerError::InvalidInput {
            field: "hostile_action_tick",
        });
    }
    for update in &plan.bow_updates {
        apply_bow_update(ctx, *update)?;
    }
    for update in &plan.creeper_swells {
        creeper::apply_swell_update(ctx, *update)?;
    }
    let examined = plan.melee.entries().len() + plan.shots.len() + plan.creeper_detonations.len();
    let mut applied = plan.melee.entries().len();
    let mut rejected = 0usize;
    let mut damaged_players = Vec::new();
    for shot in &plan.shots {
        if settle_shot(ctx, shot)? {
            applied += 1;
        } else {
            rejected += 1;
        }
    }
    for detonation in &plan.creeper_detonations {
        if creeper::settle_detonation(ctx, *detonation, &mut damaged_players)? {
            applied += 1;
        } else {
            rejected += 1;
        }
    }
    damaged_players.sort_unstable();
    damaged_players.dedup();
    Ok((
        PhaseReport {
            examined,
            applied,
            carried: 0,
            rejected,
        },
        damaged_players,
    ))
}

fn line_of_sight(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    target_eye: [f32; 3],
) -> Result<bool, ServerError> {
    let target = BlockPos::new(
        checked_floor(target_eye[0])?,
        checked_floor(target_eye[1])?,
        checked_floor(target_eye[2])?,
    );
    struct SightRayWorld<'a, 'b> {
        reader: &'b mut AuthorityRayReader<'a>,
        target: BlockPos,
    }
    impl RayWorld for SightRayWorld<'_, '_> {
        type Error = ();
        type Block = u16;
        fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error> {
            let pos = BlockPos::new(cell[0], cell[1], cell[2]);
            if pos == self.target {
                return Ok(0);
            }
            self.reader.block(pos).ok_or(())
        }
        fn block_shape(
            &mut self,
            block: Self::Block,
            cell: [i32; 3],
            mode: RayBlockMode,
        ) -> Result<RayShape, Self::Error> {
            let pos = BlockPos::new(cell[0], cell[1], cell[2]);
            if pos == self.target {
                return Ok(RayShape::Empty);
            }
            Ok(self.reader.block_shape(pos, block, mode))
        }
        fn fluid_shape(
            &mut self,
            _block: Self::Block,
            _cell: [i32; 3],
            _mode: RayFluidMode,
        ) -> Result<RayShape, Self::Error> {
            Ok(RayShape::Empty)
        }
    }
    let mut reader = AuthorityRayReader::new(view, dimension);
    let mut ray_world = SightRayWorld {
        reader: &mut reader,
        target,
    };
    match clip_world(
        &mut ray_world,
        origin.map(f64::from),
        target_eye.map(f64::from),
        RayBlockMode::Collider,
        RayFluidMode::None,
        MAX_SIGHT_CELLS,
    ) {
        Ok(Some(_)) | Err(RayError::World(())) => Ok(false),
        Ok(None) => Ok(true),
        Err(RayError::Traversal(RayTraversalError::VisitLimit)) => Ok(false),
        Err(RayError::Traversal(RayTraversalError::NonFinite)) => Err(ServerError::Internal {
            invariant: "hostile shot ray",
        }),
    }
}

mod creeper;
mod shots;
use self::shots::{apply_bow_update, hostile_aux, hostile_fresh, hostile_id_of, settle_shot};
