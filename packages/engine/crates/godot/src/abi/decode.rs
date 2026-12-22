use super::*;

/// The checked core configuration one `open_core` call carries: the accepted limits,
/// deadline policy, and native connector capability resolved by the bridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreOpenSpec {
    pub limits: ClientLimits,
    pub hello_ms: u32,
    pub login_ms: u32,
    pub connector_capability: u64,
}

/// Decodes the `open_core` configuration. Every limit is canonical
/// `u64` text and the whole set must pass the accepted frozen ceilings
/// (a zero or over-limit field rejects before anything opens).
pub fn decode_open_core(value: &BoundaryValue) -> Result<CoreOpenSpec, ClientError> {
    value.exact_fields(&["limits", "hello_ms", "login_ms", "connector_capability"])?;
    let limits_value = required(value, "limits")?;
    limits_value.exact_fields(&LIMIT_FIELDS)?;
    let mut fields = [0u64; 12];
    for (index, name) in LIMIT_FIELDS.iter().enumerate() {
        fields[index] = u64_from_text(required(limits_value, name)?)?;
    }
    let limits = ClientLimits::try_new_with(
        fields[0] as usize,
        fields[1] as usize,
        fields[2] as usize,
        fields[3] as usize,
        fields[4] as usize,
        fields[5] as usize,
        fields[6] as usize,
        fields[7] as usize,
        fields[8] as usize,
        fields[9] as usize,
        fields[10] as usize,
        fields[11] as usize,
    )?;
    let hello_ms = u32_from(required(value, "hello_ms")?)?;
    let login_ms = u32_from(required(value, "login_ms")?)?;
    if hello_ms == 0 || login_ms == 0 {
        return Err(ClientError::InvalidInput);
    }
    let connector_capability = u64_from_text(required(value, "connector_capability")?)?;
    if connector_capability == 0 {
        return Err(ClientError::InvalidInput);
    }
    Ok(CoreOpenSpec {
        limits,
        hello_ms,
        login_ms,
        connector_capability,
    })
}

/// Decodes the checked endpoint union. A TCP host is a validated numeric
/// IP literal, never a DNS name: the boundary performs no lookup.
pub fn decode_endpoint(value: &BoundaryValue) -> Result<Endpoint, ClientError> {
    let (tag, payload) = value.tag().ok_or(ClientError::InvalidInput)?;
    match tag {
        "Memory" => {
            payload.exact_fields(&["connector_id"])?;
            let raw = u64_from_text(required(payload, "connector_id")?)?;
            let connector_id = std::num::NonZeroU64::new(raw).ok_or(ClientError::InvalidInput)?;
            Ok(Endpoint::Memory { connector_id })
        }
        "Tcp" => {
            payload.exact_fields(&["host", "port"])?;
            let host = required(payload, "host")?.as_text()?.to_string();
            let port = u16_from(required(payload, "port")?)?;
            let address: std::net::SocketAddr = format!("{host}:{port}")
                .parse()
                .map_err(|_| ClientError::InvalidInput)?;
            Ok(Endpoint::Tcp(address))
        }
        _ => Err(ClientError::InvalidInput),
    }
}

/// Decodes the checked login identity: the exact protocol `LoginStart`
/// parts — UUID identity, canonical display name, view distance — with
/// the identity rules enforced by the protocol constructor itself.
pub fn decode_identity(value: &BoundaryValue) -> Result<ClientIdentity, ClientError> {
    value.exact_fields(&["login"])?;
    let login = required(value, "login")?;
    login.exact_fields(&["player_id", "display_name", "view_distance"])?;
    let player_id = PlayerId::try_from_bytes(uuid_from_hex(required(login, "player_id")?)?)
        .map_err(|_| ClientError::InvalidInput)?;
    let display_name = required(login, "display_name")?.as_text()?.to_string();
    let view_distance = u8_from(required(login, "view_distance")?)?;
    let start = LoginStart::new(player_id, display_name, view_distance)
        .map_err(|_| ClientError::InvalidInput)?;
    ClientIdentity::try_new(start)
}

