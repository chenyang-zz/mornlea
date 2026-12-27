use super::*;

#[derive(Clone, Debug, PartialEq)]
pub enum ClientIntent {
    PlayerInput(PlayerControl),
    PlaceBlock(PlacementIntent),
    Resync(ResyncIntent),
    SelectHotbar(HotbarSlot),
    OpenContainer(LookAngles),
    TillSoil(LookAngles),
    BoneMeal(LookAngles),
    CollectWater(LookAngles),
    PlaceWater(LookAngles),
    ToggleDoor(LookAngles),
    SleepBed(LookAngles),
    MenuClick(MenuClick),
    CloseContainer,
    DropSelectedItem,
    EquipArmor,
    Chat(ChatIntent),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientIntentKind {
    PlayerInput,
    PlaceBlock,
    Resync,
    SelectHotbar,
    OpenContainer,
    TillSoil,
    BoneMeal,
    CollectWater,
    PlaceWater,
    ToggleDoor,
    SleepBed,
    MenuClick,
    CloseContainer,
    DropSelectedItem,
    EquipArmor,
    Chat,
}

impl ClientIntent {
    pub fn kind(&self) -> ClientIntentKind {
        match self {
            ClientIntent::PlayerInput(_) => ClientIntentKind::PlayerInput,
            ClientIntent::PlaceBlock(_) => ClientIntentKind::PlaceBlock,
            ClientIntent::Resync(_) => ClientIntentKind::Resync,
            ClientIntent::SelectHotbar(_) => ClientIntentKind::SelectHotbar,
            ClientIntent::OpenContainer(_) => ClientIntentKind::OpenContainer,
            ClientIntent::TillSoil(_) => ClientIntentKind::TillSoil,
            ClientIntent::BoneMeal(_) => ClientIntentKind::BoneMeal,
            ClientIntent::CollectWater(_) => ClientIntentKind::CollectWater,
            ClientIntent::PlaceWater(_) => ClientIntentKind::PlaceWater,
            ClientIntent::ToggleDoor(_) => ClientIntentKind::ToggleDoor,
            ClientIntent::SleepBed(_) => ClientIntentKind::SleepBed,
            ClientIntent::MenuClick(_) => ClientIntentKind::MenuClick,
            ClientIntent::CloseContainer => ClientIntentKind::CloseContainer,
            ClientIntent::DropSelectedItem => ClientIntentKind::DropSelectedItem,
            ClientIntent::EquipArmor => ClientIntentKind::EquipArmor,
            ClientIntent::Chat(_) => ClientIntentKind::Chat,
        }
    }

    pub fn to_play_intent(&self, sequence: u64) -> PlayIntent {
        match self {
            ClientIntent::PlayerInput(control) => {
                sequenced(sequence, Command::PlayerInput(*control))
            }
            ClientIntent::PlaceBlock(intent) => sequenced(sequence, Command::PlaceBlock(*intent)),
            ClientIntent::Resync(intent) => sequenced(sequence, Command::Resync(*intent)),
            ClientIntent::SelectHotbar(slot) => sequenced(sequence, Command::SelectHotbar(*slot)),
            ClientIntent::OpenContainer(look) => sequenced(sequence, Command::OpenContainer(*look)),
            ClientIntent::TillSoil(look) => sequenced(sequence, Command::TillSoil(*look)),
            ClientIntent::BoneMeal(look) => sequenced(sequence, Command::BoneMeal(*look)),
            ClientIntent::CollectWater(look) => sequenced(sequence, Command::CollectWater(*look)),
            ClientIntent::PlaceWater(look) => sequenced(sequence, Command::PlaceWater(*look)),
            ClientIntent::ToggleDoor(look) => sequenced(sequence, Command::ToggleDoor(*look)),
            ClientIntent::SleepBed(look) => sequenced(sequence, Command::SleepBed(*look)),
            ClientIntent::MenuClick(click) => sequenced(sequence, Command::MenuClick(*click)),
            ClientIntent::CloseContainer => sequenced(sequence, Command::CloseContainer),
            ClientIntent::DropSelectedItem => sequenced(sequence, Command::DropSelectedItem),
            ClientIntent::EquipArmor => sequenced(sequence, Command::EquipArmor),
            ClientIntent::Chat(chat) => PlayIntent::Chat(chat.clone()),
        }
    }

