use super::*;

const PASSIVE_SPAWN_SALT: u64 = 0x5041_5353_5350_574E;
const PASSIVE_KIND_SALT: u64 = 0x5041_5353_4B49_4E44;
const SPAWN_MIN_DISTANCE_SQ: f32 = 24.0 * 24.0;
const SPAWN_MAX_DISTANCE_SQ: f32 = 128.0 * 128.0;
const SPAWN_CHUNK_DISTANCE_SQ: f64 = 128.0 * 128.0;
const SPAWN_ANCHOR_CHUNK_RADIUS: i64 = 8;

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

pub(super) fn admit_residents(
    ctx: &mut TickContext<'_>,
    keys: &[ActorKey],
    report: &mut PhaseReport,
    mut snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    for &key in keys {
        if ctx.read().runtime(key).is_some() {
            continue;
        }
        stage_runtime(ctx, key, ActorAux::Passive(PassiveAux::restored()))?;
        if let Some(book) = snow.as_deref_mut()
            && let ActorKey::Passive(id) = key
        {
            book.forget(id);
        }
        report.applied += 1;
    }
    Ok(())
}

pub(super) fn advance_spawn(
    ctx: &mut TickContext<'_>,
    environment: &EnvironmentState,
    players: &[PassivePlayerFact],
    keys: &mut Vec<ActorKey>,
    report: &mut PhaseReport,
    mut snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let now = environment.world_time;
    if !now.is_multiple_of(CREATURE_SPAWN_INTERVAL) || keys.len() >= MAX_PASSIVES {
        return Ok(());
    }
    let overworld_players: Vec<PassivePlayerFact> = players
        .iter()
        .copied()
        .filter(|player| player.dimension == Dimension::OVERWORLD)
        .collect();
    if overworld_players.is_empty() {
        return Ok(());
    }
    let anchor = overworld_players
        [((now / CREATURE_SPAWN_INTERVAL) % overworld_players.len() as u64) as usize];
    let anchor_cell = block_pos_of(anchor.position)?;
    let anchor_cx = i64::from(anchor_cell.x() >> 4);
    let anchor_cz = i64::from(anchor_cell.z() >> 4);

    let (base_x, base_z, cap, domain_kind, kind, min_pack, max_pack, mut walk_hash) = {
        let view = ctx.read();
        let mut spawnable_chunks = 0usize;
        for key in view.ready_chunk_keys() {
            if key.dimension != Dimension::OVERWORLD {
                continue;
            }
            let cx = f64::from(key.pos.x()) * 16.0 + 8.0;
            let cz = f64::from(key.pos.z()) * 16.0 + 8.0;
            let near_any = overworld_players.iter().any(|player| {
                let dx = cx - f64::from(player.position[0]);
                let dz = cz - f64::from(player.position[2]);
                dx * dx + dz * dz < SPAWN_CHUNK_DISTANCE_SQ
            });
            if near_any {
                spawnable_chunks += 1;
            }
        }
        let cap = spawn_category_cap(CREATURE_CATEGORY_LIMIT, spawnable_chunks, MAX_PASSIVES);
        if keys.len() >= cap {
            return Ok(());
        }
        let mut anchor_chunks: Vec<ChunkPos> = Vec::with_capacity(spawnable_chunks.min(289));
        for key in view.ready_chunk_keys() {
            if key.dimension != Dimension::OVERWORLD
                || (i64::from(key.pos.x()) - anchor_cx).abs() > SPAWN_ANCHOR_CHUNK_RADIUS
                || (i64::from(key.pos.z()) - anchor_cz).abs() > SPAWN_ANCHOR_CHUNK_RADIUS
            {
                continue;
            }
            let cx = f64::from(key.pos.x()) * 16.0 + 8.0;
            let cz = f64::from(key.pos.z()) * 16.0 + 8.0;
            let near_any = overworld_players.iter().any(|player| {
                let dx = cx - f64::from(player.position[0]);
                let dz = cz - f64::from(player.position[2]);
                dx * dx + dz * dz < SPAWN_CHUNK_DISTANCE_SQ
            });
            if near_any {
                anchor_chunks.push(key.pos);
            }
        }
        if anchor_chunks.is_empty() {
            return Ok(());
        }
        anchor_chunks.sort_unstable_by_key(|pos| (pos.x(), pos.z()));

        let h0 = splitmix64((environment.seed as u64) ^ now ^ PASSIVE_SPAWN_SALT);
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
        let Some(highest) = view.highest_non_air(Dimension::OVERWORLD, x, z) else {
            report.rejected += 1;
            return Ok(());
        };
        let anchor_y = highest
            .saturating_add(1)
            .clamp(WORLD_MIN_Y, WORLD_MAX_Y - 1);
        let anchor_biome = view
            .biome(Dimension::OVERWORLD, BlockPos::new(x, anchor_y, z))
            .unwrap_or(domain::BiomeId::PLAINS);
        let Some((domain_kind, min_pack, max_pack)) =
            world::select_passive_spawn(anchor_biome, splitmix64(h1 ^ PASSIVE_KIND_SALT))
        else {
            report.rejected += 1;
            return Ok(());
        };
        let kind = match domain_kind {
            domain::PassiveKind::Cow => PassiveKind::Cow,
            domain::PassiveKind::Chicken => PassiveKind::Chicken,
        };
        (
            x,
            z,
            cap,
            domain_kind,
            kind,
            min_pack,
            max_pack,
            splitmix64(h1),
        )
    };

    let profile = kind.profile();
    let remaining = cap.saturating_sub(keys.len());
    let span = u64::from(max_pack.saturating_sub(min_pack)) + 1;
    let desired_pack = (usize::from(min_pack) + (walk_hash % span) as usize).min(remaining);

    let mut light_scratch = ctx.take_mob_light_scratch().unwrap_or_default();
    let plan_result = (|| -> Result<Vec<(domain::PassiveId, [f32; 3])>, ServerError> {
        let view = ctx.read();
        let Some((anchor_y, anchor_pos)) = validate_spawn_column(
            &view,
            &overworld_players,
            &mut light_scratch,
            profile,
            domain_kind,
            base_x,
            base_z,
        )?
        else {
            return Ok(Vec::new());
        };
        let mut planned = Vec::with_capacity(desired_pack);
        let Some(anchor_id) = unique_passive_id(PassiveIdRequest {
            view: &view,
            planned: &planned,
            seed: environment.seed,
            now,
            x: base_x,
            y: anchor_y,
            z: base_z,
            member: 0,
        }) else {
            return Ok(Vec::new());
        };
        planned.push((anchor_id, anchor_pos));

        let mut cur_x = base_x;
        let mut cur_z = base_z;
        for member in 1..desired_pack {
            let r1 = splitmix64(walk_hash);
            let r2 = splitmix64(r1);
            let r3 = splitmix64(r2);
            let r4 = splitmix64(r3);
            walk_hash = r4;
            let dx = (r1 % 6) as i32 - (r2 % 6) as i32;
            let dz = (r3 % 6) as i32 - (r4 % 6) as i32;
            cur_x = cur_x.saturating_add(dx);
            cur_z = cur_z.saturating_add(dz);
            let Some((y, pos)) = validate_spawn_column(
                &view,
                &overworld_players,
                &mut light_scratch,
                profile,
                domain_kind,
                cur_x,
                cur_z,
            )?
            else {
                continue;
            };
            if let Some(id) = unique_passive_id(PassiveIdRequest {
                view: &view,
                planned: &planned,
                seed: environment.seed,
                now,
                x: cur_x,
                y,
                z: cur_z,
                member: member as u64,
            }) {
                planned.push((id, pos));
            }
        }
        Ok(planned)
    })();
    ctx.restore_mob_light_scratch(Some(light_scratch));

    let planned = plan_result?;
    if planned.is_empty() {
        report.rejected += 1;
        return Ok(());
    }
    for (id, candidate) in planned {
        insert_spawn(
            ctx,
            id,
            kind,
            Dimension::OVERWORLD,
            candidate,
            report,
            snow.as_deref_mut(),
        )?;
        keys.push(ActorKey::Passive(id));
    }
    keys.sort();
    Ok(())
}