/// Decodes the bounded step work request.
pub fn decode_work(value: &BoundaryValue) -> Result<ClientWorkBudget, ClientError> {
    value.exact_fields(&["messages", "meshes", "far_terrain"])?;
    let messages = u16_from(required(value, "messages")?)?;
    let meshes = u16_from(required(value, "meshes")?)?;
    let far_terrain = required(value, "far_terrain")?.as_bool()?;
    Ok(ClientWorkBudget::try_new(messages, meshes)?.with_far_terrain(far_terrain))
}

/// Decodes the epoch text of an epoch-addressed call.
pub fn decode_epoch(value: &BoundaryValue) -> Result<SessionEpoch, ClientError> {
    SessionEpoch::try_new(u64_from_text(value)?)
}

// ------------------------------------------------------------------
// The twenty-action input batch
// ------------------------------------------------------------------

/// Decodes one look-angles pair.
fn decode_look(value: &BoundaryValue) -> Result<LookAngles, ClientError> {
    value.exact_fields(&["yaw", "pitch"])?;
    let yaw = required(value, "yaw")?.as_finite_float()?;
    let pitch = required(value, "pitch")?.as_finite_float()?;
    let (yaw, pitch) = (yaw as f32, pitch as f32);
    if !yaw.is_finite() || !pitch.is_finite() {
        return Err(ClientError::InvalidInput);
    }
    LookAngles::try_new(yaw, pitch).map_err(|_| ClientError::InvalidInput)
}

/// Decodes one chunk column pair.
fn decode_chunk(value: &BoundaryValue) -> Result<domain::ChunkPos, ClientError> {
    value.exact_fields(&["x", "z"])?;
    let x = i32_from(required(value, "x")?)?;
    let z = i32_from(required(value, "z")?)?;
    Ok(domain::ChunkPos::new(x, z))
}

/// Decodes one container reference parts value.
fn decode_container_ref(value: &BoundaryValue) -> Result<ContainerRef, ClientError> {
    value.exact_fields(&["chunk", "kind", "slot", "generation"])?;
    let chunk = decode_chunk(required(value, "chunk")?)?;
    let kind = match required(value, "kind")?.as_text()? {
        "Furnace" => ContainerKind::Furnace,
        "Chest" => ContainerKind::Chest,
        _ => return Err(ClientError::InvalidInput),
    };
    let slot = u8_from(required(value, "slot")?)?;
    let generation = u32_from(required(value, "generation")?)?;
    ContainerRef::try_new(chunk, kind, slot, generation).map_err(|_| ClientError::InvalidInput)
}

fn decode_menu_target(value: &BoundaryValue) -> Result<MenuTarget, ClientError> {
    let (tag, payload) = value.tag().ok_or(ClientError::InvalidInput)?;
    match tag {
        "Inventory" => {
            nullary(payload)?;
            Ok(MenuTarget::Inventory)
        }
        "Workbench" => {
            nullary(payload)?;
            Ok(MenuTarget::Workbench)
        }
        "Container" => Ok(MenuTarget::Container(decode_container_ref(payload)?)),
        _ => Err(ClientError::InvalidInput),
    }
}

