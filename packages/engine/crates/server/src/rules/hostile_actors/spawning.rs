use super::*;

/// Publish the bounded actor/runtime pairs only after every geometry and
/// record has been checked, so one refused actor preserves the entire batch.
pub(super) fn stage_entries(
    ctx: &mut TickContext<'_>,
    entries: &[HostileEntry],
) -> Result<usize, ServerError> {
    let mut effects = Vec::with_capacity(entries.len() * 2);
    for entry in entries.iter().filter(|entry| entry.dirty) {
        effects.push(RuleEffect::Actor(entry.record()?));
        effects.push(RuleEffect::Runtime(entry.runtime()));
    }
    let applied = effects.len() / 2;
    if !effects.is_empty() {
        ctx.stage(RuleEffect::Compound(effects))
            .map_err(|_| ServerError::Internal {
                invariant: "hostile batch staging",
            })?;
    }
    Ok(applied)
}
pub(super) fn spawn_admission(
    ctx: &mut TickContext<'_>,
    environment: &EnvironmentState,
    entries: &[HostileEntry],
) -> Result<Option<HostileEntry>, ServerError> {
    // Peaceful difficulty short-circuits at the entry, before any candidate
    // derivation or budget consumption.
    if environment.difficulty == 1 {
        return Ok(None);
    }
    let now = environment.world_time;
    let phase =
        effective_day_phase_at(now, environment.day_phase_offset, environment.season_offset);
    if !(SPAWN_PHASE_START..=SPAWN_PHASE_END).contains(&phase) {
        return Ok(None);
    }
    let players = active_players(&ctx.read())?;
    if players.is_empty() {
        return Ok(None);
    }
    // The global cap is the cheapest world-free gate after the window.
    if entries.len() >= MAX_HOSTILES {
        return Ok(None);
    }
    // The anchor player is the sorted-session pick at `worldtime % len`
    // (`TestHostileSpawnPicksAnchorBySortedSessionAndWorldTime`).
    let anchor = &players[(now % players.len() as u64) as usize];
    let anchor_cell = block_pos_of(anchor.position)?;
    // Candidate column: `SplitMix64(seed ^ time)` derives the radius
    // (24..=48 from the low bits) and one of the four horizontal axes
    // (+X, -X, +Z, -Z from bits 32..34).
    let base = splitmix64((environment.seed as u64) ^ now);
    let radius =
        SPAWN_MIN_RADIUS + (base % (SPAWN_MAX_RADIUS as u64 - SPAWN_MIN_RADIUS as u64 + 1)) as i64;
    let axis = ((base >> 32) & 3) as usize;
    let delta_x = [1i32, -1, 0, 0][axis];
    let delta_z = [0i32, 0, 1, -1][axis];
    let x = anchor_cell
        .x()
        .checked_add(delta_x * radius as i32)
        .ok_or(ServerError::InvalidInput { field: "actor" })?;
    let z = anchor_cell
        .z()
        .checked_add(delta_z * radius as i32)
        .ok_or(ServerError::InvalidInput { field: "actor" })?;

    // The candidate column must resolve to a standing spot on fully
    // observed data (`hostileSpawnColumnSpot`); unobserved cells refuse
    // rather than triggering any load.
    let view = ctx.read();
    let Some(y) = spawn_column_spot(&view, anchor.dimension, x, z)? else {
        return Ok(None);
    };
    // The candidate hash folds the coordinates into the seed-time chain
    // (`sampler.HostileCandidateHash`); its low byte carries the 13/256
    // gate and its residue carries the 2:1 kind dispatch.
    let hash = hostile_candidate_hash(environment.seed, now, x, y, z);
    if hash & 0xFF >= SPAWN_GATE_THRESHOLD {
        return Ok(None);
    }
    let kind = if hash.is_multiple_of(3) {
        HURLER
    } else {
        NIGHTWALKER
    };
    let candidate = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
    // Per-kind local cap inside 48 blocks of any active player.
    if near_limit_exceeded(&players, entries, anchor.dimension, candidate, kind) {
        return Ok(None);
    }
    // The candidate cell must be dark: local block light at most 7.
    if local_block_light(&view, anchor.dimension, BlockPos::new(x, y, z))? > SPAWN_LIGHT_LIMIT {
        return Ok(None);
    }

    // The id is the candidate hash itself; a conflict rehashes along the
    // chain and gives up when the budget is exhausted.
    let mut id = hash;
    for _ in 0..SPAWN_MAX_REHASHES {
        let unique = id != 0 && !entries.iter().any(|entry| entry.id() == id);
        if unique {
            let body = HostileMob {
                id,
                dimension: i32::from(anchor.dimension.get()),
                position: candidate,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: f32::from(MAX_HEALTH),
                attack_cooldown: 0,
                hurt_cooldown: 0,
                burn_cooldown: COOLDOWN_PERIOD_TICKS as u8,
                has_target: false,
                player_id: PlayerId::from_bytes([0u8; 16]),
                next_repath_ticks: 0,
                distant_ticks: 0,
                kind,
            };
            let record = ActorRecord::try_new(
                ActorKey::Hostile(domain::HostileId::try_new(id).map_err(|_| {
                    ServerError::Internal {
                        invariant: "hostile spawn id",
                    }
                })?),
                ActorLifecycle::Active,
                anchor.dimension,
                MotionState::new(MotionStateParts {
                    position: FiniteVec3::try_new(candidate).map_err(|_| {
                        ServerError::Internal {
                            invariant: "hostile spawn position",
                        }
                    })?,
                    velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
                        invariant: "hostile spawn velocity",
                    })?,
                    on_ground: true,
                }),
                LookAngles::try_new(0.0, 0.0).map_err(|_| ServerError::Internal {
                    invariant: "hostile spawn look",
                })?,
                SurvivalState::try_new(SurvivalStateParts {
                    health: MAX_HEALTH,
                    oxygen: 300,
                    hunger: 20,
                    saturation_zero: false,
                    armor_points: 0,
                })
                .map_err(|_| ServerError::Internal {
                    invariant: "hostile spawn survival",
                })?,
                ActorBody::Hostile(body.clone()),
            )
            .map_err(|_| ServerError::Internal {
                invariant: "hostile spawn staging",
            })?;
            return Ok(Some(HostileEntry {
                key: record.key,
                lifecycle: ActorLifecycle::Active,
                dimension: anchor.dimension,
                look: record.look,
                survival: record.survival,
                body,
                burn_cooldown: u32::from(COOLDOWN_PERIOD_TICKS as u8),
                distant_ticks: 0,
                shoot_cooldown: 0,
                fresh: true,
                path: None,
                preserved_runtime: None,
                dirty: true,
                dead: false,
            }));
        }
        id = splitmix64(id);
    }
    Ok(None)
}
/// Top-down column scan for the first two-air-over-support standing spot
/// (`hostileSpawnColumnSpot`): both air cells and the support must come from
/// observed data, the support must not be fluid, and it must provide
/// collision (plants, torches, fluids and snow do not hold a body).
pub(super) fn spawn_column_spot(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    x: i32,
    z: i32,
) -> Result<Option<i32>, ServerError> {
    let mut y = WORLD_MAX_Y - 2;
    while y > WORLD_MIN_Y {
        let lower = observed_block(view, dimension, BlockPos::new(x, y, z))?;
        if lower != Some(AIR) {
            y -= 1;
            continue;
        }
        let upper = observed_block(view, dimension, BlockPos::new(x, y + 1, z))?;
        if upper != Some(AIR) {
            y -= 1;
            continue;
        }
        let support = observed_block(view, dimension, BlockPos::new(x, y - 1, z))?;
        match support {
            Some(block) if !is_fluid(block) && provides_collision(block) => return Ok(Some(y)),
            _ => {
                y -= 1;
            }
        }
    }
    Ok(None)
}
/// Per-kind local cap (`hostileNearLimitExceeded`): for every active
/// same-dimension player within 48 blocks of the candidate, count that
/// player's same-kind same-dimension hostiles inside 48 blocks; any player
/// already at the kind's cap refuses the candidate. Distances stay in the
/// squared domain.
pub(super) fn near_limit_exceeded(
    players: &[PlayerFact],
    entries: &[HostileEntry],
    dimension: Dimension,
    candidate: [f32; 3],
    kind: u8,
) -> bool {
    let near_sq = NEAR_RADIUS * NEAR_RADIUS;
    let limit = if kind == HURLER {
        NEAR_LIMIT_HURLER
    } else {
        NEAR_LIMIT_WALKER
    };
    for player in players {
        if player.dimension != dimension
            || horizontal_distance_sq(player.position, candidate) > near_sq
        {
            continue;
        }
        let count = entries
            .iter()
            .filter(|entry| {
                entry.kind() == kind
                    && entry.dimension == dimension
                    && horizontal_distance_sq(entry.position(), player.position) <= near_sq
            })
            .count();
        if count >= limit {
            return true;
        }
    }
    false
}
/// The repository's shared SplitMix64 mixer (`sampler.SplitMix64` in
/// `packages/server/updates/sampler.go`, identical to the environment
/// provider's copy).
pub(super) fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
/// Candidate hash (`sampler.HostileCandidateHash` in
/// `packages/server/updates/sampler.go`): the seed-time base folded with the
/// zero-extended coordinates; the low byte carries the spawn gate, the
/// residue the kind dispatch, and the value itself the spawned id.
pub(super) fn hostile_candidate_hash(seed: i64, tick: u64, x: i32, y: i32, z: i32) -> u64 {
    let hash = splitmix64((seed as u64) ^ tick);
    let hash = splitmix64(hash ^ (x as u32 as u64) ^ (z as u32 as u64));
    splitmix64(hash ^ (y as u32 as u64))
}