fn validate_spawn_column(
    view: &AuthorityReadView<'_>,
    overworld_players: &[PassivePlayerFact],
    light_scratch: &mut crate::rules::mobs::light::MobLightScratch,
    profile: &MobProfile,
    domain_kind: domain::PassiveKind,
    x: i32,
    z: i32,
) -> Result<Option<(i32, [f32; 3])>, ServerError> {
    let Some(y) = find_animal_spawn_y(view, Dimension::OVERWORLD, profile, x, z) else {
        return Ok(None);
    };
    let cell = BlockPos::new(x, y, z);
    // Reject columns whose persisted biome forbids this pack's species.
    if !view.biome(Dimension::OVERWORLD, cell).is_some_and(|biome| {
        world::biome_profile(biome)
            .passive_spawns
            .iter()
            .any(|entry| entry.kind == domain_kind)
    }) {
        return Ok(None);
    }
    let candidate = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
    let mut nearest_sq: Option<f32> = None;
    for player in overworld_players {
        let dist_sq = distance_sq_3d(candidate, player.position);
        if dist_sq < SPAWN_MIN_DISTANCE_SQ {
            return Ok(None);
        }
        nearest_sq = Some(match nearest_sq {
            Some(current) if current <= dist_sq => current,
            _ => dist_sq,
        });
    }
    if !nearest_sq.is_some_and(|sq| sq <= SPAWN_MAX_DISTANCE_SQ) {
        return Ok(None);
    }
    let sky_light = local_sky_light(view, Dimension::OVERWORLD, cell, light_scratch)?;
    let block_light = if sky_light <= 8 {
        local_block_light(view, Dimension::OVERWORLD, cell, light_scratch)?
    } else {
        0
    };
    if !is_bright_for_animal(sky_light, block_light) {
        return Ok(None);
    }
    Ok(Some((y, candidate)))
}