fn decode_menu_action(value: &BoundaryValue) -> Result<MenuAction, ClientError> {
    let (tag, payload) = value.tag().ok_or(ClientError::InvalidInput)?;
    match tag {
        "Pickup" => {
            payload.exact_fields(&["slot", "primary"])?;
            Ok(MenuAction::Pickup {
                slot: u8_from(required(payload, "slot")?)?,
                primary: required(payload, "primary")?.as_bool()?,
            })
        }
        "ThrowCarried" => {
            payload.exact_fields(&["primary"])?;
            Ok(MenuAction::ThrowCarried {
                primary: required(payload, "primary")?.as_bool()?,
            })
        }
        "QuickMove" => {
            payload.exact_fields(&["slot"])?;
            Ok(MenuAction::QuickMove {
                slot: u8_from(required(payload, "slot")?)?,
            })
        }
        "Swap" => {
            payload.exact_fields(&["slot", "hotbar"])?;
            let hotbar = u8_from(required(payload, "hotbar")?)?;
            Ok(MenuAction::Swap {
                slot: u8_from(required(payload, "slot")?)?,
                hotbar: HotbarSlot::new(hotbar).map_err(into_error)?,
            })
        }
        "ThrowSlot" => {
            payload.exact_fields(&["slot", "whole"])?;
            Ok(MenuAction::ThrowSlot {
                slot: u8_from(required(payload, "slot")?)?,
                whole: required(payload, "whole")?.as_bool()?,
            })
        }
        "QuickCraftStart" => {
            payload.exact_fields(&["mode"])?;
            let mode = match required(payload, "mode")?.as_text()? {
                "EvenSplit" => DragMode::EvenSplit,
                "SingleEach" => DragMode::SingleEach,
                _ => return Err(ClientError::InvalidInput),
            };
            Ok(MenuAction::QuickCraftStart { mode })
        }
        "QuickCraftAdd" => {
            payload.exact_fields(&["slot"])?;
            Ok(MenuAction::QuickCraftAdd {
                slot: u8_from(required(payload, "slot")?)?,
            })
        }
        "QuickCraftEnd" => {
            nullary(payload)?;
            Ok(MenuAction::QuickCraftEnd)
        }
        "PickupAll" => {
            payload.exact_fields(&["slot"])?;
            Ok(MenuAction::PickupAll {
                slot: u8_from(required(payload, "slot")?)?,
            })
        }
        _ => Err(ClientError::InvalidInput),
    }
}

/// Decodes the nullary-action rule: the payload must be exactly null.
fn nullary(value: &BoundaryValue) -> Result<(), ClientError> {
    match value {
        BoundaryValue::Null => Ok(()),
        _ => Err(ClientError::InvalidInput),
    }
}

