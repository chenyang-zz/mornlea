use super::*;

const SPAWN_MIN_DISTANCE_SQ: f32 = 24.0 * 24.0;
const SPAWN_MAX_DISTANCE_SQ: f32 = 128.0 * 128.0;
const SPAWN_CHUNK_DISTANCE_SQ: f64 = 128.0 * 128.0;
const SPAWN_ANCHOR_CHUNK_RADIUS: i64 = 8;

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
    players: &[PlayerFact],
    entries: &[HostileEntry],
) -> Result<Option<HostileEntry>, ServerError> {
    let difficulty =
        SurvivalDifficulty::from_wire(environment.difficulty).unwrap_or(SurvivalDifficulty::Normal);
    if difficulty == SurvivalDifficulty::Peaceful
        || players.is_empty()
        || entries.len() >= MAX_HOSTILES
    {
        return Ok(None);
    }

    let now = environment.world_time;
    let anchor = &players[(now % players.len() as u64) as usize];
    let dimension = anchor.dimension;
    let anchor_cell = block_pos_of(anchor.position)?;
    let anchor_cx = i64::from(anchor_cell.x() >> 4);
    let anchor_cz = i64::from(anchor_cell.z() >> 4);

    let candidate_cell = {
        let view = ctx.read();
        let mut spawnable_chunks = 0usize;
        for key in view.ready_chunk_keys() {
            if key.dimension != dimension {
                continue;
            }
            let cx = f64::from(key.pos.x()) * 16.0 + 8.0;
            let cz = f64::from(key.pos.z()) * 16.0 + 8.0;
            let near_any = players.iter().any(|p| {
                if p.dimension != dimension {
                    return false;
                }
                let dx = cx - f64::from(p.position[0]);
                let dz = cz - f64::from(p.position[2]);
                dx * dx + dz * dz < SPAWN_CHUNK_DISTANCE_SQ
            });
            if near_any {
                spawnable_chunks += 1;
            }
        }
        let cap = spawn_category_cap(MONSTER_CATEGORY_LIMIT, spawnable_chunks, MAX_HOSTILES);
        if entries.len() >= cap {
            return Ok(None);
        }
        let mut anchor_chunks: Vec<ChunkPos> = Vec::with_capacity(spawnable_chunks.min(289));
        for key in view.ready_chunk_keys() {
            if key.dimension != dimension
                || (i64::from(key.pos.x()) - anchor_cx).abs() > SPAWN_ANCHOR_CHUNK_RADIUS
                || (i64::from(key.pos.z()) - anchor_cz).abs() > SPAWN_ANCHOR_CHUNK_RADIUS
            {
                continue;
            }
            let cx = f64::from(key.pos.x()) * 16.0 + 8.0;
            let cz = f64::from(key.pos.z()) * 16.0 + 8.0;
            let near_any = players.iter().any(|p| {
                if p.dimension != dimension {
                    return false;
                }
                let dx = cx - f64::from(p.position[0]);
                let dz = cz - f64::from(p.position[2]);
                dx * dx + dz * dz < SPAWN_CHUNK_DISTANCE_SQ
            });
            if near_any {
                anchor_chunks.push(key.pos);
            }
        }
        if anchor_chunks.is_empty() {
            return Ok(None);
        }
        anchor_chunks.sort_unstable_by_key(|pos| (pos.x(), pos.z()));

        let h0 = splitmix64((environment.seed as u64) ^ now);
        let chunk = anchor_chunks[(h0 as usize) % anchor_chunks.len()];
        let h1 = splitmix64(h0);
        let rx = (h1 & 15) as i32;
        let rz = ((h1 >> 4) & 15) as i32;
        let x = chunk
            .x()
            .checked_mul(16)
            .and_then(|base| base.checked_add(rx))
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        let z = chunk
            .z()
            .checked_mul(16)
            .and_then(|base| base.checked_add(rz))
            .ok_or(ServerError::InvalidInput { field: "actor" })?;
        let Some(highest) = view.highest_non_air(dimension, x, z) else {
            return Ok(None);
        };
        let min_y = WORLD_MIN_Y + 1;
        let max_y = highest.saturating_add(1).min(WORLD_MAX_Y - 2);
        if max_y < min_y {
            return Ok(None);
        }
        let span = (max_y - min_y + 1) as u64;
        let y_seed = min_y + (splitmix64(h1) % span) as i32;
        let Some(y) = find_monster_spawn_y(&view, dimension, x, z, y_seed, max_y) else {
            return Ok(None);
        };
        BlockPos::new(x, y, z)
    };

    let candidate = [
        candidate_cell.x() as f32 + 0.5,
        candidate_cell.y() as f32,
        candidate_cell.z() as f32 + 0.5,
    ];
    let Some(nearest_sq) = nearest_player_dist_sq_3d(players, dimension, candidate) else {
        return Ok(None);
    };
    if !(SPAWN_MIN_DISTANCE_SQ..=SPAWN_MAX_DISTANCE_SQ).contains(&nearest_sq) {
        return Ok(None);
    }

    let hash = hostile_candidate_hash(
        environment.seed,
        now,
        candidate_cell.x(),
        candidate_cell.y(),
        candidate_cell.z(),
    );
    let sky_roll = (hash >> 8) as u8;
    let light_roll = (hash >> 16) as u8;
    let phase =
        effective_day_phase_at(now, environment.day_phase_offset, environment.season_offset);
    let darken = sky_darken(phase, environment.weather == Weather::Thunder);

    let mut light_scratch = ctx.take_mob_light_scratch().unwrap_or_default();
    let dark_result = (|| -> Result<bool, ServerError> {
        let view = ctx.read();
        let sky_light = local_sky_light(&view, dimension, candidate_cell, &mut light_scratch)?;
        if !is_dark_enough_for_monster(sky_light, 0, darken, sky_roll, light_roll) {
            return Ok(false);
        }
        let block_light = local_block_light(&view, dimension, candidate_cell, &mut light_scratch)?;
        Ok(is_dark_enough_for_monster(
            sky_light,
            block_light,
            darken,
            sky_roll,
            light_roll,
        ))
    })();
    ctx.restore_mob_light_scratch(Some(light_scratch));
    if !dark_result? {
        return Ok(None);
    }

    let biome =
        ctx.read()
            .biome(dimension, candidate_cell)
            .unwrap_or(if dimension == Dimension::DEPTHS {
                domain::BiomeId::DEPTHS
            } else {
                domain::BiomeId::PLAINS
            });
    let Some(domain_kind) = world::select_hostile_spawn(biome, hash) else {
        return Ok(None);
    };
    let kind = match domain_kind {
        domain::HostileKind::Nightwalker => HostileKind::Nightwalker,
        domain::HostileKind::BoneThrower => HostileKind::BoneThrower,
        domain::HostileKind::Creeper => HostileKind::Creeper,
    };
    let profile = kind.profile();

    let mut id = hash;
    for _ in 0..SPAWN_MAX_REHASHES {
        let unique = id != 0 && !entries.iter().any(|entry| entry.id() == id);
        if unique {
            let body = HostileMob {
                id,
                dimension: i32::from(dimension.get()),
                position: candidate,
                velocity: [0.0; 3],
                on_ground: true,
                yaw: 0.0,
                health: profile.max_health,
                attack_cooldown: 0,
                hurt_cooldown: 0,
                fire_ticks: 0,
                has_target: false,
                player_id: PlayerId::from_bytes([0u8; 16]),
                next_repath_ticks: 0,
                no_action_ticks: 0,
                kind: kind.to_wire(),
            };
            let record = ActorRecord::try_new(
                ActorKey::Hostile(domain::HostileId::try_new(id).map_err(|_| {
                    ServerError::Internal {
                        invariant: "hostile spawn id",
                    }
                })?),
                ActorLifecycle::Active,
                dimension,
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
                    health: domain::survival::health_to_wire(profile.max_health),
                    oxygen: 300,
                    hunger: 20,
                    saturation_zero: false,
                    armor_points: 0,
                    attack_ticker: domain::combat::MAX_ATTACK_TICKER,
                    freeze_ticks: 0,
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
                dimension,
                look: record.look,
                survival: record.survival,
                body,
                aux: HostileAux::fresh(),
                combat: CombatRuntime::default(),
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

fn find_monster_spawn_y(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    x: i32,
    z: i32,
    y_seed: i32,
    max_y: i32,
) -> Option<i32> {
    let mut below = view.block(dimension, BlockPos::new(x, y_seed - 1, z))?;
    let mut feet = view.block(dimension, BlockPos::new(x, y_seed, z))?;
    for y in y_seed..=max_y {
        let head = view.block(dimension, BlockPos::new(x, y + 1, z))?;
        if is_monster_spawn_surface(below)
            && is_valid_mob_spawn_clearance(feet)
            && is_valid_mob_spawn_clearance(head)
        {
            return Some(y);
        }
        below = feet;
        feet = head;
    }
    None
}

fn hostile_candidate_hash(seed: i64, tick: u64, x: i32, y: i32, z: i32) -> u64 {
    let hash = splitmix64((seed as u64) ^ tick);
    let hash = splitmix64(hash ^ (x as u32 as u64) ^ (z as u32 as u64));
    splitmix64(hash ^ (y as u32 as u64))
}