fn find_animal_spawn_y(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    profile: &MobProfile,
    x: i32,
    z: i32,
) -> Option<i32> {
    let highest = view.highest_non_air(dimension, x, z)?;
    let min_y = WORLD_MIN_Y + 1;
    let max_y = highest.saturating_add(1).min(WORLD_MAX_Y - 2);
    if max_y < min_y {
        return None;
    }
    let needs_head = profile.height > 1.0;
    let mut head = view.block(dimension, BlockPos::new(x, max_y + 1, z))?;
    let mut feet = view.block(dimension, BlockPos::new(x, max_y, z))?;
    for y in (min_y..=max_y).rev() {
        let below = view.block(dimension, BlockPos::new(x, y - 1, z))?;
        if is_animal_spawn_surface(below)
            && is_valid_mob_spawn_clearance(feet)
            && (!needs_head || is_valid_mob_spawn_clearance(head))
        {
            return Some(y);
        }
        head = feet;
        feet = below;
    }
    None
}

struct PassiveIdRequest<'a, 'view> {
    view: &'a AuthorityReadView<'view>,
    planned: &'a [(domain::PassiveId, [f32; 3])],
    seed: i64,
    now: u64,
    x: i32,
    y: i32,
    z: i32,
    member: u64,
}

fn unique_passive_id(request: PassiveIdRequest<'_, '_>) -> Option<domain::PassiveId> {
    let PassiveIdRequest {
        view,
        planned,
        seed,
        now,
        x,
        y,
        z,
        member,
    } = request;
    let mut id = candidate_hash(seed, now, x, y, z, member);
    for _ in 0..SPAWN_REHASH_BUDGET {
        if let Ok(candidate_id) = domain::PassiveId::try_new(id)
            && view.actor(ActorKey::Passive(candidate_id)).is_none()
            && !planned
                .iter()
                .any(|(existing, _)| *existing == candidate_id)
        {
            return Some(candidate_id);
        }
        id = splitmix64(id);
    }
    None
}

fn candidate_hash(seed: i64, tick: u64, x: i32, y: i32, z: i32, member: u64) -> u64 {
    let hash = splitmix64(splitmix64((seed as u64) ^ tick) ^ (x as u32 as u64) ^ (z as u32 as u64));
    splitmix64(splitmix64(hash ^ (y as u32 as u64)) ^ member)
}

fn insert_spawn(
    ctx: &mut TickContext<'_>,
    id: domain::PassiveId,
    kind: PassiveKind,
    dimension: Dimension,
    candidate: [f32; 3],
    report: &mut PhaseReport,
    snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    let profile = kind.profile();
    let wire_health = domain::survival::health_to_wire(profile.max_health);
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
            health: wire_health,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: domain::combat::MAX_ATTACK_TICKER,
            freeze_ticks: 0,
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
            health: profile.max_health,
            kind: kind.to_wire(),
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
        ActorAux::Passive(PassiveAux::fresh()),
    )?;
    if let Some(book) = snow {
        book.forget(id);
    }
    report.applied += 2;
    report.examined += 1;
    Ok(())
}
