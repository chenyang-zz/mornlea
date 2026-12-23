//! Hostile lifecycle authority: night spawn admission, deterministic
//! targeting, kernel movement, and the burn/distant pass.
//!
//! This provider owns two batch calls: the `HostileMotion` phase (spawn
//! admission followed by the movement advance for the whole hostile set) and
//! the `HostileBurnDistant` phase (daylight burn followed by the distant
//! despawn counter). Any other call shape is refused without effect. The
//! hostile set is small and bounded (64 residents), so both phases examine
//! every hostile in ascending-id order and stay deterministic end to end.
//!
//! Mirrored Go rows, each cited at its site:
//!
//! - `packages/server/sim/entity/hostile.go`: the fixed numeric contract
//!   (`maxHostiles` 64, `hostileCooldownPeriodTicks` 20,
//!   `maxHostileDistantTicks` 600), the
//!   neutral-input movement advance (`advanceHostileMovement`), the daylight
//!   burn (`advanceHostileBurn`, `phaseIsDay`, `hostileSkyExposed`), the
//!   distant despawn (`advanceHostileDistant`, `hostileDistantRadius` 64),
//!   and the world-floor removal rule.
//! - `packages/server/sim/entity/hostile_spawn.go`: the night window
//!   13000..=23000 on the seasonally effective phase, the peaceful entry
//!   gate, the sorted-session `worldtime % len` anchor, the
//!   `SplitMix64(seed ^ time)` radius 24..=48 and +X/-X/+Z/-Z axis table,
//!   the candidate-hash low-byte < 13 gate, the `hash % 3` kind dispatch,
//!   the per-kind 48-block local caps (walker 8, hurler 4), the block-light
//!   limit 7, and the id rehash chain.
//! - `packages/server/sim/entity/block_light_query.go`: the 29^3 local block
//!   light field (emission seeds, opaque/unloaded blocking, fluid
//!   attenuation).
//! - `packages/server/sim/entity/hostile_action.go`: the per-tick neutral
//!   input reset and the shoot-cooldown decrement (firing itself belongs to
//!   the projectile node).
//! - `packages/server/server/hostile_manager.go`: the deterministic target
//!   selection (nearest active same-dimension player, equal distance taking
//!   the smaller `PlayerID` bytes), the 20-tick repath cadence, and the
//!   attack-range movement stop (`HostileAttackRange` 1.8 via
//!   `packages/server/sim/contract/contract.go`).
//! - `packages/shared/pathfind/pathfind.go` and
//!   `packages/server/server/companion_snapshot.go`: the 33x9x33 chase
//!   window, the standing-goal clamp, and the passable-block table shared
//!   with companion pathing.
//!
//! Pathing never reimplements search: the advance resolves goals through the
//! accepted F1 `NativePathfind` kernel over a staged-observation grid, and
//! every body displacement goes through `PreparedMotion`, exactly like the
//! player motion provider. The path lives in [`ActorRuntime::path`] as
//! transient state; the durable calendar deadline controls replanning after
//! restore. Exact Ready chunk revisions authorize construction and each
//! later approaching movement step, matching `advanceRunners` even while
//! the successful 20-tick deadline is still in the future.
//!
//! Deliberate boundaries (later nodes own them): combat intents and hit
//! settlement, projectile firing and stepping, death drops and the loot
//! ring. A hostile whose health reaches zero or whose distant counter
//! crosses 600 is staged with [`ActorLifecycle::Dead`]; the serial reducer
//! drops dead records from the authority set, which is this overlay's only
//! removal representation.

use domain::{
    BlockPos, Dimension, FiniteVec3, LookAngles, MotionState, MotionStateParts, SurvivalState,
    SurvivalStateParts,
};
use engine::native::contracts::pathfind::{
    PathCell, PathGrid, PathRevision, PathScratch, PathfindOp,
};
use engine::native::contracts::physics::{MobMoveInput, PhysicsState, PhysicsTuning};
use engine::native::pathfind::{NativePathfind, is_standing};
use storage::{HostileMob, PlayerId};

