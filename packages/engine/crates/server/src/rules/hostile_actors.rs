//! Hostile lifecycle authority aligned with Horizon `5c0aadc`: natural spawning,
//! deterministic targeting, goal-driven movement, sunlight burn, and despawn.

use domain::{
    BlockPos, ChunkPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts,
    SurvivalState, SurvivalStateParts, Weather,
};
use engine::native::contracts::collision::PLAYER_WIDTH as PLAYER_WIDTH_F64;
use engine::native::contracts::pathfind::{
    PathCell, PathGrid, PathRevision, PathScratch, PathfindOp,
};
use engine::native::contracts::physics::{MobMoveInput, PhysicsState, PhysicsTuning};
use engine::native::pathfind::{NativePathfind, is_standing};
use storage::{HostileMob, PlayerId};
use world::mob_rules::{
    is_dark_enough_for_monster, is_daylight, is_monster_spawn_surface,
    is_valid_mob_spawn_clearance, lightmap_brightness, sky_darken,
};

use crate::core::actor_motion::{checked_floor, step_mob, submersion_state};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey,
    CombatRuntime, EnvironmentState, HostileAux, PathState, PhaseReport, RuleCall, RuleEffect,
    RulePhase, ServerError, SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::combat;
use crate::rules::environment::effective_day_phase_at;
use crate::rules::mobs::despawn::{DespawnDecision, evaluate_hostile_despawn};
use crate::rules::mobs::light::{can_see_sky, local_block_light, local_sky_light};
use crate::rules::mobs::{
    HostileKind, MobProfile, distance_sq_3d, normalize_yaw, roll_f32, spawn_category_cap,
    splitmix64, within_melee_range,
};
use crate::rules::player_survival::SurvivalDifficulty;

/// Hard server ceiling on active hostile residents across both species.
const MAX_HOSTILES: usize = 64;
/// Horizon Overworld monster category limit (`SpawnCategory::Monster`, 70).
const MONSTER_CATEGORY_LIMIT: usize = 70;
/// Rehash budget for spawn ID conflicts.
const SPAWN_MAX_REHASHES: usize = 64;
/// World height bounds (`-64..320`).
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;
/// Periodic replan cadence after a successful chase path.
const REPATH_PERIOD_TICKS: u64 = 20;
/// Horizon `BowAttack` strafe activation radius (`15.0` blocks).
const BOW_RADIUS_SQ: f32 = 15.0 * 15.0;
/// Path window radii (33x9x33 cells around standing block).
const WINDOW_HORIZONTAL_RADIUS: i32 = 16;
const WINDOW_VERTICAL_RADIUS: i32 = 4;
const PLAYER_WIDTH: f32 = PLAYER_WIDTH_F64 as f32;
const PLAYER_HEIGHT: f32 = 1.8;

/// Settles one hostile batch: `HostileMotion` (spawn admission then movement)
/// or `HostileBurnDistant` (sunlight burn/fire then despawn).
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::HostileMotion => batch(ctx, &call, hostile_motion),
        RulePhase::HostileBurnDistant => batch(ctx, &call, hostile_burn_distant),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

fn batch(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
    phase: fn(&mut TickContext<'_>) -> Result<PhaseReport, ServerError>,
) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    phase(ctx)
}

struct HostileEntry {
    key: ActorKey,
    lifecycle: ActorLifecycle,
    dimension: Dimension,
    look: LookAngles,
    survival: SurvivalState,
    body: HostileMob,
    aux: HostileAux,
    combat: CombatRuntime,
    path: Option<PathState>,
    preserved_runtime: Option<ActorRuntime>,
    dirty: bool,
    dead: bool,
}

impl HostileEntry {
    fn from_record(record: &ActorRecord, runtime: Option<&ActorRuntime>) -> Self {
        let ActorBody::Hostile(body) = &record.body else {
            return Self::dead_copy(record.key);
        };
        let (aux, path, combat) = match runtime {
            Some(rt) => match rt.aux {
                ActorAux::Hostile(aux) => (aux, rt.path.clone(), rt.combat),
                _ => (
                    HostileAux::restored(body.no_action_ticks, body.fire_ticks),
                    None,
                    rt.combat,
                ),
            },
            None => (
                HostileAux::restored(body.no_action_ticks, body.fire_ticks),
                None,
                CombatRuntime::default(),
            ),
        };
        Self {
            key: record.key,
            lifecycle: record.lifecycle,
            dimension: record.dimension,
            look: record.look,
            survival: record.survival,
            body: body.clone(),
            aux,
            combat,
            path,
            preserved_runtime: runtime.cloned(),
            dirty: false,
            dead: false,
        }
    }

