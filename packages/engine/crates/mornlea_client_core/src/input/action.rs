use super::*;

/// The closed C1 semantic action set in exact contract order: the nineteen
/// F1 domain commands plus separate chat. `KeepAliveReply` is a session
/// control reply and is never a batch action.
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
    MoveInventory(InventoryMove),
    MoveCrafting(CraftingMove),
    MoveContainer(ContainerMove),
    CloseContainer,
    DropSelectedItem,
    TakeCraftingOutput,
    EquipArmor,
    MovePartial(PartialMove),
    QuickMove(StackSource),
    DropStack(StackSource),
    Chat(ChatIntent),
}

/// One unit tag per accepted semantic action, in the exact `ClientIntent`
/// order. The conversion is exhaustive and the contract test rejects
/// registry drift between the two sets.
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
    MoveInventory,
    MoveCrafting,
    MoveContainer,
    CloseContainer,
    DropSelectedItem,
    TakeCraftingOutput,
    EquipArmor,
    MovePartial,
    QuickMove,
    DropStack,
    Chat,
}

impl ClientIntent {
    /// The exhaustive kind tag of this action.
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
            ClientIntent::MoveInventory(_) => ClientIntentKind::MoveInventory,
            ClientIntent::MoveCrafting(_) => ClientIntentKind::MoveCrafting,
            ClientIntent::MoveContainer(_) => ClientIntentKind::MoveContainer,
            ClientIntent::CloseContainer => ClientIntentKind::CloseContainer,
            ClientIntent::DropSelectedItem => ClientIntentKind::DropSelectedItem,
            ClientIntent::TakeCraftingOutput => ClientIntentKind::TakeCraftingOutput,
            ClientIntent::EquipArmor => ClientIntentKind::EquipArmor,
            ClientIntent::MovePartial(_) => ClientIntentKind::MovePartial,
            ClientIntent::QuickMove(_) => ClientIntentKind::QuickMove,
            ClientIntent::DropStack(_) => ClientIntentKind::DropStack,
            ClientIntent::Chat(_) => ClientIntentKind::Chat,
        }
    }

    /// The F1 mapping table, outbound half: the intent becomes the original
    /// F1 play intent, sequenced for the nineteen commands and unsequenced
    /// for chat. The caller owns the sequence; chat never takes one.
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
            ClientIntent::MoveInventory(move_) => {
                sequenced(sequence, Command::MoveInventory(*move_))
            }
            ClientIntent::MoveCrafting(move_) => sequenced(sequence, Command::MoveCrafting(*move_)),
            ClientIntent::MoveContainer(move_) => {
                sequenced(sequence, Command::MoveContainer(*move_))
            }
            ClientIntent::CloseContainer => sequenced(sequence, Command::CloseContainer),
            ClientIntent::DropSelectedItem => sequenced(sequence, Command::DropSelectedItem),
            ClientIntent::TakeCraftingOutput => sequenced(sequence, Command::TakeCraftingOutput),
            ClientIntent::EquipArmor => sequenced(sequence, Command::EquipArmor),
            ClientIntent::MovePartial(partial) => {
                sequenced(sequence, Command::MovePartial(*partial))
            }
            ClientIntent::QuickMove(source) => sequenced(sequence, Command::QuickMove(*source)),
            ClientIntent::DropStack(source) => sequenced(sequence, Command::DropStack(*source)),
            ClientIntent::Chat(chat) => PlayIntent::Chat(chat.clone()),
        }
    }

    /// The F1 mapping table, inbound half: one decoded play intent becomes
    /// the semantic action it names, or `None` for the keep-alive reply that
    /// is session control rather than play.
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
                Command::MoveInventory(move_) => ClientIntent::MoveInventory(*move_),
                Command::MoveCrafting(move_) => ClientIntent::MoveCrafting(*move_),
                Command::MoveContainer(move_) => ClientIntent::MoveContainer(*move_),
                Command::CloseContainer => ClientIntent::CloseContainer,
                Command::DropSelectedItem => ClientIntent::DropSelectedItem,
                Command::TakeCraftingOutput => ClientIntent::TakeCraftingOutput,
                Command::EquipArmor => ClientIntent::EquipArmor,
                Command::MovePartial(partial) => ClientIntent::MovePartial(*partial),
                Command::QuickMove(source) => ClientIntent::QuickMove(*source),
                Command::DropStack(source) => ClientIntent::DropStack(*source),
            }),
            PlayIntent::Chat(chat) => Some(ClientIntent::Chat(chat.clone())),
            PlayIntent::KeepAliveReply { .. } => None,
        }
    }

    /// Encodes this action as one complete prefix-inclusive F1 frame.
    ///
    /// The concrete packet constructor is the family's own gate, so a value
    /// the wire refuses is refused here rather than published. The returned
    /// frame length is the outbound byte charge.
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

/// Encodes one packet payload into an owned buffer via the registry's
/// exhaustive dispatcher, so no second encoder exists on this path.
fn encode_payload(packet: &ClientPacket) -> Result<Vec<u8>, ClientError> {
    // The largest client payload is bounded by the small-payload ceiling, so
    // one bounded scratch is always sufficient for a single record.
    let mut buffer = vec![0u8; protocol::MAX_SMALL_PAYLOAD_BYTES + 16];
    let written = protocol::encode_client_into(packet, &mut buffer).map_err(wire_error)?;
    buffer.truncate(written);
    Ok(buffer)
}

/// Maps the protocol failure classes onto the client error set: a capacity
/// or sizing refusal is `Capacity`, every other wire refusal is a malformed
/// input.
fn wire_error(error: ProtocolError) -> ClientError {
    match error {
        ProtocolError::OutputTooSmall { .. } | ProtocolError::Allocation => ClientError::Capacity,
        _ => ClientError::InvalidInput,
    }
}

impl From<DomainError> for ClientError {
    fn from(_: DomainError) -> Self {
        // Every checked domain rejection of a client-supplied payload is an
        // invalid input at this boundary; the payload types make the finer
        // domain classification unrepresentable here.
        ClientError::InvalidInput
    }
}

/// The checked classification of the container-addressed intents. It is not
/// a second wire command; a token is required for the container and close
/// intents and for partial/quick/drop actions whose accepted source region
/// is the current external container.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContainerOperation {
    Move(ContainerMove),
    Partial(PartialMove),
    QuickMove(StackSource),
    DropStack(StackSource),
    Close,
}

impl ContainerOperation {
    /// The checked classification of one intent's container operation, or
    /// `None` when the intent addresses no container region at all.
    pub fn classify(intent: &ClientIntent) -> Option<ContainerOperation> {
        match intent {
            ClientIntent::MoveContainer(move_) => Some(ContainerOperation::Move(*move_)),
            ClientIntent::CloseContainer => Some(ContainerOperation::Close),
            ClientIntent::MovePartial(partial) => match partial.view() {
                StackView::Container(_) => Some(ContainerOperation::Partial(*partial)),
                _ => None,
            },
            ClientIntent::QuickMove(source) => match source.view() {
                StackView::Container(_) => Some(ContainerOperation::QuickMove(*source)),
                _ => None,
            },
            ClientIntent::DropStack(source) => match source.view() {
                StackView::Container(_) => Some(ContainerOperation::DropStack(*source)),
                _ => None,
            },
            _ => None,
        }
    }
}
