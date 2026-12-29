use super::*;

const COW_DROP_SALT: u64 = 0x434F_5744_524F_5021;
const COW_LEATHER_SALT: u64 = 0x434F_574C_4541_5448;
const CHICKEN_DROP_SALT: u64 = 0x4348_4943_4B45_4E21;

fn cow_raw_beef_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ COW_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    1 + (hash % 3) as u8
}

fn cow_leather_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ COW_LEATHER_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (hash % 3) as u8
}

fn chicken_feather_count(seed: i64, world_time: u64, id: u64) -> u8 {
    let mut hash = splitmix64((seed as u64) ^ CHICKEN_DROP_SALT);
    hash = splitmix64(hash ^ world_time);
    hash = splitmix64(hash ^ id);
    (hash % 3) as u8
}

pub(super) fn settle_deaths(
    ctx: &mut TickContext<'_>,
    keys: &[ActorKey],
    environment: &EnvironmentState,
    report: &mut PhaseReport,
    mut snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    for &key in keys {
        let Some(record) = ctx.read().actor(key).cloned() else {
            continue;
        };
        if record.lifecycle != ActorLifecycle::Active || record.survival.health() != 0 {
            continue;
        }
        settle_dead_with_loot(ctx, &record, environment)?;
        if let Some(book) = snow.as_deref_mut()
            && let ActorKey::Passive(id) = record.key
        {
            book.forget(id);
        }
        report.applied += 1;
    }
    Ok(())
}

fn settle_dead_with_loot(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
    environment: &EnvironmentState,
) -> Result<(), ServerError> {
    if let Some(batch) = rehearse_loot(ctx, record, environment) {
        let dead = dead_record(record)?;
        ctx.stage(RuleEffect::Compound(vec![
            RuleEffect::Actor(dead),
            RuleEffect::Drops(batch),
        ]))
        .map_err(|_| ServerError::Internal {
            invariant: "passive death staging",
        })?;
        return Ok(());
    }
    stage_dead(ctx, record)
}

fn rehearse_loot(
    ctx: &TickContext<'_>,
    record: &ActorRecord,
    environment: &EnvironmentState,
) -> Option<DropBatch> {
    let ActorKey::Passive(id) = record.key else {
        return None;
    };
    let ActorBody::Passive(body) = &record.body else {
        return None;
    };
    let kind = PassiveKind::from_wire(body.kind).unwrap_or(PassiveKind::Cow);
    let mut stacks = Vec::with_capacity(2);
    match kind {
        PassiveKind::Cow => {
            let beef = cow_raw_beef_count(environment.seed, environment.world_time, id.get());
            if beef > 0 {
                stacks.push(ItemStack {
                    item: ITEM_RAW_BEEF,
                    count: beef,
                    durability: 0,
                });
            }
            let leather = cow_leather_count(environment.seed, environment.world_time, id.get());
            if leather > 0 {
                stacks.push(ItemStack {
                    item: ITEM_LEATHER,
                    count: leather,
                    durability: 0,
                });
            }
        }
        PassiveKind::Chicken => {
            let feathers =
                chicken_feather_count(environment.seed, environment.world_time, id.get());
            if feathers > 0 {
                stacks.push(ItemStack {
                    item: ITEM_FEATHER,
                    count: feathers,
                    durability: 0,
                });
            }
        }
    }
    if stacks.is_empty() {
        return None;
    }
    let view = ctx.read();
    let delay = environment.tunables.drop_pickup_delay_ticks();
    let tick = view.tick();
    let block = death_block(record.motion.position().get())?;
    let center = ChunkPos::new(block.x() >> 4, block.z() >> 4);
    let mut candidates: Vec<ChunkKey> = view
        .ready_chunk_keys()
        .into_iter()
        .filter(|key| key.dimension == record.dimension)
        .collect();
    candidates.sort_by_key(|key| ring_order_key(center, key.pos));
    for key in candidates {
        let origin = death_origin(block, key.pos)?;
        let Ok(batch) = DropBatch::try_new(
            DropSource::Death {
                actor: record.key,
                tick,
            },
            record.dimension,
            origin,
            stacks.clone(),
            delay,
        ) else {
            continue;
        };
        if view.check_drop_batch(&batch).is_ok() {
            return Some(batch);
        }
    }
    None
}

pub(super) fn stage_dead(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
) -> Result<(), ServerError> {
    let dead = dead_record(record)?;
    ctx.stage(RuleEffect::Actor(dead))
        .map_err(|_| ServerError::Internal {
            invariant: "passive lifecycle staging",
        })?;
    Ok(())
}

fn dead_record(record: &ActorRecord) -> Result<ActorRecord, ServerError> {
    let mut body = match &record.body {
        ActorBody::Passive(body) => body.clone(),
        _ => {
            return Err(ServerError::Internal {
                invariant: "passive lifecycle body",
            });
        }
    };
    body.health = 0.0;
    ActorRecord::try_new(
        record.key,
        ActorLifecycle::Dead,
        record.dimension,
        record.motion,
        record.look,
        record.survival,
        ActorBody::Passive(body),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "passive lifecycle staging",
    })
}

fn neutral_passive_runtime(key: ActorKey, aux: ActorAux) -> ActorRuntime {
    ActorRuntime {
        key,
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
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        aux,
    }
}

pub(super) fn stage_newborn_runtime(
    ctx: &mut TickContext<'_>,
    key: ActorKey,
    aux: ActorAux,
) -> Result<(), ServerError> {
    ctx.stage(RuleEffect::Runtime(neutral_passive_runtime(key, aux)))
        .map_err(|_| ServerError::Internal {
            invariant: "passive lifecycle staging",
        })
}

pub(super) fn stage_runtime(
    ctx: &mut TickContext<'_>,
    key: ActorKey,
    aux: ActorAux,
) -> Result<(), ServerError> {
    let runtime = match ctx.read().runtime(key) {
        Some(existing) => {
            let mut next = existing.clone();
            next.key = key;
            next.aux = aux;
            next
        }
        None => neutral_passive_runtime(key, aux),
    };
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "passive lifecycle staging",
        })
}

pub(super) fn stage_passive(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
    pose: Pose,
    aux: ActorAux,
) -> Result<(), ServerError> {
    let mut body = match &record.body {
        ActorBody::Passive(body) => body.clone(),
        _ => {
            return Err(ServerError::Internal {
                invariant: "passive lifecycle body",
            });
        }
    };
    body.position = pose.position;
    body.velocity = pose.velocity;
    body.on_ground = pose.on_ground;
    body.yaw = pose.yaw;
    let advanced = ActorRecord::try_new(
        record.key,
        record.lifecycle,
        record.dimension,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(pose.position).map_err(|_| ServerError::Internal {
                invariant: "passive lifecycle staging",
            })?,
            velocity: FiniteVec3::try_new(pose.velocity).map_err(|_| ServerError::Internal {
                invariant: "passive lifecycle staging",
            })?,
            on_ground: pose.on_ground,
        }),
        LookAngles::try_new(pose.yaw, 0.0).map_err(|_| ServerError::Internal {
            invariant: "passive lifecycle staging",
        })?,
        record.survival,
        ActorBody::Passive(body),
    )
    .map_err(|_| ServerError::Internal {
        invariant: "passive lifecycle staging",
    })?;
    ctx.stage(RuleEffect::Actor(advanced))
        .map_err(|_| ServerError::Internal {
            invariant: "passive lifecycle staging",
        })?;
    stage_runtime(ctx, record.key, aux)
}
