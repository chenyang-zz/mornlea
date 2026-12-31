use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LifecycleFailure {
    Refused(RejectReason),
    Trusted(RuleReject),
}

impl LifecycleFailure {
    fn into_raw(self) -> RuleReject {
        match self {
            Self::Refused(reason) => RuleReject::Wire(reason),
            Self::Trusted(reject) => reject,
        }
    }

    fn into_live(self) -> CommandResult {
        match self {
            Self::Refused(reason) => Ok(CommandDisposition::Refused(reason)),
            Self::Trusted(_) => Err(ServerError::Internal {
                invariant: "container lifecycle staging",
            }),
        }
    }
}

pub(super) fn stage_lifecycle_effects(
    ctx: &mut TickContext<'_>,
    effects: Vec<RuleEffect>,
) -> Result<(), LifecycleFailure> {
    ctx.stage(RuleEffect::Compound(effects))
        .map_err(LifecycleFailure::Trusted)
}

pub(crate) fn admit_lifecycle(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    if !matches!(
        envelope.command(),
        Command::OpenContainer(_) | Command::CloseContainer
    ) {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "container lifecycle session",
    })?;
    let result = match envelope.command() {
        Command::OpenContainer(look) => {
            let view = ctx.read();
            let actor = ActorKey::Player(session);
            if !view
                .actor(actor)
                .is_some_and(|record| record.lifecycle == ActorLifecycle::Active)
            {
                return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
            }
            view.inventory(actor).ok_or(ServerError::Internal {
                invariant: "container lifecycle owner",
            })?;
            view.environment().ok_or(ServerError::Internal {
                invariant: "container lifecycle environment",
            })?;
            match checked_open(ctx, session, look) {
                Err(LifecycleFailure::Refused(RejectReason::NoTarget)) => {
                    return crafting::admit_bench_open(ctx, envelope, look);
                }
                result => result,
            }
        }
        Command::CloseContainer => checked_close(ctx, session, envelope.sequence()),
        _ => return Ok(CommandDisposition::Unowned),
    };
    match result {
        Ok(true) => Ok(CommandDisposition::Settled(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        })),
        Ok(false) => Ok(CommandDisposition::Refused(RejectReason::InvalidInput)),
        Err(failure) => failure.into_live(),
    }
}

pub(super) fn settle_open(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    look: LookAngles,
) -> Result<bool, RuleReject> {
    checked_open(ctx, session, look).map_err(LifecycleFailure::into_raw)
}

pub(super) fn checked_open(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    look: LookAngles,
) -> Result<bool, LifecycleFailure> {
    let actor = ActorKey::Player(session);
    let view = ctx.read();
    let record = match view.actor(actor) {
        Some(record) if record.lifecycle == ActorLifecycle::Active => record.clone(),
        _ => return Err(LifecycleFailure::Refused(RejectReason::PlayerNotReady)),
    };
    view.inventory(actor)
        .ok_or(LifecycleFailure::Refused(RejectReason::PlayerNotReady))?;
    if record.dimension != Dimension::OVERWORLD {
        return Err(LifecycleFailure::Refused(RejectReason::InvalidInput));
    }
    let basis = match actor_basis(&view, &record) {
        Some(basis) => basis,
        None => return Err(LifecycleFailure::Refused(RejectReason::InvalidInput)),
    };
    let direction = look_direction(look.yaw(), look.pitch());
    let hit = match cast_ray(&view, basis.dimension, basis.eye, direction, basis.reach) {
        Ok(hit) => hit,
        Err(RayFailure::Unavailable) => {
            return Err(LifecycleFailure::Refused(RejectReason::ChunkNotReady));
        }
        Err(RayFailure::Invalid) => {
            return Err(LifecycleFailure::Refused(RejectReason::InvalidRay));
        }
    };
    let hit = hit.ok_or(LifecycleFailure::Refused(RejectReason::NoTarget))?;
    let kind = match domain::blocks::block_id(hit.observed.block) {
        Some(domain::blocks::BlockId::Furnace) => ContainerKind::Furnace,
        Some(domain::blocks::BlockId::Chest | domain::blocks::BlockId::Barrel) => {
            ContainerKind::Chest
        }
        _ => return Err(LifecycleFailure::Refused(RejectReason::NoTarget)),
    };
    if view
        .runtime(actor)
        .and_then(|runtime| runtime.controls)
        .is_some_and(|control| control.actions().sneaking)
    {
        return Err(LifecycleFailure::Refused(RejectReason::InvalidInput));
    }
    if !view.ready_chunk(hit.observed.key) {
        return Err(LifecycleFailure::Refused(RejectReason::ChunkNotReady));
    }
    let stored = view
        .container_at(Dimension::OVERWORLD, hit.observed.pos, kind)
        .ok_or(LifecycleFailure::Refused(RejectReason::NoTarget))?;
    let cleared_drag = view.runtime(actor).and_then(|runtime| {
        runtime.drag.is_some().then(|| {
            let mut next = runtime.clone();
            next.drag = None;
            next
        })
    });
    let mut effects = Vec::with_capacity(2);
    effects.push(RuleEffect::Viewer {
        session,
        view: Some(ViewLease::new(session, stored.reference)),
    });
    if let Some(next_runtime) = cleared_drag {
        effects.push(RuleEffect::Runtime(next_runtime));
    }
    stage_lifecycle_effects(ctx, effects)?;
    Ok(true)
}

