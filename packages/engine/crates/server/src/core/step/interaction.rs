use super::*;

/// Runs one per-actor call. Death or respawn mid-row retires the actor for
/// later phases; that refusal is ordinary and never stops the row. Any other
/// failure stops the tick.
pub(super) fn per_actor(
    context: &mut TickContext<'_>,
    phase: RulePhase,
    actor: ActorKey,
    settle: ProviderCall,
) -> Result<(), ServerError> {
    let call = RuleCall {
        phase,
        actor: Some(actor),
        command: None,
        internal: None,
    };
    match settle(context, call) {
        Ok(_) => Ok(()),
        Err(ServerError::InvalidInput { .. }) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Routes one deferred envelope to the single provider whose gate accepts
/// it: placement and door geometry, tools and buckets, or panel drops.
/// Refused everywhere, the envelope has no owner and drops; admission
/// already bounded the bag.
pub(super) fn route_interaction(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<(), ServerError> {
    match drops::settle_inline_command(context, envelope)? {
        CommandDisposition::Settled(_) => return Ok(()),
        CommandDisposition::Refused(reason) => {
            context.record_command_rejection(envelope, reason, RejectionStage::Settlement)?;
            return Ok(());
        }
        CommandDisposition::Unowned => {}
    }
    match world_mutation::settle_command(context, envelope)? {
        CommandDisposition::Settled(_) => return Ok(()),
        CommandDisposition::Refused(reason) => {
            context.record_command_rejection(envelope, reason, RejectionStage::Settlement)?;
            return Ok(());
        }
        CommandDisposition::Unowned => {}
    }
    match tools::settle_command(context, envelope)? {
        CommandDisposition::Settled(_) => return Ok(()),
        CommandDisposition::Refused(reason) => {
            context.record_command_rejection(envelope, reason, RejectionStage::Settlement)?;
            return Ok(());
        }
        CommandDisposition::Unowned => {}
    }
    if matches!(envelope.command(), Command::SelectHotbar(_)) {
        // Reuse inventory settlement without changing its direct-call phase.
        // The live reducer exclusively owns the later selection schedule.
        return match inventory::run(
            context,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(envelope),
                internal: None,
            },
        ) {
            Ok(_) | Err(ServerError::InvalidInput { .. }) => Ok(()),
            Err(error) => Err(error),
        };
    }
    let gates: [ProviderCall; 3] = [world_mutation::run, tools::run, drops::run];
    route_interaction_with(context, envelope, gates)
}

pub(super) fn route_interaction_with(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    gates: [ProviderCall; 3],
) -> Result<(), ServerError> {
    let call = RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: Some(envelope),
        internal: None,
    };
    for gate in gates {
        match gate(context, call) {
            Ok(_) => return Ok(()),
            Err(ServerError::InvalidInput { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Settles one authority-owned door toggle through placement geometry. A
/// silent no-op skips without stopping the loop; any other failure stops
/// the tick.
pub(super) fn route_door(
    context: &mut TickContext<'_>,
    interaction: &AuthorityInteraction,
) -> Result<(), ServerError> {
    let call = RuleCall {
        phase: RulePhase::Interaction,
        actor: None,
        command: None,
        internal: Some(interaction),
    };
    match world_mutation::run(context, call) {
        Ok(_) => Ok(()),
        Err(ServerError::InvalidInput { .. }) => Ok(()),
        Err(error) => Err(error),
    }
}