    fn dead_copy(key: ActorKey) -> Self {
        Self {
            key,
            lifecycle: ActorLifecycle::Dead,
            dimension: Dimension::OVERWORLD,
            look: LookAngles::try_new(0.0, 0.0).expect("zero look"),
            survival: SurvivalState::try_new(SurvivalStateParts {
                health: 1,
                oxygen: 0,
                hunger: 20,
                saturation_zero: true,
                armor_points: 0,
            })
            .expect("survival"),
            body: HostileMob {
                id: 1,
                dimension: 0,
                position: [0.0; 3],
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: 1.0,
                attack_cooldown: 0,
                hurt_cooldown: 0,
                fire_ticks: 0,
                has_target: false,
                player_id: PlayerId::from_bytes([0u8; 16]),
                next_repath_ticks: 0,
                no_action_ticks: 0,
                kind: HostileKind::Nightwalker.to_wire(),
            },
            aux: HostileAux::restored(0, 0),
            combat: CombatRuntime::default(),
            path: None,
            preserved_runtime: None,
            dirty: false,
            dead: true,
        }
    }

    fn id(&self) -> u64 {
        self.body.id
    }

    fn hostile_kind(&self) -> HostileKind {
        HostileKind::from_wire(self.body.kind).unwrap_or(HostileKind::Nightwalker)
    }

    fn profile(&self) -> &'static MobProfile {
        self.hostile_kind().profile()
    }

    fn remove(&mut self) {
        if self.lifecycle != ActorLifecycle::Dead {
            self.lifecycle = ActorLifecycle::Dead;
            self.dirty = true;
        }
        self.dead = true;
    }

    fn record(&self) -> Result<ActorRecord, ServerError> {
        let motion = MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(self.body.position).map_err(|_| {
                ServerError::Internal {
                    invariant: "hostile position",
                }
            })?,
            velocity: FiniteVec3::try_new(self.body.velocity).map_err(|_| {
                ServerError::Internal {
                    invariant: "hostile velocity",
                }
            })?,
            on_ground: self.body.on_ground,
        });
        let look = LookAngles::try_new(self.body.yaw, self.look.pitch()).map_err(|_| {
            ServerError::Internal {
                invariant: "hostile yaw",
            }
        })?;
        ActorRecord::try_new(
            self.key,
            self.lifecycle,
            self.dimension,
            motion,
            look,
            self.survival,
            ActorBody::Hostile(self.body.clone()),
        )
        .map_err(|_| ServerError::Internal {
            invariant: "hostile staging",
        })
    }

    fn runtime(&self) -> ActorRuntime {
        let mut runtime = self
            .preserved_runtime
            .clone()
            .unwrap_or_else(|| ActorRuntime {
                key: self.key,
                controls: None,
                locomotion: domain::LocomotionState::default(),
                has_view: false,
                reset: false,
                combat: self.combat,
                hurt_cooldown: 0,
                burn_cooldown: 0,
                air_supply: 0,
                fall_distance: 0.0,
                exhaustion: 0.0,
                saturation: 0.0,
                food_timer: 0,
                peaceful_tick: 0,
                eating: None,
                bow: None,
                path: None,
                drag: None,
                aux: ActorAux::Hostile(self.aux),
            });
        runtime.key = self.key;
        runtime.combat = self.combat;
        runtime.path = self.path.clone();
        runtime.aux = ActorAux::Hostile(self.aux);
        runtime
    }
}

mod effects;
use self::effects::{hostile_burn_distant, hostile_motion};
mod goals;
use self::goals::{idle_look_yaw, pick_flee_sun_target, pick_stroll_target};
mod movement;
use self::movement::{advance_movement, block_pos_of, floor_to_i32, yaw_toward};
mod navigation;
use self::navigation::{MovementInput, follow_path, next_path_generation, refresh_path_to};
mod spawning;
use self::spawning::{spawn_admission, stage_entries};
mod targets;
pub(crate) use self::targets::{PlayerFact, collect_active_players, nearest_target_in};
use self::targets::{nearest_look_player, nearest_player_dist_sq_3d, owned_target_in};