use crate::core::actor_motion::{DEFAULT_BODY_HEIGHT, checked_floor, step_mob};
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, ChunkKey,
    EnvironmentState, PathState, PhaseReport, RuleCall, RuleEffect, RulePhase, ServerError,
    SessionKey,
};
use crate::core::state::{AuthorityReadView, TickContext};
use crate::rules::environment::effective_day_phase_at;

// ---------------------------------------------------------------------------
// Frozen numeric contract (`hostile.go` const block and
// `hostile_spawn.go` const block). None of these scale with world or player
// counts; each mirrors its Go row exactly.
// ---------------------------------------------------------------------------

/// Global resident cap shared by both kinds (`maxHostiles`).
const MAX_HOSTILES: usize = 64;
/// Attack, hurt and burn timers share this period (`hostileCooldownPeriodTicks`).
const COOLDOWN_PERIOD_TICKS: u32 = 20;
/// Distant-despawn accumulation ceiling (`maxHostileDistantTicks`).
const MAX_DISTANT_TICKS: u16 = 600;
/// Night spawn window on the effective phase, both ends inclusive
/// (`hostileSpawnPhaseStart` / `hostileSpawnPhaseEnd`, the display night
/// window of `packages/shared/core/day_phase.go`).
const SPAWN_PHASE_START: u16 = 13000;
const SPAWN_PHASE_END: u16 = 23000;
/// Candidate-to-anchor horizontal distance window, inclusive
/// (`hostileSpawnMinRadius` / `hostileSpawnMaxRadius`).
const SPAWN_MIN_RADIUS: i64 = 24;
const SPAWN_MAX_RADIUS: i64 = 48;
/// Candidate hash low-byte gate (`hostileSpawnGateThreshold`): 13 of every
/// 256 low-byte values admit a candidate.
const SPAWN_GATE_THRESHOLD: u64 = 13;
/// Rehash budget for id conflicts (`hostileSpawnMaxRehashes`).
const SPAWN_MAX_REHASHES: usize = 64;
/// Candidate block-light darkness limit (`hostileSpawnLightLimit`).
const SPAWN_LIGHT_LIMIT: u8 = 7;
/// Per-kind caps inside the 48-block player radius (`maxHostilesNearPlayer`
/// / `maxHostilesNearHurler`); the caps never crowd each other out.
const NEAR_LIMIT_WALKER: usize = 8;
const NEAR_LIMIT_HURLER: usize = 4;
/// "Near a player" horizontal radius (`maxHostilesNearRadius`).
const NEAR_RADIUS: f32 = 48.0;
/// Distant-despawn horizontal boundary (`hostileDistantRadius`): > 64
/// accumulates, <= 64 resets, the boundary itself counts as in range.
const DISTANT_RADIUS: f32 = 64.0;
/// Full hostile health (`core.MaxHealth` in `packages/shared/core/health.go`).
const MAX_HEALTH: u8 = 20;
/// World height bounds (`core.MinY` / `core.MaxY` in
/// `packages/shared/core/pos.go`).
const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 320;

// Chase orchestration constants (`packages/server/server/hostile_manager.go`).

/// Periodic replan cadence after a successful path
/// (`hostileRepathPeriodTicks`); a failed attempt retries next tick.
const REPATH_PERIOD_TICKS: u64 = 20;
/// Movement stop boundary at the target (`HostileAttackRange` in
/// `packages/server/sim/contract/contract.go`).
const ATTACK_RANGE: f32 = 1.8;
/// Hurler distance bands (`hostileRangedApproachDistance` 14 and
/// `hostileRangedRetreatDistance` 6 in
/// `packages/server/server/hostile_manager.go`): beyond 14 the hurler
/// approaches through the shared path machinery, 6..=14 holds position with
/// no path, and below 6 retreats along the straight target-minus-hostile
/// line without pathfinding. Both edges hold.
const HURLER_APPROACH_DISTANCE_SQ: f32 = 14.0 * 14.0;
const HURLER_RETREAT_DISTANCE_SQ: f32 = 6.0 * 6.0;
/// Path window radii (`PathWindowHorizontalRadius` /
/// `PathWindowVerticalRadius` in `packages/shared/pathfind/pathfind.go`):
/// the window is 33x9x33 cells.
const WINDOW_HORIZONTAL_RADIUS: i32 = 16;
const WINDOW_VERTICAL_RADIUS: i32 = 4;

