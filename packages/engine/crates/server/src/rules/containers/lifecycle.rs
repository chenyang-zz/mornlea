use super::*;

/// The viewer basis one settlement needs: an active player in the container
/// dimension with a staged inventory. Container references are inherently
/// overworld values (`ContainerRef` in `domain::locations`), so a
/// viewer anywhere else retains the existing refusal policy. Cross-dimension
/// parity is separately unqualified.
pub(super) struct ViewerBasis {
    pub(super) session: SessionKey,
    pub(super) actor: ActorKey,
    pub(super) inventory: InventoryRecord,
}
pub(super) fn viewer_basis(
    ctx: &TickContext<'_>,
    envelope: CommandEnvelope,
) -> Option<ViewerBasis> {
    let session = SessionKey::from_raw(envelope.session())?;
    let actor = ActorKey::Player(session);
    let record = ctx.read().actor(actor).cloned()?;
    if record.lifecycle != ActorLifecycle::Active {
        return None;
    }
    if record.dimension != Dimension::OVERWORLD {
        return None;
    }
    let inventory = ctx.read().inventory(actor).copied()?;
    Some(ViewerBasis {
        session,
        actor,
        inventory,
    })
}
/// The move basis one transfer needs: the viewer plus the live container the
/// reference names. The lookup key carries chunk, kind, slot and generation,
/// so a retired generation or an unknown slot misses exactly like the Go
/// generation mismatch in `chestView` / `furnaceView`.
pub(super) struct MoveBasis {
    pub(super) viewer: ViewerBasis,
    pub(super) stored: ContainerRecord,
}
pub(super) fn move_basis(
    ctx: &TickContext<'_>,
    envelope: CommandEnvelope,
    reference: ContainerRef,
) -> Option<MoveBasis> {
    let viewer = viewer_basis(ctx, envelope)?;
    let view = ctx.read();
    if view.viewer(viewer.session).map(|lease| lease.reference()) != Some(reference)
        || !view.ready_chunk(crate::contracts::ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: reference.chunk(),
        })
    {
        return None;
    }
    let stored = view.container(reference)?;
    match (&stored.slots, reference.kind()) {
        (ContainerSlots::Chest(_), ContainerKind::Chest)
        | (ContainerSlots::Furnace { .. }, ContainerKind::Furnace) => {}
        _ => return None,
    }
    Some(MoveBasis { viewer, stored })
}
/// Raw callers retain their typed rejects; live admission separates semantic
/// refusal from trusted atomic staging before publishing an outcome.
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
/// Only a semantic no-target result may try the bench owner. A failed trusted
/// mutation never falls through, and explicit close has no Active-player gate.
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
        Command::CloseContainer => checked_close(ctx, session),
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
/// Settles one open: the authority ray from the current look must meet a
/// furnace or a chest block within reach. A workbench hit refuses without
/// effect — the workbench is an ordinary block whose opens only widen the
/// crafting grid, owned by the crafting provider — as does a miss or an
/// unobserved cell the authority cannot certify. A successful open immediately
/// owns the single viewed container. The Ready slot binds now,
/// so a later move cannot choose a different live record.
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
    let kind = match hit.observed.block {
        FURNACE_BLOCK => ContainerKind::Furnace,
        CHEST_BLOCK => ContainerKind::Chest,
        _ => return Err(LifecycleFailure::Refused(RejectReason::NoTarget)),
    };
    // A recognized physical target is sneak-ineligible even without an active slot.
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
    ctx.stage(RuleEffect::Viewer {
        session,
        view: Some(ViewLease::new(session, stored.reference)),
    })
    .map_err(LifecycleFailure::Trusted)?;
    Ok(true)
}
/// Settles one close: the bench repack preview runs over the current pack
/// and grid, and only a successful preview clears the staged lease, mirroring
/// the Go close row that refuses while the workbench grid cannot reclaim.
/// The preview mutates nothing until the inventory and lease stage together.
pub(super) fn settle_close(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
) -> Result<bool, RuleReject> {
    checked_close(ctx, session).map_err(LifecycleFailure::into_raw)
}
pub(super) fn checked_close(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
) -> Result<bool, LifecycleFailure> {
    let actor = ActorKey::Player(session);
    let mut effects = Vec::with_capacity(2);
    let mut was_workbench = false;
    if let Some(before) = ctx.read().inventory(actor).copied() {
        was_workbench = before.crafting_size == CraftingSize::Workbench;
        let after = crafting::closed_inventory(before)
            .ok_or(LifecycleFailure::Refused(RejectReason::InvalidInput))?;
        if after != before {
            effects.push(RuleEffect::Inventory(
                InventoryPatch::try_new(actor, before, after).map_err(LifecycleFailure::Trusted)?,
            ));
        }
    }
    effects.push(RuleEffect::Viewer {
        session,
        view: None,
    });
    stage_lifecycle_effects(ctx, effects)?;
    // Retain source close intent only after inventory and lease settle together.
    if was_workbench {
        ctx.record_crafting_command_publication_dirty(session);
    }
    Ok(true)
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
