use super::*;

/// Settles lifecycle envelopes against their sorted prefix before actor actions.
/// Ordinary envelopes run every intake provider whose gate accepts them;
/// physical transfers retain their later chunk-write phase.
/// A `Command::Resync` envelope is provider-owned intake:
/// it records its resync request on the tick outcome's lane and counts as
/// applied here, never riding the interaction bag. Resource and sequencing
/// failures stop the tick; gate refusals fall through. An envelope no intake
/// owns rides the ordered interaction bag the combat-close loop drains.
pub(super) fn admit_command(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<(), ServerError> {
    if !context.source_player_command_ready(envelope)? {
        context.reject_source_pending_input(envelope)?;
        context.record_command_rejection(
            envelope,
            RejectReason::PlayerNotReady,
            RejectionStage::Admission,
        )?;
        return Ok(());
    }
    context.record_player_input(envelope);
    // Lifecycle commands settle against the command prefix before actor actions.
    // Physical transfers keep their later chunk-write phase.
    match envelope.command() {
        Command::PlayerInput(_) => {
            match player_motion::admit_input(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "input command owner",
                    });
                }
            }
            return Ok(());
        }
        command
            if matches!(command, Command::DropSelectedItem)
                || matches!(command, Command::DropStack(source)
                if matches!(source.view(), domain::StackView::Inventory | domain::StackView::Crafting)) =>
        {
            match drops::admit_inline(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(
                        envelope,
                        reason,
                        RejectionStage::Admission,
                    )?;
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "inline drop command owner",
                    });
                }
            }
            return Ok(());
        }
        Command::PlaceBlock(_) => {
            match player_motion::admit_placement_look(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "placement command owner",
                    });
                }
            }
            return Ok(());
        }
        Command::TillSoil(_)
        | Command::BoneMeal(_)
        | Command::CollectWater(_)
        | Command::PlaceWater(_) => {
            match tools::admit_command(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "tool command owner",
                    });
                }
            }
            return Ok(());
        }
        command
            if matches!(command, Command::MoveInventory(_) | Command::EquipArmor)
                || matches!(command, Command::MovePartial(partial) if partial.view() == domain::StackView::Inventory)
                || matches!(command, Command::QuickMove(source) if source.view() == domain::StackView::Inventory) =>
        {
            match inventory::admit_command(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "inventory command owner",
                    });
                }
            }
            return Ok(());
        }
        command
            if matches!(
                command,
                Command::MoveCrafting(_) | Command::TakeCraftingOutput
            ) || matches!(command, Command::MovePartial(partial) if partial.view() == domain::StackView::Crafting)
                || matches!(command, Command::QuickMove(source) if source.view() == domain::StackView::Crafting) =>
        {
            match crafting::admit_command(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "crafting command owner",
                    });
                }
            }
            return Ok(());
        }
        Command::SelectHotbar(_) => {
            // Actors retain the admission-time selection; this envelope settles
            // in prefix order with drops and other deferred interactions.
            context.defer(*envelope, RulePhase::Interaction)?;
            return Ok(());
        }
        Command::OpenContainer(_) | Command::CloseContainer => {
            match containers::admit_lifecycle(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "lifecycle command owner",
                    });
                }
            }
            return Ok(());
        }
        _ => {}
    }
    let admits: [ProviderCall; 4] = [
        player_motion::run,
        inventory::run,
        containers::run,
        crafting::run,
    ];
    admit_command_with(context, envelope, admits)
}

pub(super) fn admit_command_with(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
    admits: [ProviderCall; 4],
) -> Result<(), ServerError> {
    if let Command::Resync(intent) = envelope.command() {
        if let Some(session) = SessionKey::from_raw(envelope.session()) {
            context.record_resync((session, intent.dimension(), intent.chunk()));
        }
        return Ok(());
    }
    let call = RuleCall {
        phase: RulePhase::PlayerCommand,
        actor: None,
        command: Some(envelope),
        internal: None,
    };
    let mut admitted = false;
    for admit in admits {
        match admit(context, call) {
            Ok(_) => admitted = true,
            Err(ServerError::InvalidInput { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    if !admitted {
        context.defer(*envelope, RulePhase::Interaction)?;
    }
    Ok(())
}