/// Decodes one intent payload by its closed tag. The twenty tags are the
/// exact `ClientIntent` variant names; the payload parts are the F1
/// public parts of each record, and a nullary action carries a null
/// payload. No wire bytes are serialized here.
fn decode_intent_payload(tag: &str, payload: &BoundaryValue) -> Result<ClientIntent, ClientError> {
    let intent = match tag {
        "PlayerInput" => {
            payload.exact_fields(&["movement", "look", "actions"])?;
            let movement_value = required(payload, "movement")?;
            movement_value.exact_fields(&["move_x", "move_z", "jump"])?;
            let movement = domain::Movement {
                move_x: i8_from(required(movement_value, "move_x")?)?,
                move_z: i8_from(required(movement_value, "move_z")?)?,
                jump: required(movement_value, "jump")?.as_bool()?,
            };
            let look = decode_look(required(payload, "look")?)?;
            let actions_value = required(payload, "actions")?;
            actions_value.exact_fields(&["primary", "eating", "sprinting", "sneaking"])?;
            let actions = HeldActions {
                primary: required(actions_value, "primary")?.as_bool()?,
                eating: required(actions_value, "eating")?.as_bool()?,
                sprinting: required(actions_value, "sprinting")?.as_bool()?,
                sneaking: required(actions_value, "sneaking")?.as_bool()?,
            };
            ClientIntent::PlayerInput(PlayerControl::new(PlayerControlParts {
                movement,
                look,
                actions,
            }))
        }
        "PlaceBlock" => {
            payload.exact_fields(&["look", "slot"])?;
            let look = decode_look(required(payload, "look")?)?;
            let slot = u8_from(required(payload, "slot")?)?;
            ClientIntent::PlaceBlock(PlacementIntent::try_new(look, slot).map_err(into_error)?)
        }
        "Resync" => {
            payload.exact_fields(&["dimension", "chunk", "have_revision"])?;
            let dimension = u8_from(required(payload, "dimension")?)?;
            let chunk = decode_chunk(required(payload, "chunk")?)?;
            let have_revision = u64_from_text(required(payload, "have_revision")?)?;
            ClientIntent::Resync(
                ResyncIntent::try_new(dimension, chunk, have_revision).map_err(into_error)?,
            )
        }
        "SelectHotbar" => {
            payload.exact_fields(&["slot"])?;
            let slot = u8_from(required(payload, "slot")?)?;
            ClientIntent::SelectHotbar(HotbarSlot::new(slot).map_err(into_error)?)
        }
        "OpenContainer" | "TillSoil" | "BoneMeal" | "CollectWater" | "PlaceWater" => {
            payload.exact_fields(&["look"])?;
            let look = decode_look(required(payload, "look")?)?;
            match tag {
                "OpenContainer" => ClientIntent::OpenContainer(look),
                "TillSoil" => ClientIntent::TillSoil(look),
                "BoneMeal" => ClientIntent::BoneMeal(look),
                "CollectWater" => ClientIntent::CollectWater(look),
                _ => ClientIntent::PlaceWater(look),
            }
        }
        "MenuClick" => {
            payload.exact_fields(&["target", "action"])?;
            let target = decode_menu_target(required(payload, "target")?)?;
            let action = decode_menu_action(required(payload, "action")?)?;
            ClientIntent::MenuClick(MenuClick::try_new(target, action).map_err(into_error)?)
        }
        "CloseContainer" => {
            nullary(payload)?;
            ClientIntent::CloseContainer
        }
        "DropSelectedItem" => {
            nullary(payload)?;
            ClientIntent::DropSelectedItem
        }
        "EquipArmor" => {
            nullary(payload)?;
            ClientIntent::EquipArmor
        }
        "Chat" => {
            payload.exact_fields(&["text"])?;
            let text = required(payload, "text")?.as_text()?.to_string();
            let command = CommandText::try_from_canonical(text).map_err(into_error)?;
            ClientIntent::Chat(ChatIntent::try_new(command).map_err(into_error)?)
        }
        _ => return Err(ClientError::InvalidInput),
    };
    Ok(intent)
}

/// Domain rejections collapse to the boundary's invalid-input class.
fn into_error(_: domain::DomainError) -> ClientError {
    ClientError::InvalidInput
}

/// Decodes one container view token.
fn decode_container_token(value: &BoundaryValue) -> Result<ContainerToken, ClientError> {
    value.exact_fields(&["epoch", "reference", "confirmed_revision"])?;
    let epoch = decode_epoch(required(value, "epoch")?)?;
    let reference = decode_container_ref(required(value, "reference")?)?;
    let revision = u64_from_text(required(value, "confirmed_revision")?)?;
    ContainerToken::try_new(epoch, reference, ConfirmedRevision::new(revision))
}

/// Decodes one crafting view token. It deliberately carries no container
/// reference and no generation.
fn decode_crafting_token(value: &BoundaryValue) -> Result<CraftingViewToken, ClientError> {
    value.exact_fields(&["epoch", "confirmed_revision", "size"])?;
    let epoch = decode_epoch(required(value, "epoch")?)?;
    let revision = u64_from_text(required(value, "confirmed_revision")?)?;
    let size = match required(value, "size")?.as_text()? {
        "Personal" => CraftingSize::Personal,
        "Workbench" => CraftingSize::Workbench,
        _ => return Err(ClientError::InvalidInput),
    };
    CraftingViewToken::try_new(epoch, ConfirmedRevision::new(revision), size)
}

/// Decodes one batch action: the tagged intent plus the optional tokens.
/// Every action carries both token keys; an absent key is a shape error
/// and a present token is a checked value.
fn decode_action(value: &BoundaryValue) -> Result<InputAction, ClientError> {
    value.exact_fields(&["intent", "container", "crafting"])?;
    let intent_value = required(value, "intent")?;
    let (tag, payload) = intent_value.tag().ok_or(ClientError::InvalidInput)?;
    let intent = decode_intent_payload(tag, payload)?;
    let container = match optional(value, "container")? {
        BoundaryValue::Null => None,
        token => Some(decode_container_token(token)?),
    };
    let crafting = match optional(value, "crafting")? {
        BoundaryValue::Null => None,
        token => Some(decode_crafting_token(token)?),
    };
    Ok(InputAction {
        intent,
        container,
        crafting,
    })
}