// Body and light geometry (`packages/shared/physics/types.go`,
// `block_light_query.go`).

const PLAYER_HEIGHT: f32 = 1.8;
/// Local block-light query radius, inclusive, side 29
/// (`hostileLightRadius`).
const LIGHT_RADIUS: i32 = 14;
const LIGHT_SIDE: usize = (2 * LIGHT_RADIUS + 1) as usize;
const LIGHT_MAX_LEVEL: u8 = 15;

// Block id table (`packages/shared/core/block.go` protocol-stable order).

const AIR: u16 = 0;
const LIGHT_BLOCK: u16 = 12;
const LEAVES: u16 = 19;
const GLASS: u16 = 20;
const FLUID_FIRST: u16 = 27;
const FLUID_LAST: u16 = 34;
const WHEAT_FIRST: u16 = 37;
const WHEAT_LAST: u16 = 44;
const POTATO_FIRST: u16 = 46;
const POTATO_LAST: u16 = 53;
const CARROT_FIRST: u16 = 54;
const CARROT_LAST: u16 = 61;
const DOOR_LOWER_FIRST: u16 = 62;
const DOOR_UPPER: u16 = 70;
const TORCH_FIRST: u16 = 71;
const TORCH_LAST: u16 = 75;
const BED_FIRST: u16 = 76;
const BED_LAST: u16 = 83;
const SHORT_GRASS: u16 = 84;
const SNOW_FIRST: u16 = 85;
const SNOW_LAST: u16 = 88;
const SAPLING: u16 = 89;
/// Registered ceiling (`BlockIDMax`): sapling is the last registered id.
const BLOCK_ID_MAX: u16 = 90;

/// Hostile kind bytes (`HostileKindNightwalker` / `HostileKindBoneThrower`).
/// Shared with the publication projection so the wire kind mapping has one
/// owner.
pub(crate) const NIGHTWALKER: u8 = 0;
pub(crate) const HURLER: u8 = 1;

/// Settles one hostile batch: the `HostileMotion` phase (spawn admission then
/// movement) or the `HostileBurnDistant` phase (burn then distant despawn).
/// Both are batch calls; any other shape is refused without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::HostileMotion => batch(ctx, &call, hostile_motion),
        RulePhase::HostileBurnDistant => batch(ctx, &call, hostile_burn_distant),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

/// Enforces the batch call shape and runs one phase body.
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

/// One hostile's tick-time working copy: the durable body plus the runtime
/// transients this provider owns. Restored records (no staged runtime)
/// start with the body's durable timers and reset the transients, exactly
/// like Go's `RestoreHostile` leaving `shootCooldown` ready and `fresh`
/// unset.
struct HostileEntry {
    key: ActorKey,
    lifecycle: ActorLifecycle,
    dimension: Dimension,
    look: LookAngles,
    survival: SurvivalState,
    body: HostileMob,
    fire_ticks: u16,
    no_action_ticks: u16,
    shoot_cooldown: u32,
    fresh: bool,
    path: Option<PathState>,
    preserved_runtime: Option<ActorRuntime>,
    dirty: bool,
    dead: bool,
}

impl HostileEntry {
    /// Collects the tick-start working copy of one hostile actor.
    fn from_record(record: &ActorRecord, runtime: Option<&ActorRuntime>) -> Self {
        let ActorBody::Hostile(body) = &record.body else {
            // The actor/body pairing rule guarantees this never happens.
            return Self::dead_copy(record.key);
        };
        let (no_action_ticks, fire_ticks, shoot, fresh, path) =
            match runtime.map(|value| &value.aux) {
                Some(ActorAux::Hostile {
                    no_action_ticks,
                    fire_ticks,
                    shoot_cooldown,
                    fresh,
                }) => (
                    *no_action_ticks,
                    *fire_ticks,
                    *shoot_cooldown,
                    *fresh,
                    runtime.and_then(|value| value.path.clone()),
                ),
                _ => (body.no_action_ticks, body.fire_ticks, 0, false, None),
            };
        Self {
            key: record.key,
            lifecycle: record.lifecycle,
            dimension: record.dimension,
            look: record.look,
            survival: record.survival,
            body: body.clone(),
            fire_ticks,
            no_action_ticks,
            shoot_cooldown: shoot,
            fresh,
            path,
            preserved_runtime: runtime.cloned(),
            dirty: false,
            dead: false,
        }
    }

