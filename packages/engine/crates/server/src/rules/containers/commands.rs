use super::*;

/// Settles one container admission or runs the settlement pass, exactly one
/// of which the call shape names.
///
/// Admission (`RulePhase::PlayerCommand` with a command) routes the container
/// family — open, close, whole moves, container-view partial and quick moves,
/// and container drops — into the deferred container phase and reports applied. It
/// stages nothing observable, so a deferred move settles against the state
/// the drain sees, including a generation the chunk replaced after admission.
/// Every other command kind, including the inventory and crafting stack views,
/// belongs to its own provider and refuses
/// without effect.
///
/// Drain (`RulePhase::ContainerMove` with no command, actor or internal
/// value) settles the whole deferred queue in admission order against the
/// staging overlay and reports the examined, applied and rejected counts. One
/// refused envelope never stops the pass, so same-tick multi-player moves
/// settle in stable order. Replaying a queue re-validates every envelope, and
/// an already-settled move then refuses idempotently with nothing staged. Any
/// other shape refuses without effect.
pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => admit(ctx, &call),
        RulePhase::ContainerMove => drain(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}
/// One admission: route a container-family envelope into the deferred
/// container phase. The envelope's session must already be a routable key;
/// every authority check waits for the drain.
pub(super) fn admit(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    let envelope = call
        .command
        .ok_or(ServerError::InvalidInput { field: "command" })?;
    let owned = match envelope.command() {
        Command::OpenContainer(_) | Command::CloseContainer | Command::MoveContainer(_) => true,
        Command::MovePartial(partial) => matches!(partial.view(), StackView::Container(_)),
        Command::QuickMove(source) | Command::DropStack(source) => {
            matches!(source.view(), StackView::Container(_))
        }
        _ => false,
    };
    if !owned {
        return Err(ServerError::InvalidInput { field: "command" });
    }
    SessionKey::from_raw(envelope.session())
        .ok_or(ServerError::InvalidInput { field: "session" })?;
    ctx.defer(*envelope, RulePhase::ContainerMove)?;
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// The single settlement pass over the deferred container queue in admission
/// order. Each envelope settles against the overlay the earlier envelopes
/// left and records its outcome; open binds the exact view and close clears it.
/// Production runs this once per tick with a fresh staging context.
pub(super) fn drain(
    ctx: &mut TickContext<'_>,
    call: &RuleCall<'_>,
) -> Result<PhaseReport, ServerError> {
    if call.actor.is_some() || call.command.is_some() || call.internal.is_some() {
        return Err(ServerError::InvalidInput { field: "phase" });
    }
    let queued = ctx.deferred(RulePhase::ContainerMove);
    let mut examined = 0;
    let mut applied = 0;
    let mut rejected = 0;
    for envelope in queued {
        examined += 1;
        if settle_command(ctx, &envelope).is_ok() {
            applied += 1;
        } else {
            rejected += 1;
        }
    }
    Ok(PhaseReport {
        examined,
        applied,
        carried: 0,
        rejected,
    })
}
/// Settles one command against the current authority view without queue history.
/// Every refusal leaves the inventory, container, drops and lease unchanged.
pub fn settle_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<PhaseReport, RuleReject> {
    let session = SessionKey::from_raw(envelope.session())
        .ok_or(RuleReject::Wire(RejectReason::InvalidInput))?;
    let supported = match envelope.command() {
        Command::OpenContainer(_) | Command::CloseContainer | Command::MoveContainer(_) => true,
        Command::MovePartial(partial) => matches!(partial.view(), StackView::Container(_)),
        Command::QuickMove(source) | Command::DropStack(source) => {
            matches!(source.view(), StackView::Container(_))
        }
        _ => false,
    };
    if !supported {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    if matches!(
        envelope.command(),
        Command::MoveContainer(_)
            | Command::MovePartial(_)
            | Command::QuickMove(_)
            | Command::DropStack(_)
    ) {
        let view = ctx.read();
        let actor = ActorKey::Player(session);
        let record = view
            .actor(actor)
            .filter(|record| record.lifecycle == ActorLifecycle::Active)
            .ok_or(RuleReject::Wire(RejectReason::PlayerNotReady))?;
        if record.dimension != Dimension::OVERWORLD {
            return Err(RuleReject::Wire(RejectReason::InvalidInput));
        }
        view.inventory(actor)
            .ok_or(RuleReject::Wire(RejectReason::PlayerNotReady))?;
    }
    let accepted = match envelope.command() {
        Command::OpenContainer(look) => settle_open(ctx, session, look)?,
        Command::CloseContainer => settle_close(ctx, session)?,
        Command::MoveContainer(movement) => {
            settle_whole(ctx, *envelope, movement).map_err(TransferFailure::into_raw)?
        }
        Command::MovePartial(partial) => {
            let StackView::Container(reference) = partial.view() else {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            };
            settle_partial(ctx, *envelope, reference, partial).map_err(TransferFailure::into_raw)?
        }
        Command::QuickMove(source) => {
            let StackView::Container(reference) = source.view() else {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            };
            settle_quick(ctx, *envelope, reference, source).map_err(TransferFailure::into_raw)?
        }
        Command::DropStack(source) => {
            let StackView::Container(reference) = source.view() else {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            };
            return settle_drop(ctx, *envelope, reference, source)
                .map_err(TransferFailure::into_raw);
        }
        _ => return Err(RuleReject::Wire(RejectReason::InvalidInput)),
    };
    if !accepted {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    Ok(PhaseReport {
        examined: 1,
        applied: 1,
        carried: 0,
        rejected: 0,
    })
}
/// Ordinary transfer refusals retain their provenance across the raw wrapper.
/// A wire-shaped staging failure is still an invariant failure for the live tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransferFailure {
    Refused(RejectReason),
    Trusted(RuleReject),
}
impl TransferFailure {
    fn into_raw(self) -> RuleReject {
        match self {
            Self::Refused(reason) => RuleReject::Wire(reason),
            Self::Trusted(error) => error,
        }
    }

    fn into_live(self, invariant: &'static str) -> CommandResult {
        match self {
            Self::Refused(reason) => Ok(CommandDisposition::Refused(reason)),
            Self::Trusted(_) => Err(ServerError::Internal { invariant }),
        }
    }
}
/// The live late transfer owner consumes only its three command families.
/// Authority readiness is read here, after combat and before final view invalidation.
pub(crate) fn settle_transfer(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let owned = match envelope.command() {
        Command::MoveContainer(_) => true,
        Command::MovePartial(partial) => matches!(partial.view(), StackView::Container(_)),
        Command::QuickMove(source) => matches!(source.view(), StackView::Container(_)),
        _ => false,
    };
    if !owned {
        return Ok(CommandDisposition::Unowned);
    }
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "container transfer session",
    })?;
    {
        let view = ctx.read();
        let actor = ActorKey::Player(session);
        let Some(record) = view
            .actor(actor)
            .filter(|record| record.lifecycle == ActorLifecycle::Active)
        else {
            return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
        };
        if record.dimension != Dimension::OVERWORLD {
            return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
        }
        if view.inventory(actor).is_none() {
            return Err(ServerError::Internal {
                invariant: "container transfer owner",
            });
        }
    }
    let result = match envelope.command() {
        Command::MoveContainer(movement) => settle_whole(ctx, *envelope, movement),
        Command::MovePartial(partial) => {
            let StackView::Container(reference) = partial.view() else {
                unreachable!()
            };
            settle_partial(ctx, *envelope, reference, partial)
        }
        Command::QuickMove(source) => {
            let StackView::Container(reference) = source.view() else {
                unreachable!()
            };
            settle_quick(ctx, *envelope, reference, source)
        }
        _ => unreachable!(),
    };
    match result {
        Ok(true) => Ok(CommandDisposition::Settled(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        })),
        Ok(false) => Ok(CommandDisposition::Refused(RejectReason::InvalidInput)),
        Err(error) => error.into_live("container transfer staging"),
    }
}
/// Container drops consume their exact late lease and debit only after the
/// foot output and durable source touch pass one atomic staging boundary.
pub(crate) fn settle_drop_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> CommandResult {
    let Command::DropStack(source) = envelope.command() else {
        return Ok(CommandDisposition::Unowned);
    };
    let StackView::Container(reference) = source.view() else {
        return Ok(CommandDisposition::Unowned);
    };
    let session = SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
        invariant: "container drop session",
    })?;
    {
        let view = ctx.read();
        let actor = ActorKey::Player(session);
        let Some(record) = view
            .actor(actor)
            .filter(|record| record.lifecycle == ActorLifecycle::Active)
        else {
            return Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady));
        };
        if record.dimension != Dimension::OVERWORLD {
            return Ok(CommandDisposition::Refused(RejectReason::InvalidInput));
        }
        if view.inventory(actor).is_none() {
            return Err(ServerError::Internal {
                invariant: "container drop owner",
            });
        }
    }
    match settle_drop(ctx, *envelope, reference, source) {
        Ok(report) => Ok(CommandDisposition::Settled(report)),
        Err(error) => error.into_live("container drop staging"),
    }
}
/// Drain the admitted bag once. Only semantic owned outcomes enter the wire
/// collector; raw compatibility families keep their separately qualified policy.
pub(crate) fn drain_commands(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for envelope in ctx.deferred(RulePhase::ContainerMove) {
        report.examined += 1;
        match settle_transfer(ctx, &envelope)? {
            CommandDisposition::Settled(settled) => {
                report.applied += settled.applied;
                report.carried += settled.carried;
                report.rejected += settled.rejected;
            }
            CommandDisposition::Refused(reason) => {
                ctx.record_command_rejection(&envelope, reason, RejectionStage::Settlement)?;
                report.rejected += 1;
            }
            CommandDisposition::Unowned => match settle_drop_command(ctx, &envelope)? {
                CommandDisposition::Settled(settled) => {
                    report.applied += settled.applied;
                    report.carried += settled.carried;
                    report.rejected += settled.rejected;
                }
                CommandDisposition::Refused(reason) => {
                    ctx.record_command_rejection(&envelope, reason, RejectionStage::Settlement)?;
                    report.rejected += 1;
                }
                CommandDisposition::Unowned => {
                    if settle_command(ctx, &envelope).is_ok() {
                        report.applied += 1;
                    } else {
                        report.rejected += 1;
                    }
                }
            },
        }
    }
    Ok(report)
}
