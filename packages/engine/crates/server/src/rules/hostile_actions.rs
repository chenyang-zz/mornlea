//! Pre-physics hostile action production: target facts, walker melee intent
//! batches, and hurler ranged shots, staged before hostile motion.
//!
//! This provider owns one batch call, the `HostileActions` phase: read-only
//! planning from the pre-step overlay followed by staging exactly what
//! planning admitted. Any other call shape is refused without effect. The
//! hostile set is small and bounded (64 residents), so planning examines
//! every hostile in ascending-id order and stays deterministic end to end.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/hostile_action.go`: the shoot-cooldown
//!   gate, the kind and liveness checks, the eye-plus-spread velocity, and
//!   the 40-tick refire period (`settleHostileRangedShot`,
//!   `hostileShardVelocity`).
//! - `packages/server/server/hostile_manager.go`: the deterministic target
//!   selection, the every-tick walker melee submission regardless of attack
//!   cooldown, the hurler band strategy, and the eye-to-eye shot decision
//!   (`nearestTarget`, `advanceRunners`, `considerHurlerShot`,
//!   `hostileRangedLineOfSight`).
//! - `packages/server/updates/sampler.go`: the `SplitMix64` mixer and the
//!   shot-spread derivation (`HostileShotSpread` with the `SHOTSPRD` salt
//!   and the fixed 0.06 rad single-axis bound).
//! - `packages/server/sim/contract/contract.go`: the 1.8 attack range.
//! - `packages/server/sim/entity/projectile.go`: the shard damage 3 and
//!   speed 22.
//!
//! Deliberate boundaries (later phases own them): hit settlement, damage,
//! death, and reducer acceptance. The admitted melee batch travels inside
//! the returned plan for the future reducer to hand to melee settlement;
//! the overlay itself carries no melee channel, so applying a plan stages
//! only shard spawns and shoot-cooldown runtimes. The producer never reads
//! or writes attack cooldowns and never damages.

use domain::{BlockPos, Dimension, FiniteVec3, ProjectileKind};

use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRuntime, HostileMeleeAttack,
    HostileMeleeBatch, PhaseReport, ProjectileRecord, RuleCall, RuleEffect, RulePhase, ServerError,
};
use crate::core::interaction::{
    RayBlockMode, RayError, RayFluidMode, RayShape, RayTraversalError, RayWorld, clip_world,
    look_direction, normalized_direction,
};
use crate::core::state::{AuthorityRayReader, AuthorityReadView, TickContext};
use crate::rules::hostile_actors::{PlayerFact, nearest_target};
use crate::rules::projectiles;

// ---------------------------------------------------------------------------
// Frozen numeric contract. Each mirrors its Go row exactly.
// ---------------------------------------------------------------------------

/// Walker melee reach (`HostileAttackRange` in
/// `packages/server/sim/contract/contract.go`); comparisons stay in the
/// squared domain.
const MELEE_RANGE: f32 = 1.8;
/// Shard damage (`projectileShardDamage` in
/// `packages/server/sim/entity/projectile.go`).
const SHOT_DAMAGE: u8 = 3;
/// Shard speed in blocks per second (`projectileShardSpeed`).
const SHOT_SPEED: f32 = 22.0;
/// Refire period after a shot (`hostileShootCooldownTicks` in
/// `packages/server/sim/entity/hostile.go`).
const SHOT_COOLDOWN: u32 = 40;
/// Hostile kind byte for the ranged kind (`HostileKindBoneThrower`).
const HURLER: u8 = 1;
/// Shot-spread salt (`HostileShotSpreadSalt`, ASCII `SHOTSPRD`).
const SPREAD_SALT: u64 = 0x5348_4F54_5350_5244;
/// Single-axis spread bound in radians (`HostileShotSpreadMaxRadians`).
const SPREAD_MAX_RADIANS: f32 = 0.06;
/// Spread sampling quantum (`hostileShotSpreadQuantum`, 2^20).
const SPREAD_QUANTUM: u64 = 1 << 20;
/// Half-pi pitch clamp (`quarterPi` in `hostileShardVelocity`).
const QUARTER_PI: f32 = std::f32::consts::FRAC_PI_2;
/// Line-of-sight walk bound: an eye-to-eye segment crossing more cells
/// reads as blocked, matching the manager's small-chunk-view conservatism
/// while keeping the tick bounded.
const MAX_SIGHT_CELLS: usize = 512;

/// Tick-local hostile choices admitted from the pre-step overlay. Only
/// planning constructs it; the future reducer owns the one invocation per
/// tick and hands the melee batch to settlement.
#[derive(Clone, Debug)]
pub struct HostileActionPlan {
    tick: u64,
    melee: HostileMeleeBatch,
    shots: Vec<ShotStaging>,
}

impl HostileActionPlan {
    /// The authority tick the plan was admitted for.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The admitted walker melee batch, in hostile-ID order.
    pub fn melee_batch(&self) -> &HostileMeleeBatch {
        &self.melee
    }
}

/// One admitted hurler shot: the normalized aim and both eye positions are
/// frozen at planning; the spawn ID, velocity and cooldown stage at apply.
#[derive(Clone, Copy, Debug)]
struct ShotStaging {
    key: ActorKey,
    hostile_id: u64,
    dimension: Dimension,
    eye: [f32; 3],
    aim: [f32; 3],
}

/// Settles one hostile action batch: only an empty `HostileActions` call
/// runs, planning then staging in one step.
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

