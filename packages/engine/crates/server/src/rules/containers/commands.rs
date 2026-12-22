use super::*;

pub fn run(ctx: &mut TickContext<'_>, call: RuleCall<'_>) -> Result<PhaseReport, ServerError> {
    match call.phase {
        RulePhase::PlayerCommand => admit(ctx, &call),
        RulePhase::ContainerMove => drain(ctx, &call),
        _ => Err(ServerError::InvalidInput { field: "phase" }),
    }
}

fn owns_command(command: Command) -> bool {
    match command {
        Command::OpenContainer(_) | Command::CloseContainer => true,
        Command::MenuClick(click) => matches!(click.target(), MenuTarget::Container(_)),
        _ => false,
    }
}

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
    if !owns_command(envelope.command()) {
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

pub fn settle_command(
    ctx: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<PhaseReport, RuleReject> {
    let session = SessionKey::from_raw(envelope.session())
        .ok_or(RuleReject::Wire(RejectReason::InvalidInput))?;
    if !owns_command(envelope.command()) {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    let accepted = match envelope.command() {
        Command::OpenContainer(look) => settle_open(ctx, session, look)?,
        Command::CloseContainer => settle_close(ctx, session, envelope.sequence())?,
        Command::MenuClick(_) => match menu::settle_container_click(ctx, envelope) {
            Ok(CommandDisposition::Settled(report)) => return Ok(report),
            Ok(CommandDisposition::Refused(reason)) => return Err(RuleReject::Wire(reason)),
            Ok(CommandDisposition::Unowned) | Err(_) => {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            }
        },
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

pub(crate) fn drain_commands(ctx: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    let mut report = PhaseReport {
        examined: 0,
        applied: 0,
        carried: 0,
        rejected: 0,
    };
    for envelope in ctx.deferred(RulePhase::ContainerMove) {
        report.examined += 1;
        match menu::settle_container_click(ctx, &envelope)? {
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
        }
    }
    Ok(report)
}