    pub fn from_play_intent(intent: &PlayIntent) -> Option<ClientIntent> {
        match intent {
            PlayIntent::Sequenced { command, .. } => Some(match command {
                Command::PlayerInput(control) => ClientIntent::PlayerInput(*control),
                Command::PlaceBlock(intent) => ClientIntent::PlaceBlock(*intent),
                Command::Resync(intent) => ClientIntent::Resync(*intent),
                Command::SelectHotbar(slot) => ClientIntent::SelectHotbar(*slot),
                Command::OpenContainer(look) => ClientIntent::OpenContainer(*look),
                Command::TillSoil(look) => ClientIntent::TillSoil(*look),
                Command::BoneMeal(look) => ClientIntent::BoneMeal(*look),
                Command::CollectWater(look) => ClientIntent::CollectWater(*look),
                Command::PlaceWater(look) => ClientIntent::PlaceWater(*look),
                Command::ToggleDoor(look) => ClientIntent::ToggleDoor(*look),
                Command::SleepBed(look) => ClientIntent::SleepBed(*look),
                Command::MenuClick(click) => ClientIntent::MenuClick(*click),
                Command::CloseContainer => ClientIntent::CloseContainer,
                Command::DropSelectedItem => ClientIntent::DropSelectedItem,
                Command::EquipArmor => ClientIntent::EquipArmor,
            }),
            PlayIntent::Chat(chat) => Some(ClientIntent::Chat(chat.clone())),
            PlayIntent::KeepAliveReply { .. } => None,
        }
    }

    pub fn encode_frame(&self, sequence: u64, scratch: &mut Vec<u8>) -> Result<usize, ClientError> {
        let packet = ClientPacket::try_from(self.to_play_intent(sequence)).map_err(wire_error)?;
        let payload = encode_payload(&packet)?;
        let framed = protocol::write_frame(packet.key().id, &payload).map_err(wire_error)?;
        let length = framed.len();
        scratch.clear();
        scratch.extend_from_slice(&framed);
        Ok(length)
    }
}

fn sequenced(sequence: u64, command: Command) -> PlayIntent {
    PlayIntent::Sequenced { sequence, command }
}

fn encode_payload(packet: &ClientPacket) -> Result<Vec<u8>, ClientError> {
    let mut buffer = vec![0u8; protocol::MAX_SMALL_PAYLOAD_BYTES + 16];
    let written = protocol::encode_client_into(packet, &mut buffer).map_err(wire_error)?;
    buffer.truncate(written);
    Ok(buffer)
}

fn wire_error(error: ProtocolError) -> ClientError {
    match error {
        ProtocolError::OutputTooSmall { .. } | ProtocolError::Allocation => ClientError::Capacity,
        _ => ClientError::InvalidInput,
    }
}

impl From<DomainError> for ClientError {
    fn from(_: DomainError) -> Self {
        ClientError::InvalidInput
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContainerOperation {
    MenuClick(MenuClick),
    Close,
}

impl ContainerOperation {
    pub fn classify(intent: &ClientIntent) -> Option<ContainerOperation> {
        match intent {
            ClientIntent::MenuClick(click) => match click.target() {
                MenuTarget::Container(_) => Some(ContainerOperation::MenuClick(*click)),
                MenuTarget::Inventory | MenuTarget::Workbench => None,
            },
            ClientIntent::CloseContainer => Some(ContainerOperation::Close),
            _ => None,
        }
    }
}