/// Decodes the whole input batch: the epoch text, the action vector and
/// every action's checked payload and tokens. The 128-action ceiling is
/// the C1 constructor's own; a 129th action rejects the complete batch
/// with the typed capacity error before any core call runs.
pub fn decode_input_batch(value: &BoundaryValue) -> Result<InputBatch, ClientError> {
    value.exact_fields(&["epoch", "actions"])?;
    let epoch = decode_epoch(required(value, "epoch")?)?;
    let actions_value = required(value, "actions")?;
    let items = actions_value.as_list()?;
    check_input_action_count(items.len())?;
    let mut actions = Vec::with_capacity(items.len());
    for item in items {
        actions.push(decode_action(item)?);
    }
    InputBatch::try_new(epoch, actions)
}

// ------------------------------------------------------------------
// Result rendering
// ------------------------------------------------------------------

/// Renders the input receipt's closed union.
pub fn render_receipt(receipt: &InputReceipt) -> BoundaryValue {
    match receipt {
        InputReceipt::Noop => BoundaryValue::tagged("Noop", BoundaryValue::Null),
        InputReceipt::Queued {
            epoch,
            first_sequence,
            sequenced_count,
            chat_count,
        } => BoundaryValue::tagged(
            "Queued",
            BoundaryValue::fields([
                ("epoch", u64_text(epoch.get())),
                (
                    "first_sequence",
                    first_sequence.map_or(BoundaryValue::Null, u64_text),
                ),
                (
                    "sequenced_count",
                    BoundaryValue::Int(i64::from(*sequenced_count)),
                ),
                ("chat_count", BoundaryValue::Int(i64::from(*chat_count))),
            ]),
        ),
    }
}

/// Renders the terminal close reason's closed union.
pub(crate) fn render_close_reason(reason: &CloseReason) -> BoundaryValue {
    match reason {
        CloseReason::LocalClose => BoundaryValue::tagged("LocalClose", BoundaryValue::Null),
        CloseReason::Timeout => BoundaryValue::tagged("Timeout", BoundaryValue::Null),
        CloseReason::Capacity => BoundaryValue::tagged("Capacity", BoundaryValue::Null),
        CloseReason::Internal => BoundaryValue::tagged("Internal", BoundaryValue::Null),
        CloseReason::RemoteDisconnect(text) => BoundaryValue::tagged(
            "RemoteDisconnect",
            BoundaryValue::Text(text.as_str().to_string()),
        ),
        CloseReason::LoginRejected(text) => BoundaryValue::tagged(
            "LoginRejected",
            BoundaryValue::Text(text.as_str().to_string()),
        ),
    }
}

/// Renders the checked step report copy.
pub fn render_step_report(report: &StepReport) -> BoundaryValue {
    BoundaryValue::fields([
        ("epoch", u64_text(report.epoch().get())),
        (
            "confirmed_revision",
            u64_text(report.confirmed_revision().get()),
        ),
        ("frame_index", u64_text(report.frame_index())),
        (
            "processed_messages",
            BoundaryValue::Int(i64::from(report.processed_messages())),
        ),
        (
            "processed_meshes",
            BoundaryValue::Int(i64::from(report.processed_meshes())),
        ),
        (
            "pending_input",
            BoundaryValue::Int(report.pending_input() as i64),
        ),
        (
            "pending_inbound",
            BoundaryValue::Int(report.pending_inbound() as i64),
        ),
        (
            "pending_preparation",
            BoundaryValue::Int(report.pending_preparation() as i64),
        ),
        (
            "terminal",
            report
                .terminal()
                .map_or(BoundaryValue::Null, render_close_reason),
        ),
    ])
}
