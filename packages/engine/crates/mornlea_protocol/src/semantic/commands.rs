use super::*;

impl TryFrom<ClientPacket> for PlayIntent {
    type Error = ProtocolError;

    /// Converts one decoded client packet into the intent it names.
    ///
    /// Every arm runs the record's own gate first, so the packet's rules —
    /// including the reference regime of the view-addressed commands and the
    /// nonzero-sequence rule of the take-crafting-output command — are applied
    /// before any domain value is assembled, and the checked constructors
    /// behind this match cannot fail on a record that passed it.
    ///
    /// The two negotiation records are refused with
    /// [`ProtocolError::UnknownPacket`]: a hello and a login start name no play
    /// intent, and this is the same variant the registry answers an
    /// unregistered key with, so one condition has one answer.
    fn try_from(packet: ClientPacket) -> Result<Self, Self::Error> {
        match packet {
            ClientPacket::ClientHello(_) | ClientPacket::LoginStart(_) => {
                Err(ProtocolError::UnknownPacket)
            }
            ClientPacket::PlayerInput(input) => {
                input.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: input.sequence,
                    command: Command::PlayerInput(PlayerControl::new(PlayerControlParts {
                        movement: Movement {
                            move_x: input.move_x,
                            move_z: input.move_z,
                            jump: input.jump,
                        },
                        look: look_angles(input.yaw, input.pitch)?,
                        actions: HeldActions {
                            primary: input.mining,
                            eating: input.eating,
                            sprinting: input.sprinting,
                            sneaking: input.sneaking,
                        },
                    })),
                })
            }
            ClientPacket::PlaceBlock(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::PlaceBlock(
                        PlacementIntent::try_new(
                            look_angles(command.yaw, command.pitch)?,
                            command.slot,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::RequestChunkResync(request) => {
                request.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: request.sequence,
                    command: Command::Resync(
                        ResyncIntent::try_new(
                            request.dimension.get(),
                            ChunkPos::new(request.chunk_x, request.chunk_z),
                            request.have_revision,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::KeepAliveReply(reply) => {
                reply.validate()?;
                Ok(PlayIntent::KeepAliveReply { token: reply.token })
            }
            ClientPacket::SelectHotbar(selection) => {
                selection.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: selection.sequence,
                    command: Command::SelectHotbar(
                        HotbarSlot::new(selection.slot).map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::MoveInventoryStack(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::MoveInventory(
                        InventoryMove::try_new(command.from, command.to).map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::MoveCraftingStack(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::MoveCrafting(
                        CraftingMove::try_new(command.from, command.to).map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::OpenContainer(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::OpenContainer(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::MoveContainerStack(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::MoveContainer(
                        domain::ContainerMove::try_new(
                            ChunkPos::new(command.container.chunk_x, command.container.chunk_z),
                            container_kind(command.container.kind)?,
                            command.container.slot,
                            command.container.generation,
                            command.from,
                            command.to,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::CloseContainer(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::CloseContainer,
                })
            }
            ClientPacket::DropSelectedItem(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::DropSelectedItem,
                })
            }
            ClientPacket::ChatCommand(command) => {
                command.validate()?;
                Ok(PlayIntent::Chat(
                    ChatIntent::try_new(
                        CommandText::try_from_canonical(command.text)
                            .map_err(|_| ProtocolError::InvalidString)?,
                    )
                    .map_err(wire_error)?,
                ))
            }
            ClientPacket::TillSoil(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::TillSoil(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::BoneMeal(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::BoneMeal(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::TakeCraftingOutput(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::TakeCraftingOutput,
                })
            }
            ClientPacket::CollectWater(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::CollectWater(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::PlaceWater(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::PlaceWater(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::EquipArmor(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::EquipArmor,
                })
            }
            ClientPacket::MoveStackPartial(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::MovePartial(
                        PartialMove::try_new(
                            stack_view(&command.container, command.view)?,
                            command.from,
                            command.to,
                            command.single,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::QuickMoveStack(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::QuickMove(
                        StackSource::try_new(
                            stack_view(&command.container, command.view)?,
                            command.from,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
            ClientPacket::DropStack(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::DropStack(
                        StackSource::try_new(
                            stack_view(&command.container, command.view)?,
                            command.slot,
                        )
                        .map_err(wire_error)?,
                    ),
                })
            }
        }
    }
}

impl TryFrom<PlayIntent> for ClientPacket {
    type Error = ProtocolError;

    /// Converts one intent back into the packet that publishes it.
    ///
    /// The sequence is reattached only where the wire carries one: the chat
    /// channel and the keep alive reply publish no sequence, and the nineteen
    /// sequenced commands publish the value the intent holds. Each concrete
    /// constructor is the family's own gate, so an intent that names a value
    /// the wire refuses — a zero `TakeCraftingOutput` sequence, an
    /// out-of-range slot, a malformed reference — is refused here rather than
    /// published. The adapter adds no sequence policy of its own; the nonzero
    /// rule for `TakeCraftingOutput` belongs to the packet and, independently,
    /// to the domain envelope.
    fn try_from(intent: PlayIntent) -> Result<Self, Self::Error> {
        match intent {
            PlayIntent::Sequenced { sequence, command } => match command {
                Command::PlayerInput(control) => Ok(ClientPacket::PlayerInput(PlayerInput::new(
                    sequence,
                    control.movement().move_x,
                    control.movement().move_z,
                    control.movement().jump,
                    control.look().yaw(),
                    control.look().pitch(),
                    control.actions().primary,
                    control.actions().eating,
                    control.actions().sprinting,
                    control.actions().sneaking,
                )?)),
                Command::PlaceBlock(intent) => Ok(ClientPacket::PlaceBlock(PlaceBlock::new(
                    sequence,
                    intent.look().yaw(),
                    intent.look().pitch(),
                    intent.slot().get(),
                )?)),
                Command::Resync(intent) => {
                    Ok(ClientPacket::RequestChunkResync(RequestChunkResync::new(
                        sequence,
                        intent.dimension(),
                        intent.chunk().x(),
                        intent.chunk().z(),
                        intent.have_revision(),
                    )))
                }
                Command::SelectHotbar(slot) => Ok(ClientPacket::SelectHotbar(SelectHotbar::new(
                    sequence,
                    slot.get(),
                )?)),
                Command::OpenContainer(look) => Ok(ClientPacket::OpenContainer(
                    OpenContainer::new(sequence, look.yaw(), look.pitch())?,
                )),
                Command::TillSoil(look) => Ok(ClientPacket::TillSoil(TillSoil::new(
                    sequence,
                    look.yaw(),
                    look.pitch(),
                )?)),
                Command::BoneMeal(look) => Ok(ClientPacket::BoneMeal(BoneMeal::new(
                    sequence,
                    look.yaw(),
                    look.pitch(),
                )?)),
                Command::CollectWater(look) => Ok(ClientPacket::CollectWater(CollectWater::new(
                    sequence,
                    look.yaw(),
                    look.pitch(),
                )?)),
                Command::PlaceWater(look) => Ok(ClientPacket::PlaceWater(PlaceWater::new(
                    sequence,
                    look.yaw(),
                    look.pitch(),
                )?)),
                Command::MoveInventory(move_command) => Ok(ClientPacket::MoveInventoryStack(
                    MoveInventoryStack::new(sequence, move_command.from(), move_command.to())?,
                )),
                Command::MoveCrafting(move_command) => Ok(ClientPacket::MoveCraftingStack(
                    MoveCraftingStack::new(sequence, move_command.from(), move_command.to())?,
                )),
                Command::MoveContainer(move_command) => {
                    let container = move_command.container();
                    Ok(ClientPacket::MoveContainerStack(MoveContainerStack::new(
                        sequence,
                        wire_container(&container),
                        move_command.from(),
                        move_command.to(),
                    )?))
                }
                Command::CloseContainer => {
                    Ok(ClientPacket::CloseContainer(CloseContainer::new(sequence)))
                }
                Command::DropSelectedItem => Ok(ClientPacket::DropSelectedItem(
                    DropSelectedItem::new(sequence),
                )),
                Command::TakeCraftingOutput => Ok(ClientPacket::TakeCraftingOutput(
                    TakeCraftingOutput::new(sequence)?,
                )),
                Command::EquipArmor => Ok(ClientPacket::EquipArmor(EquipArmor::new(sequence))),
                Command::MovePartial(partial) => {
                    let (view, container) = wire_stack_view(partial.view());
                    Ok(ClientPacket::MoveStackPartial(MoveStackPartial::new(
                        sequence,
                        container,
                        view,
                        partial.from(),
                        partial.to(),
                        partial.single(),
                    )?))
                }
                Command::QuickMove(source) => {
                    let (view, container) = wire_stack_view(source.view());
                    Ok(ClientPacket::QuickMoveStack(QuickMoveStack::new(
                        sequence,
                        container,
                        view,
                        source.slot(),
                    )?))
                }
                Command::DropStack(source) => {
                    let (view, container) = wire_stack_view(source.view());
                    Ok(ClientPacket::DropStack(DropStack::new(
                        sequence,
                        container,
                        view,
                        source.slot(),
                    )?))
                }
            },
            PlayIntent::Chat(intent) => Ok(ClientPacket::ChatCommand(ChatCommand::new(
                intent.text().as_str().to_owned(),
            )?)),
            PlayIntent::KeepAliveReply { token } => {
                Ok(ClientPacket::KeepAliveReply(KeepAliveReply::new(token)?))
            }
        }
    }
}
