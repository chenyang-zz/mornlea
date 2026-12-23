use super::*;
use crate::rules::mobs::loot::{death_block, death_origin, ring_order_key};

/// Terminates every resident whose health reached zero alongside its fixed
/// loot (`settlePassiveDeaths` with `dropPassiveLoot`). The lifecycle is
/// terminal: a dead record is excluded from every later pass, so a removed
/// cow can never resurrect late. The loot stages in the same `Compound` as
/// the `Dead` record; an all-full ring or an unlocatable death stays lootless
/// with the death still completing, exactly like the movement fall-out path.
pub(super) fn settle_deaths(
    ctx: &mut TickContext<'_>,
    report: &mut PhaseReport,
    mut snow: Option<&mut PassiveSnowBook>,
) -> Result<(), ServerError> {
    for key in resident_keys(ctx) {
        let Some(record) = ctx.read().actor(key).cloned() else {
            continue;
        };
        if record.survival.health() != 0 {
            continue;
        }
        settle_dead_with_loot(ctx, &record)?;
        if let Some(book) = snow.as_deref_mut()
            && let ActorKey::Passive(id) = record.key
        {
            // Only the tracker slot clears; the coordinates this resident
            // queued earlier in the tick still settle after death.
            book.forget(id);
        }
        report.applied += 1;
    }
    Ok(())
}
/// Stages one terminal record with its fixed beef batch. The first ready ring
/// chunk whose rehearsal succeeds takes the batch beside the `Dead` staging;
/// lootless deaths reuse the plain termination below, so fall-out
/// (`advancePassiveMovement` removal threshold) and death settlement share one
/// terminal shape.
pub(super) fn settle_dead_with_loot(
    ctx: &mut TickContext<'_>,
    record: &ActorRecord,
) -> Result<(), ServerError> {
    if let Some(batch) = rehearse_beef(ctx, record) {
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
/// First-fit rehearsal of the fixed beef batch over the death-dimension ready
/// chunks in ring order (`dropPassiveLoot` over `deathDropChunks`): the death
/// chunk first, then outward rings. `None` skips the rehearsal (invalid pose)
/// or omits the loot (below-floor column, all-full ring) with the death still
/// completing.
pub(super) fn rehearse_beef(ctx: &TickContext<'_>, record: &ActorRecord) -> Option<DropBatch> {
    let view = ctx.read();
    let delay = view
        .environment()
        .map(|environment| environment.tunables.drop_pickup_delay_ticks())?;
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
            vec![ItemStack {
                item: ITEM_RAW_BEEF,
                count: 1,
                durability: 0,
            }],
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
/// Stages the terminal record for one resident.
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
/// Builds the terminal record for one resident without staging it, so the
/// loot path can share the exact termination the lootless paths stage.
pub(super) fn dead_record(record: &ActorRecord) -> Result<ActorRecord, ServerError> {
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
/// Stages the advanced pose on both lanes the passive owns: the actor record
/// (motion, facing and the mirrored save body) and the runtime aux.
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