    /// Placeholder for a body/key mismatch, which cannot pass
    /// `ActorRecord::try_new`; kept total for defense in depth.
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
                kind: 0,
            },
            fire_ticks: 0,
            no_action_ticks: 0,
            shoot_cooldown: 0,
            fresh: false,
            path: None,
            preserved_runtime: None,
            dirty: false,
            dead: true,
        }
    }

    fn id(&self) -> u64 {
        self.body.id
    }

    fn position(&self) -> [f32; 3] {
        self.body.position
    }

    fn kind(&self) -> u8 {
        self.body.kind
    }

    /// Marks the entry removed. The overlay has no deletion arm, so removal
    /// stages the `Dead` lifecycle and the serial reducer drops the record.
    fn remove(&mut self) {
        if self.lifecycle != ActorLifecycle::Dead {
            self.lifecycle = ActorLifecycle::Dead;
            self.dirty = true;
        }
        self.dead = true;
    }

    /// Rebuilds the staged actor record from the working copy.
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
                combat: Default::default(),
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
                aux: ActorAux::Hostile {
                    no_action_ticks: self.no_action_ticks,
                    fire_ticks: self.fire_ticks,
                    shoot_cooldown: self.shoot_cooldown,
                    fresh: self.fresh,
                },
            });
        runtime.key = self.key;
        runtime.path = self.path.clone();
        runtime.aux = ActorAux::Hostile {
            no_action_ticks: self.no_action_ticks,
            fire_ticks: self.fire_ticks,
            shoot_cooldown: self.shoot_cooldown,
            fresh: self.fresh,
        };
        runtime
    }
}

// ---------------------------------------------------------------------------
// Spawn admission (`advanceHostileSpawn` in `packages/server/sim/entity/
// hostile_spawn.go`). Every gate below mirrors the Go row order: cheap and
// world-free checks first, then anchor derivation, then the loaded-column
// and light reads.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Movement advance (`advanceHostileMovement` in `hostile.go` plus the
// deterministic target selection and waypoint execution of
// `packages/server/server/hostile_manager.go`).
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Target selection (`nearestTarget` in `packages/server/server/
// hostile_manager.go`): nearest active same-dimension player by squared
// horizontal distance; an exact tie takes the smaller `PlayerID` bytes so
// the choice is stable under replay.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Path window construction over staged observations. The grid mirrors
// `buildChaseGrid`: a 33x9x33 window centered on the standing cell, every
// covered chunk Ready, with staged writes over compact chunk bases.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Local block light (`block_light_query.go`): a 29^3 window around the
// candidate, emission-seeded, descending-level propagation with opaque and
// unobserved cells blocking and one extra attenuation step per fluid.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Shared numeric mirrors.
// ---------------------------------------------------------------------------

/// Squared horizontal distance, the only comparison domain the radius rules
/// use (`horizontalDistanceSq` in `hostile.go`).
fn horizontal_distance_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    dx * dx + dz * dz
}

mod effects;
use self::effects::{hostile_burn_distant, hostile_motion};
mod spawning;
use self::spawning::{spawn_admission, stage_entries};
mod movement;
use self::movement::{advance_movement, block_pos_of, floor_to_i32};
mod targets;
pub(crate) use self::targets::{PlayerFact, nearest_target};
use self::targets::{active_players, owned_target, player_within};
mod navigation;
use self::navigation::{build_path_grid, chase_goal, window_bounds};
mod visibility;
use self::visibility::{
    is_fluid, local_block_light, observed_block, provides_collision, sky_exposed,
};