pub(super) fn settle_close(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    sequence: u64,
) -> Result<bool, RuleReject> {
    checked_close(ctx, session, sequence).map_err(LifecycleFailure::into_raw)
}

pub(super) fn checked_close(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    base_seq: u64,
) -> Result<bool, LifecycleFailure> {
    let actor = ActorKey::Player(session);
    let mut effects = Vec::with_capacity(3);
    let mut was_workbench = false;
    let mut inventory_changed = false;
    let mut crafting_changed = false;
    if let Some(before) = ctx.read().inventory(actor).cloned() {
        was_workbench = before.crafting_size == CraftingSize::Workbench;
        let (after, overflow) = menu::clear_inventory_on_close(before.clone(), true);
        if after != before {
            inventory_changed = true;
            crafting_changed = after.crafting != before.crafting;
            effects.push(RuleEffect::Inventory(
                InventoryPatch::try_new(actor, before, after).map_err(LifecycleFailure::Trusted)?,
            ));
        }
        let drop_batches = drops::prepare_player_drops_checked(
            ctx,
            session,
            base_seq,
            &overflow,
            drops::DropActorGate::RequireActive,
        )
        .map_err(|failure| match failure {
            drops::PlayerDropFailure::Refused(reason) => LifecycleFailure::Refused(reason),
            drops::PlayerDropFailure::Trusted(reject) => LifecycleFailure::Trusted(reject),
        })?;
        for batch in drop_batches {
            effects.push(RuleEffect::Drops(batch));
        }
    }
    if let Some(mut runtime) = ctx.read().runtime(actor).cloned()
        && runtime.drag.take().is_some()
    {
        effects.push(RuleEffect::Runtime(runtime));
    }
    effects.push(RuleEffect::Viewer {
        session,
        view: None,
    });
    stage_lifecycle_effects(ctx, effects)?;
    if inventory_changed {
        ctx.record_inventory_publication_dirty(session);
    }
    if was_workbench || crafting_changed {
        ctx.record_crafting_command_publication_dirty(session);
    }
    Ok(true)
}

pub(crate) fn sync_barrel_open_states(ctx: &mut TickContext<'_>) -> Result<(), ServerError> {
    let leases = ctx.viewer_leases();
    let writes = {
        let view = ctx.read();
        let mut viewed = std::collections::BTreeSet::new();
        for (session, lease) in leases {
            if lease.reference().kind() != ContainerKind::Chest {
                continue;
            }
            if !view
                .actor(ActorKey::Player(session))
                .is_some_and(|actor| actor.lifecycle == ActorLifecycle::Active)
            {
                continue;
            }
            let Some(pos) = view.container_position(lease.reference()) else {
                continue;
            };
            if view
                .block(Dimension::OVERWORLD, pos)
                .and_then(domain::blocks::block_id)
                == Some(domain::blocks::BlockId::Barrel)
            {
                viewed.insert(pos);
            }
        }
        let mut writes = Vec::new();
        for pos in view.overworld_storage_container_positions() {
            let Some(obs) = view.observation(Dimension::OVERWORLD, pos) else {
                continue;
            };
            let Some(state) = domain::blocks::state_of(obs.block) else {
                continue;
            };
            if state.block() != domain::blocks::BlockId::Barrel {
                continue;
            }
            let should_open = viewed.contains(&pos);
            if state.open() == Some(should_open) {
                continue;
            }
            let Some(next) = state.with_open(should_open) else {
                continue;
            };
            if let Ok(write) = BlockWrite::try_new(obs, next.id()) {
                writes.push(write);
            }
        }
        writes
    };
    if !writes.is_empty() {
        ctx.transaction()
            .try_system(SystemRule::Support, writes)
            .map_err(|_| ServerError::Internal {
                invariant: "barrel open sync",
            })?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
