use super::*;

pub(super) const ANCHOR_RESPAWN_Y: f32 = 321.0;
pub(super) enum Settlement {
    Settled,
    Skipped,
    Partial,
}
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
    let killed_by_player = ctx
        .read()
        .runtime(key)
        .is_some_and(|runtime| matches!(runtime.aux, ActorAux::Hostile(aux) if aux.hurt_by_player));
    let batch = hostile_loot_batch(
        body.kind,
        environment.seed,
        environment.world_time,
        body.id,
        killed_by_player,
    );
    let mut dead_body = body.clone();
    dead_body.health = 0.0;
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
    let before = view.inventory(key).cloned().ok_or(REFUSAL)?;
    let runtime = view.runtime(key).cloned().ok_or(REFUSAL)?;
    let tick = view.tick();
    let player_delay = environment.tunables.player_drop_pickup_delay_ticks();
    let (mut after, mut overflow) =
        crate::rules::menu::clear_inventory_with_crafting(before.clone());
    let mut drops = Vec::new();
    if let Some(block) = death_block(record.motion.position().get()) {
        let mut rehearsal = view.drop_rehearsal();
        for candidate in death_candidates(&view, record.dimension, block) {
            for stack in overflow
                .iter_mut()
                .chain(after.slots.iter_mut())
                .chain(after.armor.iter_mut())
            {
                drop_player_stack(DeathDrop {
                    rehearsal: &mut rehearsal,
                    actor: key,
                    tick,
                    dimension: record.dimension,
                    block,
                    candidate,
                    stack,
                    pickup_delay: player_delay,
                    drops: &mut drops,
                });
            }
        }
    }
    for stack in &mut overflow {
        if stack.item == ITEM_NONE {
            continue;
        }
        let (next_slots, remainder) =
            crate::rules::crafting::add_stack(&after.slots, stack.clone());
        after.slots = next_slots;
        *stack = remainder;
    }
    if overflow.iter().any(|stack| stack.item != ITEM_NONE) {
        return Ok(Settlement::Skipped);
    }
    let teleport = teleport_target(&view, &save);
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
        None => (record.dimension, record.motion),
    };
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: domain::survival::health_to_wire(domain::survival::MAX_HEALTH),
        oxygen: domain::survival::MAX_AIR_SUPPLY as u16,
        hunger: domain::survival::MAX_HUNGER,
        saturation_zero: false,
        armor_points: inventory::armor_points(&after.armor),
        attack_ticker: domain::combat::MAX_ATTACK_TICKER,
        freeze_ticks: 0,
    })
    .map_err(|_| REFUSAL)?;
    let mut body = save;
    body.health = domain::survival::MAX_HEALTH;
    body.hunger = domain::survival::MAX_HUNGER;
    body.saturation = domain::survival::INITIAL_SATURATION;
    body.exhaustion = 0.0;
    body.armor = after.armor.clone();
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
    settled_runtime.air_supply = domain::survival::MAX_AIR_SUPPLY;
    settled_runtime.fall_distance = 0.0;
    settled_runtime.exhaustion = 0.0;
    settled_runtime.saturation = domain::survival::INITIAL_SATURATION;
    settled_runtime.food_timer = 0;
    settled_runtime.peaceful_tick = 0;
    settled_runtime.combat = CombatRuntime::default();
    settled_runtime.hurt_cooldown = 0;
    settled_runtime.freeze_ticks = 0;
    settled_runtime.eating = None;
    settled_runtime.bow = None;
    settled_runtime.drag = None;
    let cleared_cooldowns = settled_runtime.item_cooldowns.clear();
    let patch = InventoryPatch::try_new(key, before, after).map_err(|_| REFUSAL)?;
    let mut parts = vec![
        RuleEffect::Actor(settled),
        RuleEffect::Inventory(patch),
        RuleEffect::Runtime(settled_runtime),
    ];
    parts.extend(drops);
    match ctx.stage(RuleEffect::Compound(parts)) {
        Ok(()) => {
            if !cleared_cooldowns.is_empty() {
                if let ActorKey::Player(session) = key {
                    let _ = crate::rules::cooldowns::emit_cleared(ctx, session, cleared_cooldowns);
                }
            }
            Ok(if teleport.is_none() {
                Settlement::Partial
            } else {
                Settlement::Settled
            })
        }
        Err(_) => Ok(Settlement::Skipped),
    }
}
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
