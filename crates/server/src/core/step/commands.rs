use super::*;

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
        Command::DropSelectedItem => {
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
        Command::EquipArmor => {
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
        Command::MenuClick(_) => {
            match menu::admit_click(context, envelope)? {
                CommandDisposition::Settled(_) => {}
                CommandDisposition::Refused(reason) => {
                    context.record_command_rejection(envelope, reason, RejectionStage::Admission)?
                }
                CommandDisposition::Unowned => {
                    return Err(ServerError::Internal {
                        invariant: "menu command owner",
                    });
                }
            }
            return Ok(());
        }
        Command::SelectHotbar(_) => {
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
        Command::ToggleDoor(look) | Command::SleepBed(look) => {
            let session =
                SessionKey::from_raw(envelope.session()).ok_or(ServerError::Internal {
                    invariant: "block interaction session",
                })?;
            let kind = match envelope.command() {
                Command::ToggleDoor(_) => InteractionKind::Door,
                Command::SleepBed(_) => InteractionKind::Bed,
                _ => unreachable!(),
            };
            context.push_interaction(AuthorityInteraction {
                session,
                look,
                kind,
                sequence: envelope.sequence(),
            });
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
