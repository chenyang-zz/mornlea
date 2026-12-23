use super::*;

/// Active passive keys in ascending stable-id order, the deterministic
/// collection shape the Go set maintains (`passiveSet`, `passive.go`).
pub(super) fn resident_keys(ctx: &TickContext<'_>) -> Vec<ActorKey> {
    let mut keys: Vec<ActorKey> = ctx
        .read()
        .actors()
        .iter()
        .filter(|actor| {
            matches!(actor.key, ActorKey::Passive(_)) && actor.lifecycle == ActorLifecycle::Active
        })
        .map(|actor| actor.key)
        .collect();
    keys.sort();
    keys
}
/// Restores residents whose runtime lane is absent: a save body owns no
/// transient lane (`PassiveMob`, `storage`), so the admission builds
/// the frozen zeroed defaults and re-anchors home at the loaded position,
/// exactly the transient discipline of `RestorePassive` (`passive.go`): no
/// restart can resurrect a flee or graze event.
pub(super) fn admit_residents(
    ctx: &mut TickContext<'_>,
    report: &mut PhaseReport,
    mut snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    for key in resident_keys(ctx) {
        if ctx.read().runtime(key).is_some() {
            continue;
        }
        let Some(record) = ctx.read().actor(key).cloned() else {
            continue;
        };
        let position = record.motion.position().get();
        stage_runtime(
            ctx,
            key,
            ActorAux::Passive {
                home: block_of(position),
                flee_ticks: 0,
                flee_from: None,
                graze_ticks: 0,
                graze_at: None,
                fresh: false,
            },
        )?;
        // A runtime-less restore is a fresh admission: the same id cannot
        // inherit a stale tracker. The reset lands only after the runtime
        // staged successfully, and the pending coordinates always survive.
        if let Some(book) = snow.as_deref_mut()
            && let ActorKey::Passive(id) = key
        {
            book.forget(id);
        }
        report.applied += 1;
    }
    Ok(())
}
/// One candidate per tick, every necessary condition ordered cheap-first. A
/// cap, daytime or anchor short-circuit happens before any derivation and
/// stays silent exactly like the Go row; only a derived candidate that fails a
/// later gate counts as rejected.
pub(super) fn advance_spawn(
    ctx: &mut TickContext<'_>,
    environment: &EnvironmentState,
    report: &mut PhaseReport,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let residents = resident_keys(ctx).len() as u64;
    let plan = {
        let view = ctx.read();
        plan_spawn(&view, environment, residents)
    };
    match plan {
        SpawnPlan::Silent => Ok(()),
        SpawnPlan::Rejected => {
            report.rejected += 1;
            Ok(())
        }
        SpawnPlan::Derived {
            id,
            dimension,
            candidate,
            home,
        } => insert_spawn(ctx, id, dimension, candidate, home, report, snow),
    }
}
/// One spawn attempt planned against a stable read view, then staged: no
/// candidate, a derived-but-refused candidate, or a derived candidate ready to
/// insert.
pub(super) enum SpawnPlan {
    Silent,
    Rejected,
    Derived {
        id: domain::PassiveId,
        dimension: Dimension,
        candidate: [f32; 3],
        home: BlockPos,
    },
}
/// The read-only half of `advancePassiveSpawn` (`passive_spawn.go`): daytime,
/// anchor set, global cap, anchor dimension, the shared candidate column, the
/// grass spot, the near limit, then the hashed id with its rehash budget.
pub(super) fn plan_spawn(
    view: &AuthorityReadView<'_>,
    environment: &EnvironmentState,
    residents: u64,
) -> SpawnPlan {
    let now = environment.world_time;
    if !phase_is_day(effective_day_phase_at(
        now,
        environment.day_phase_offset,
        environment.season_offset,
    )) {
        return SpawnPlan::Silent;
    }
    let players = active_players(view);
    if players.is_empty() {
        return SpawnPlan::Silent;
    }
    // The global cap is the cheapest precondition after the anchor set: a full
    // world derives no candidate at all.
    if residents >= MAX_PASSIVES {
        return SpawnPlan::Silent;
    }
    let (_, anchor_dimension, anchor_position) = players[(now % players.len() as u64) as usize];
    if anchor_dimension != Dimension::OVERWORLD {
        // Protocol, storage and the passive spawn all require overworld-only
        // cattle (`passive_spawn.go`).
        return SpawnPlan::Rejected;
    }
    let anchor = block_of(anchor_position);
    let base = splitmix64((environment.seed as u64) ^ now);
    let (column_x, column_z) = spawn_column(base, anchor.x(), anchor.z());
    // The observation-backed spot scan stands in for the whole-chunk
    // readiness gate; an unstaged column yields no spot, so no spawn ever
    // invents ground or triggers loading.
    let Some(spot_y) = spawn_column_spot(view, anchor_dimension, column_x, column_z) else {
        return SpawnPlan::Rejected;
    };
    let candidate = [column_x as f32 + 0.5, spot_y as f32, column_z as f32 + 0.5];
    if near_limit_exceeded(view, anchor_dimension, candidate) {
        return SpawnPlan::Rejected;
    }
    // The id is the candidate hash (nonzero); a conflict rehashes along the
    // chain with a bounded budget and never truncates or overwrites the
    // resident set (`passive_spawn.go`).
    let mut id = candidate_hash(environment.seed, now, column_x, spot_y, column_z);
    for _ in 0..SPAWN_REHASH_BUDGET {
        if let Ok(candidate_id) = domain::PassiveId::try_new(id)
            && view.actor(ActorKey::Passive(candidate_id)).is_none()
        {
            return SpawnPlan::Derived {
                id: candidate_id,
                dimension: anchor_dimension,
                candidate,
                home: BlockPos::new(column_x, spot_y, column_z),
            };
        }
        id = splitmix64(id);
    }
    SpawnPlan::Rejected
}
/// Stages the derived candidate with the `fresh` skip flag set: generation
/// happens at the tick boundary before physics, and the newborn integrates
/// from the next tick (`advancePassiveSpawn` fresh convention).
pub(super) fn insert_spawn(
    ctx: &mut TickContext<'_>,
    id: domain::PassiveId,
    dimension: Dimension,
    candidate: [f32; 3],
    home: BlockPos,
    report: &mut PhaseReport,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let record = ActorRecord::try_new(
        ActorKey::Passive(id),
        ActorLifecycle::Active,
        dimension,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(candidate).map_err(|_| ServerError::Internal {
                invariant: "passive spawn staging",
            })?,
            velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
                invariant: "passive spawn staging",
            })?,
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).map_err(|_| ServerError::Internal {
            invariant: "passive spawn staging",
        })?,
        SurvivalState::try_new(SurvivalStateParts {
            health: MAX_HEALTH,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
        })
        .map_err(|_| ServerError::Internal {
            invariant: "passive spawn staging",
        })?,
        ActorBody::Passive(PassiveMob {
            id: id.get(),
            dimension: i32::from(dimension.get()),
            position: candidate,
            velocity: [0.0; 3],
            on_ground: true,
            yaw: 0.0,
            health: f32::from(MAX_HEALTH),
        }),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "passive spawn staging",
    })?;
    ctx.stage(RuleEffect::Actor(record))
        .map_err(|_| ServerError::Internal {
            invariant: "passive spawn staging",
        })?;
    stage_newborn_runtime(
        ctx,
        ActorKey::Passive(id),
        ActorAux::Passive {
            home,
            flee_ticks: 0,
            flee_from: None,
            graze_ticks: 0,
            graze_at: None,
            fresh: true,
        },
    )?;
    // A newborn never inherits a retired same-id tracker; its pending
    // coordinates survive. The reset lands only after both stagings succeed.
    if let Some(book) = snow {
        book.forget(id);
    }
    report.applied += 2;
    report.examined += 1;
    Ok(())
}
/// Topmost-first scan for the first column cell with two air cells above a
/// grass support (`passiveSpawnColumnSpot`); the grass row additionally
/// carries a full collision box, satisfying the shared solid-support probe.
pub(super) fn spawn_column_spot(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    x: i32,
    z: i32,
) -> Option<i32> {
    let mut y = MAX_Y - 2;
    while y > MIN_Y {
        let lower = view.observation(dimension, BlockPos::new(x, y, z));
        if !lower.is_some_and(|observed| observed.block == AIR) {
            y -= 1;
            continue;
        }
        let upper = view.observation(dimension, BlockPos::new(x, y + 1, z));
        if !upper.is_some_and(|observed| observed.block == AIR) {
            y -= 1;
            continue;
        }
        let support = view.observation(dimension, BlockPos::new(x, y - 1, z));
        if !support.is_some_and(|observed| observed.block == GRASS) {
            y -= 1;
            continue;
        }
        return Some(y);
    }
    None
}
/// Refuses the candidate when any active same-dimension player within the
/// 48-block radius already counts 6 passives nearby; all distances compare in
/// the squared domain (`passiveNearLimitExceeded`).
pub(super) fn near_limit_exceeded(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    candidate: [f32; 3],
) -> bool {
    let near_sq = NEAR_RADIUS * NEAR_RADIUS;
    for (_, player_dimension, player_position) in active_players(view) {
        if player_dimension != dimension
            || horizontal_distance_sq(player_position, candidate) > near_sq
        {
            continue;
        }
        let mut count = 0u64;
        for actor in view.actors() {
            if !matches!(actor.key, ActorKey::Passive(_))
                || actor.lifecycle != ActorLifecycle::Active
                || actor.dimension != dimension
            {
                continue;
            }
            if horizontal_distance_sq(actor.motion.position().get(), player_position) <= near_sq {
                count += 1;
            }
        }
        if count >= NEAR_CAP {
            return true;
        }
    }
    false
}
/// `Sampler.HostileCandidateHash`: the passive spawn reuses the candidate hash
/// chain wholesale; the full hash is the id with no hostile-side threshold.
pub(super) fn candidate_hash(seed: i64, tick: u64, x: i32, y: i32, z: i32) -> u64 {
    let hash = splitmix64(splitmix64((seed as u64) ^ tick) ^ (x as u32 as u64) ^ (z as u32 as u64));
    splitmix64(hash ^ (y as u32 as u64))
}
/// `hostileSpawnColumn` (`packages/server/sim/entity/hostile_spawn.go`): the
/// integer-derived radius 24..48 and axis the passive window shares.
pub(super) fn spawn_column(base: u64, anchor_x: i32, anchor_z: i32) -> (i32, i32) {
    let radius = SPAWN_MIN_RADIUS + (base % 25) as i64;
    let axis = ((base >> 32) & 3) as usize;
    let deltas = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)];
    let (dx, dz) = deltas[axis];
    (
        anchor_x + (dx * radius) as i32,
        anchor_z + (dz * radius) as i32,
    )
}
/// Daytime window for spawn admission (`phaseIsDay`,
/// `packages/server/sim/entity/hostile.go`).
pub(super) fn phase_is_day(phase: u16) -> bool {
    (1..=11999).contains(&phase)
}
