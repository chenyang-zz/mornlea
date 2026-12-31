use super::*;

pub fn spawn(ctx: &mut TickContext<'_>, record: ProjectileRecord) -> Result<(), RuleReject> {
    if !record.base_damage.is_finite()
        || record.base_damage <= 0.0
        || record.base_damage > 20.0
        || record.age != 0
        || record.stuck.is_some()
        || !legal_owner(record.kind, record.owner)
    {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    let resident = ctx.read().projectiles().to_vec();
    if resident.iter().any(|current| current.id == record.id) {
        return Err(RuleReject::StaleObservation);
    }
    let mut parts = Vec::with_capacity(2);
    if resident.len() >= MAX_PROJECTILES {
        let first = resident
            .iter()
            .min_by_key(|value| value.id)
            .expect("full projectile set has a minimum");
        parts.push(remove(first));
    }
    parts.push(RuleEffect::Projectile {
        before: None,
        after: Some(record),
    });
    if parts.len() == 1 {
        ctx.stage(parts.pop().expect("one insertion"))
    } else {
        ctx.stage(RuleEffect::Compound(parts))
    }
}

pub fn derive_spawn_id(
    ctx: &TickContext<'_>,
    kind: ProjectileKind,
    dimension: Dimension,
    owner: ActorKey,
    position: FiniteVec3,
) -> Result<ProjectileId, RuleReject> {
    if !legal_owner(kind, owner) {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    let view = ctx.read();
    let environment = view.environment().ok_or(RuleReject::StaleObservation)?;
    let owner_id = match owner {
        ActorKey::Player(session) => session.get(),
        ActorKey::Hostile(id) => id.get(),
        _ => return Err(RuleReject::Wire(RejectReason::InvalidInput)),
    };
    let kind_id = match kind {
        ProjectileKind::Shard => 0,
        ProjectileKind::Arrow => 1,
    };
    let mut id = splitmix64((environment.seed as u64) ^ PROJECTILE_SALT);
    id = splitmix64(id ^ view.tick());
    id = splitmix64(id ^ u64::from(dimension.get()));
    id = splitmix64(id ^ kind_id);
    id = splitmix64(id ^ owner_id);
    for part in position.get() {
        id = splitmix64(id ^ u64::from(part.to_bits()));
    }
    for _ in 0..64 {
        if let Ok(value) = ProjectileId::try_new(id)
            && !view.projectiles().iter().any(|record| record.id == value)
        {
            return Ok(value);
        }
        id = splitmix64(id);
    }
    Err(RuleReject::ResourceFull(Resource::RuleEffects))
}

pub(super) fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

pub(super) fn legal_owner(kind: ProjectileKind, owner: ActorKey) -> bool {
    matches!(
        (kind, owner),
        (ProjectileKind::Arrow, ActorKey::Player(_))
            | (ProjectileKind::Shard, ActorKey::Hostile(_))
    )
}

pub(super) fn bow_draw(
    ctx: &mut TickContext<'_>,
    actor: ActorKey,
) -> Result<PhaseReport, ServerError> {
    let ActorKey::Player(session) = actor else {
        return Err(ServerError::InvalidInput { field: "actor" });
    };
    let view = ctx.read();
    let Some(mut runtime) = view.runtime(actor).cloned() else {
        return Ok(report(1, 0));
    };
    let held = runtime
        .controls
        .is_some_and(|control| control.actions().primary);
    let suspended = runtime.reset || !runtime.has_view || view.viewer(session).is_some();
    let old = runtime.bow;
    if suspended {
        return clear_bow(ctx, runtime, old);
    }
    let Some(inventory) = view.inventory(actor).cloned() else {
        return clear_bow(ctx, runtime, old);
    };
    let Some(player) = view.actor(actor).cloned() else {
        return clear_bow(ctx, runtime, old);
    };
    let slot = inventory.selected;
    let selected = inventory.slots[usize::from(slot.get())].clone();
    if held {
        if selected.item != ITEM_BOW
            || player.lifecycle != ActorLifecycle::Active
            || player.survival.health() == 0
            || crate::rules::cooldowns::is_storage_stack_on_cooldown(&view, actor, &selected)
        {
            return clear_bow(ctx, runtime, old);
        }
        let ticks = match old {
            Some(progress) if progress.slot == slot && progress.ticks != 0 => {
                progress.ticks.saturating_add(1)
            }
            _ if inventory
                .slots
                .iter()
                .any(|stack| stack.item == ITEM_ARROW && stack.count > 0) =>
            {
                1
            }
            _ => return clear_bow(ctx, runtime, old),
        };
        runtime.bow = Some(BowProgress { slot, ticks });
        ctx.stage(RuleEffect::Runtime(runtime))
            .map_err(|_| ServerError::Internal {
                invariant: "bow progress",
            })?;
        return Ok(report(1, 1));
    }
    let Some(progress) = old else {
        return Ok(report(1, 0));
    };
    runtime.bow = None;
    let power = combat::bow_power(progress.ticks);
    if progress.slot != slot
        || selected.item != ITEM_BOW
        || player.lifecycle != ActorLifecycle::Active
        || player.survival.health() == 0
        || power < combat::BOW_MIN_POWER
        || crate::rules::cooldowns::is_storage_stack_on_cooldown(&view, actor, &selected)
    {
        ctx.stage(RuleEffect::Runtime(runtime))
            .map_err(|_| ServerError::Internal {
                invariant: "bow release",
            })?;
        return Ok(report(1, 1));
    }
    let Some(ammo) = inventory
        .slots
        .iter()
        .position(|stack| stack.item == ITEM_ARROW && stack.count > 0)
    else {
        ctx.stage(RuleEffect::Runtime(runtime))
            .map_err(|_| ServerError::Internal {
                invariant: "bow no ammo",
            })?;
        return Ok(report(1, 1));
    };
    let mut after = inventory.clone();
    let mut arrow = after.slots[ammo].clone();
    arrow.count -= 1;
    after.slots[ammo] = if arrow.count == 0 {
        ItemStack::EMPTY
    } else {
        arrow
    };
    let mut bow = selected.clone();
    if bow.durability > 1 {
        bow.durability -= 1;
    } else {
        bow.item = ITEM_BROKEN_BOW;
        bow.durability = 0;
        bow.components = None;
    }
    after.slots[usize::from(slot.get())] = bow;
    let started =
        crate::rules::cooldowns::apply_stack_cooldown_to_runtime(&mut runtime, &selected)?;
    ctx.stage(RuleEffect::Compound(vec![
        RuleEffect::Inventory(InventoryPatch {
            actor,
            before: inventory,
            after,
        }),
        RuleEffect::Runtime(runtime),
    ]))
    .map_err(|_| ServerError::Internal {
        invariant: "bow debit",
    })?;
    if let Some((group, duration_ticks)) = started {
        crate::rules::cooldowns::emit_cooldown(ctx, session, group, duration_ticks)?;
    }

    let view = ctx.read();
    let Some(environment) = view.environment() else {
        return Ok(report(1, 1));
    };
    let mut eye = player.motion.position().get();
    eye[1] += crate::core::actor_motion::actor_eye_height(
        &view,
        actor,
        environment.tunables.eye_height(),
    );
    let Ok(position) = FiniteVec3::try_new(eye) else {
        return Ok(report(1, 1));
    };
    let Ok(id) = derive_spawn_id(
        ctx,
        ProjectileKind::Arrow,
        player.dimension,
        actor,
        position,
    ) else {
        return Ok(report(1, 1));
    };
    let speed = power * combat::BOW_MAX_SPEED;
    let critical = power >= 1.0;
    let yaw = player.look.yaw();
    let pitch = player.look.pitch();
    let cos_pitch = f64::from(pitch).cos() as f32;
    let direction = [
        -(f64::from(yaw).sin() as f32) * cos_pitch,
        f64::from(pitch).sin() as f32,
        -(f64::from(yaw).cos() as f32) * cos_pitch,
    ];
    let Ok(velocity) = FiniteVec3::try_new(direction.map(|part| part * speed)) else {
        return Ok(report(1, 1));
    };
    let _ = spawn(
        ctx,
        ProjectileRecord {
            id,
            owner: actor,
            dimension: player.dimension,
            position,
            velocity,
            kind: ProjectileKind::Arrow,
            base_damage: combat::ARROW_BASE_DAMAGE,
            critical,
            stuck: None,
            age: 0,
        },
    );
    Ok(report(1, 1))
}

pub(super) fn clear_bow(
    ctx: &mut TickContext<'_>,
    mut runtime: crate::core::contracts::ActorRuntime,
    old: Option<BowProgress>,
) -> Result<PhaseReport, ServerError> {
    if old.is_none() {
        return Ok(report(1, 0));
    }
    runtime.bow = None;
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "bow clear",
        })?;
    Ok(report(1, 1))
}