/// Admits melee intents and hurler shots from the pre-step overlay. Pure
/// read-only planning: selects targets, admits walker entries in
/// hostile-ID order, and freezes hurler shot stagings. No staging, no
/// mutation.
pub fn plan(ctx: &TickContext<'_>) -> Result<HostileActionPlan, ServerError> {
    let view = ctx.read();
    let environment = view.environment().cloned().ok_or(ServerError::Internal {
        invariant: "hostile action environment",
    })?;
    let tick = view.tick();
    let eye_height = environment.tunables.eye_height();

    let mut bodies: Vec<(ActorKey, &crate::core::contracts::ActorRecord)> = Vec::new();
    for record in view.actors() {
        if matches!(record.key, ActorKey::Hostile(_)) && record.lifecycle == ActorLifecycle::Active
        {
            bodies.push((record.key, record));
        }
    }
    bodies.sort_by_key(|(_, record)| hostile_id_of(record));

    let mut melee = Vec::new();
    let mut shots = Vec::new();
    for (key, record) in bodies {
        let ActorBody::Hostile(body) = &record.body else {
            continue;
        };
        if body.health == 0 {
            // Zero-health hostiles neither attack nor shoot.
            continue;
        }
        if hostile_fresh(&view, key) {
            // Fresh spawns produce no intent on their spawn tick.
            continue;
        }
        let Some(target) = live_target(&view, record.dimension, body.position)? else {
            continue;
        };
        if body.kind == HURLER {
            // Hurlers never receive melee entries, even within reach.
            if let Some(staging) = stage_shot(
                &view,
                key,
                body.id,
                record.dimension,
                body.position,
                &target,
                eye_height,
            )? {
                shots.push(staging);
            }
        } else if horizontal_distance_sq(body.position, target.position)
            <= MELEE_RANGE * MELEE_RANGE
        {
            // Walkers submit every tick within reach, regardless of attack
            // cooldown: cooldown gating belongs to settlement.
            let attacker =
                domain::HostileId::try_new(body.id).map_err(|_| ServerError::Internal {
                    invariant: "hostile melee attacker",
                })?;
            melee.push(HostileMeleeAttack::new(attacker, target.session));
        }
    }

    // Overflow is impossible by construction (one entry per resident, and
    // residents are capped at 64 upstream); the constructor still guards.
    let melee = HostileMeleeBatch::try_new(tick, &melee)?;
    Ok(HostileActionPlan { tick, melee, shots })
}

/// Stages exactly what planning admitted: no re-selection, no new
/// admission. A plan from another tick refuses before any effect.
pub fn apply(
    ctx: &mut TickContext<'_>,
    plan: HostileActionPlan,
) -> Result<PhaseReport, ServerError> {
    if plan.tick != ctx.read().tick() {
        return Err(ServerError::InvalidInput {
            field: "hostile_action_tick",
        });
    }
    let examined = plan.melee.entries().len() + plan.shots.len();
    let mut applied = plan.melee.entries().len();
    let mut rejected = 0usize;
    for shot in &plan.shots {
        if settle_shot(ctx, shot)? {
            applied += 1;
        } else {
            rejected += 1;
        }
    }
    Ok(PhaseReport {
        examined,
        applied,
        carried: 0,
        rejected,
    })
}

/// Selects the nearest live target through the shared motion selector: the
/// nearest active same-dimension player, exact ties by smaller `PlayerID`
/// bytes. Zero-health players are never targets.
fn live_target(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> Result<Option<PlayerFact>, ServerError> {
    let Some(fact) = nearest_target(view, dimension, position)? else {
        return Ok(None);
    };
    let live = view
        .actor(ActorKey::Player(fact.session))
        .is_some_and(|record| {
            record.lifecycle == ActorLifecycle::Active && record.survival.health() != 0
        });
    Ok(live.then_some(fact))
}

/// Freezes one hurler shot when the pre-step cooldown is ready, the aim is
/// normalizable, and the eye-to-eye segment is unobstructed. Returns `None`
/// without effect otherwise.
#[allow(clippy::too_many_arguments)]
fn stage_shot(
    view: &AuthorityReadView<'_>,
    key: ActorKey,
    hostile_id: u64,
    dimension: Dimension,
    position: [f32; 3],
    target: &PlayerFact,
    eye_height: f32,
) -> Result<Option<ShotStaging>, ServerError> {
    if hostile_cooldown(view, key) != 0 {
        // Cooldown 1 shoots nothing this tick even though motion later
        // decrements it; the pre-step value rules here.
        return Ok(None);
    }
    let eye = [position[0], position[1] + eye_height, position[2]];
    let target_eye = [
        target.position[0],
        target.position[1] + eye_height,
        target.position[2],
    ];
    // Finite stored positions do not necessarily name signed integer cells.
    // Admit both endpoints before normalization or the numerical DDA walk.
    for component in eye.into_iter().chain(target_eye) {
        floor_to_i32(component)?;
    }
    let delta = [
        target_eye[0] - eye[0],
        target_eye[1] - eye[1],
        target_eye[2] - eye[2],
    ];
    let Some(aim) = normalized_direction(delta) else {
        return Ok(None);
    };
    if !line_of_sight(view, dimension, eye, target_eye)? {
        return Ok(None);
    }
    Ok(Some(ShotStaging {
        key,
        hostile_id,
        dimension,
        eye,
        aim,
    }))
}

/// Reports whether the eye-to-eye segment is unobstructed by collider shapes.
/// The target cell itself never blocks; unobserved cells block.
fn line_of_sight(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    origin: [f32; 3],
    target_eye: [f32; 3],
) -> Result<bool, ServerError> {
    let target = BlockPos::new(
        floor_to_i32(target_eye[0])?,
        floor_to_i32(target_eye[1])?,
        floor_to_i32(target_eye[2])?,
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

mod shots;
use self::shots::{
    floor_to_i32, horizontal_distance_sq, hostile_cooldown, hostile_fresh, hostile_id_of,
    settle_shot,
};
