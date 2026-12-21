use super::*;

/// Full health (`core.MaxHealth`, `packages/shared/core/health.go`).
pub(super) const MAX_HEALTH: u8 = 20;
/// Fixed respawn hunger (`core.MaxHunger`, `packages/shared/core/hunger.go`).
pub(super) const MAX_HUNGER: u8 = 20;
/// Full oxygen (`core.MaxOxygenTicks`, `packages/shared/core/health.go`).
pub(super) const MAX_OXYGEN: u16 = 300;
/// Fixed new/respawn saturation (`core.InitialSaturationMilli`,
/// `packages/shared/core/hunger.go`).
pub(super) const INITIAL_SATURATION_MILLI: u16 = 5_000;
/// Anchor respawn height (`core.MaxY + 1`, `packages/shared/core/pos.go`):
/// the anchor column stands above the buildable span, so the reset pose
/// always falls back into the world instead of inside a block.
pub(super) const ANCHOR_RESPAWN_Y: f32 = 321.0;
/// One actor's settlement shape. A refused stage leaves nothing behind by
/// construction (the context validates a `Compound` before applying it), so
/// a skipped actor retries automatically on the next tick.
pub(super) enum Settlement {
    Settled,
    Skipped,
    /// The death settled but the teleport lane refused: the report counts the
    /// actor both settled and rejected, so the partial settlement stays
    /// visible.
    Partial,
}
/// Settles zero-health hostiles in hostile-ID ascending order, then zero-health
/// legacy players in session order (`tick.go`). Actual source players wait for
/// the following serial consumer. One-time gates admit only still-`Active`
/// records, excluding already-`Dead` hostiles and reset `Respawning` players.
pub(super) fn settle_deaths(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let mut dying_hostiles = Vec::new();
    let mut dying_players = Vec::new();
    for actor in ctx.read().actors() {
        if actor.survival.health() != 0 || actor.lifecycle != ActorLifecycle::Active {
            continue;
        }
        match actor.key {
            ActorKey::Hostile(_) => dying_hostiles.push(actor.key),
            ActorKey::Player(session) if !ctx.source_player_death_deferred(session) => {
                dying_players.push(actor.key);
            }
            _ => {}
        }
    }
    dying_hostiles.sort_unstable();
    dying_players.sort_unstable();
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    if dying_hostiles.is_empty() && dying_players.is_empty() {
        return Ok(report);
    }
    let environment = ctx
        .read()
        .environment()
        .cloned()
        .ok_or(ServerError::Internal {
            invariant: "death environment",
        })?;
    for key in dying_hostiles {
        report.examined += 1;
        match settle_hostile_death(ctx, &environment, key)? {
            Settlement::Settled => report.applied += 1,
            Settlement::Skipped => report.rejected += 1,
            Settlement::Partial => {
                report.applied += 1;
                report.rejected += 1;
            }
        }
    }
    for key in dying_players {
        report.examined += 1;
        match settle_player_death(ctx, &environment, key)? {
            Settlement::Settled => report.applied += 1,
            Settlement::Skipped => report.rejected += 1,
            Settlement::Partial => {
                report.applied += 1;
                report.rejected += 1;
            }
        }
    }
    Ok(report)
}
/// Settles one hostile death with its deterministic loot in the same
/// `Compound` (`settleHostileDeaths` with `dropHostileLoot`): an empty batch
/// skips the rehearsal, an all-full ring omits the loot, and the `Dead` record
/// still stages either way.
pub(super) fn settle_hostile_death(
    ctx: &mut TickContext<'_>,
    environment: &EnvironmentState,
    key: ActorKey,
) -> Result<Settlement, ServerError> {
    const REFUSAL: ServerError = ServerError::Internal {
        invariant: "death hostile staging",
    };
    let Some(record) = ctx.read().actor(key).cloned() else {
        return Ok(Settlement::Skipped);
    };
    if record.lifecycle != ActorLifecycle::Active || record.survival.health() != 0 {
        return Ok(Settlement::Skipped);
    }
    let ActorBody::Hostile(body) = &record.body else {
        return Err(REFUSAL);
    };
    let batch = hostile_loot_batch(body.kind, environment.seed, environment.world_time, body.id);
    let mut dead_body = body.clone();
    dead_body.health = 0;
    let dead = ActorRecord::try_new(
        key,
        ActorLifecycle::Dead,
        record.dimension,
        record.motion,
        record.look,
        record.survival,
        ActorBody::Hostile(dead_body),
    )
    .map_err(|_| REFUSAL)?;
    let mut parts = vec![RuleEffect::Actor(dead)];
    if !batch.is_empty()
        && let Some(drops) = rehearse_loot(
            ctx,
            key,
            record.dimension,
            record.motion.position().get(),
            batch,
            environment.tunables.drop_pickup_delay_ticks(),
        )
    {
        parts.push(RuleEffect::Drops(drops));
    }
    match ctx.stage(RuleEffect::Compound(parts)) {
        Ok(()) => Ok(Settlement::Settled),
        Err(_) => Ok(Settlement::Skipped),
    }
}
/// Settles one player death in a single `Compound` (`settleDeath` with
/// `beginReset`): repack-first, per-slot ring drops with clear-on-success,
/// full stat reset and anchor teleport. Repack-impossible preserves everything
/// for the next tick; unplaceable slots stay with the player; corrupt spawn
/// metadata refuses the teleport lane only.
pub(super) fn settle_player_death(
    ctx: &mut TickContext<'_>,
    environment: &EnvironmentState,
    key: ActorKey,
) -> Result<Settlement, ServerError> {
    const REFUSAL: ServerError = ServerError::Internal {
        invariant: "death player staging",
    };
    let Some(record) = ctx.read().actor(key).cloned() else {
        return Ok(Settlement::Skipped);
    };
    if record.lifecycle != ActorLifecycle::Active || record.survival.health() != 0 {
        return Ok(Settlement::Skipped);
    }
    let ActorBody::Player(save) = record.body.clone() else {
        return Err(REFUSAL);
    };
    let view = ctx.read();
    let before = view.inventory(key).copied().ok_or(REFUSAL)?;
    let runtime = view.runtime(key).cloned().ok_or(REFUSAL)?;
    let tick = view.tick();
    let player_delay = environment.tunables.player_drop_pickup_delay_ticks();
    let Some(repacked) = crafting::repack_all(before) else {
        return Ok(Settlement::Skipped);
    };
    let mut after = repacked;
    let mut drops = Vec::new();
    if let Some(block) = death_block(record.motion.position().get()) {
        let mut rehearsal = view.drop_rehearsal();
        // Source placement visits candidate chunks before inventory and armor
        // slots; successful previews reserve capacity for the whole death.
        for candidate in death_candidates(&view, record.dimension, block) {
            for stack in after.slots.iter_mut().chain(after.armor.iter_mut()) {
                drop_player_stack(
                    &mut rehearsal,
                    key,
                    tick,
                    record.dimension,
                    block,
                    candidate,
                    stack,
                    player_delay,
                    &mut drops,
                );
            }
        }
    }
    let teleport = teleport_target(&view, &save);
    // Death discards pending exhaustion receipts with the hunger reset,
    // mirroring `resetHunger` zeroing the exhaustion lanes; every other
    // actor's receipts re-note untouched.
    for (charged, kind) in ctx.take_charges() {
        if charged == key {
            continue;
        }
        ctx.note_charge(charged, kind).map_err(|_| REFUSAL)?;
    }
    let (dimension, motion) = match teleport {
        Some((dimension, position)) => (
            dimension,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(position).map_err(|_| REFUSAL)?,
                velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| REFUSAL)?,
                on_ground: false,
            }),
        ),
        // A refused teleport keeps the pose: the reset still settles below.
        None => (record.dimension, record.motion),
    };
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: MAX_HEALTH,
        oxygen: MAX_OXYGEN,
        hunger: MAX_HUNGER,
        saturation_zero: false,
        armor_points: inventory::armor_points(&after.armor),
    })
    .map_err(|_| REFUSAL)?;
    let mut body = save;
    body.health = MAX_HEALTH;
    body.hunger = MAX_HUNGER;
    body.saturation_milli = INITIAL_SATURATION_MILLI;
    body.exhaustion_milli = 0;
    body.armor = after.armor;
    body.current = PlayerLocation {
        dimension: i32::from(dimension.get()),
        position: motion.position().get(),
    };
    let settled = ActorRecord::try_new(
        key,
        ActorLifecycle::Respawning,
        dimension,
        motion,
        record.look,
        survival,
        ActorBody::Player(body),
    )
    .map_err(|_| REFUSAL)?;
    let mut settled_runtime = runtime;
    settled_runtime.locomotion = domain::LocomotionState::default();
    settled_runtime.oxygen = MAX_OXYGEN;
    settled_runtime.peak_y = motion.position().get()[1];
    settled_runtime.exhaustion_milli = 0;
    settled_runtime.saturation_milli = u32::from(INITIAL_SATURATION_MILLI);
    settled_runtime.since_damage_ticks = 0;
    settled_runtime.drown_ticks = 0;
    settled_runtime.starvation_ticks = 0;
    settled_runtime.attack_cooldown = 0;
    settled_runtime.hurt_cooldown = 0;
    settled_runtime.eating = None;
    settled_runtime.bow = None;
    let patch = InventoryPatch::try_new(key, before, after).map_err(|_| REFUSAL)?;
    let mut parts = vec![
        RuleEffect::Actor(settled),
        RuleEffect::Inventory(patch),
        RuleEffect::Runtime(settled_runtime),
    ];
    parts.extend(drops);
    match ctx.stage(RuleEffect::Compound(parts)) {
        Ok(()) => Ok(if teleport.is_none() {
            Settlement::Partial
        } else {
            Settlement::Settled
        }),
        Err(_) => Ok(Settlement::Skipped),
    }
}
/// Ready-chunk candidates of one death dimension in ring order: the death
/// chunk first, then outward rings with column order breaking ties inside one
/// ring (`deathDropChunks`). The set is bounded by the ready set, so the walk
/// never touches an unloaded chunk.
pub(crate) fn death_candidates(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    block: BlockPos,
) -> Vec<ChunkKey> {
    let center = ChunkPos::new(block.x() >> 4, block.z() >> 4);
    let mut candidates: Vec<ChunkKey> = view
        .ready_chunk_keys()
        .into_iter()
        .filter(|key| key.dimension == dimension)
        .collect();
    candidates.sort_by_key(|key| ring_order_key(center, key.pos));
    candidates
}
/// First-fit rehearsal of one whole batch over the ring candidates
/// (`dropHostileLoot`): per-chunk `check_drop_batch` rehearsal, the first
/// success takes the whole batch, all-full yields `None` with the death still
/// completing. The batch is drawn once per kill and never re-rolled on a
/// refused placement.
pub(super) fn rehearse_loot(
    ctx: &TickContext<'_>,
    actor: ActorKey,
    dimension: Dimension,
    position: [f32; 3],
    stacks: Vec<ItemStack>,
    pickup_delay: u8,
) -> Option<DropBatch> {
    let block = death_block(position)?;
    let view = ctx.read();
    let tick = view.tick();
    for key in death_candidates(&view, dimension, block) {
        let origin = death_origin(block, key.pos)?;
        let Ok(batch) = DropBatch::try_new(
            DropSource::Death { actor, tick },
            dimension,
            origin,
            stacks.clone(),
            pickup_delay,
        ) else {
            continue;
        };
        if view.check_drop_batch(&batch).is_ok() {
            return Some(batch);
        }
    }
    None
}
