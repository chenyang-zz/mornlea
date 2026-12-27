use super::*;

impl TryFrom<ClientPacket> for PlayIntent {
    type Error = ProtocolError;

    /// Converts a client packet into a [`PlayIntent`]; rejects `LoginStart` with [`ProtocolError::UnknownPacket`].
    fn try_from(packet: ClientPacket) -> Result<Self, Self::Error> {
        match packet {
            ClientPacket::LoginStart(_) => Err(ProtocolError::UnknownPacket),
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
            ClientPacket::MenuClick(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::MenuClick(command.to_domain()?),
                })
            }
            ClientPacket::OpenContainer(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::OpenContainer(look_angles(command.yaw, command.pitch)?),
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
            ClientPacket::ToggleDoor(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::ToggleDoor(look_angles(command.yaw, command.pitch)?),
                })
            }
            ClientPacket::SleepBed(command) => {
                command.validate()?;
                Ok(PlayIntent::Sequenced {
                    sequence: command.sequence,
                    command: Command::SleepBed(look_angles(command.yaw, command.pitch)?),
                })
            }
        }
    }
}

impl TryFrom<PlayIntent> for ClientPacket {
    type Error = ProtocolError;

    fn try_from(intent: PlayIntent) -> Result<Self, Self::Error> {
        match intent {
            PlayIntent::Sequenced { sequence, command } => {
                match command {
                    Command::PlayerInput(control) => {
                        Ok(ClientPacket::PlayerInput(PlayerInput::new(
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
                        )?))
                    }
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
                    Command::SelectHotbar(slot) => Ok(ClientPacket::SelectHotbar(
                        SelectHotbar::new(sequence, slot.get())?,
                    )),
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
                    Command::CollectWater(look) => Ok(ClientPacket::CollectWater(
                        CollectWater::new(sequence, look.yaw(), look.pitch())?,
                    )),
                    Command::PlaceWater(look) => Ok(ClientPacket::PlaceWater(PlaceWater::new(
                        sequence,
                        look.yaw(),
                        look.pitch(),
                    )?)),
                    Command::ToggleDoor(look) => Ok(ClientPacket::ToggleDoor(ToggleDoor::new(
                        sequence,
                        look.yaw(),
                        look.pitch(),
                    )?)),
                    Command::SleepBed(look) => Ok(ClientPacket::SleepBed(SleepBed::new(
                        sequence,
                        look.yaw(),
                        look.pitch(),
                    )?)),
                    Command::MenuClick(click) => Ok(ClientPacket::MenuClick(
                        MenuClick::from_domain(sequence, click, wire_container)?,
                    )),
                    Command::CloseContainer => {
                        Ok(ClientPacket::CloseContainer(CloseContainer::new(sequence)))
                    }
                    Command::DropSelectedItem => Ok(ClientPacket::DropSelectedItem(
                        DropSelectedItem::new(sequence),
                    )),
                    Command::EquipArmor => Ok(ClientPacket::EquipArmor(EquipArmor::new(sequence))),
                }
            }
            PlayIntent::Chat(intent) => Ok(ClientPacket::ChatCommand(ChatCommand::new(
                intent.text().as_str().to_owned(),
            )?)),
            PlayIntent::KeepAliveReply { token } => {
                Ok(ClientPacket::KeepAliveReply(KeepAliveReply::new(token)?))
            }
        }
    }
}
