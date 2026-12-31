use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::runtime_corpus::{
    CorpusConsumer, FrozenCase, assert_normalized, load_case, load_cases_for_consumer,
};

struct PacketKeyEvidence {
    families: BTreeMap<String, protocol::PacketKey>,
    decode_probes: usize,
}

fn frozen_packet_key(case: &FrozenCase) -> protocol::PacketKey {
    use protocol::{Direction, PacketKey, State};

    let frozen = case
        .packet_key
        .as_ref()
        .unwrap_or_else(|| panic!("case {} has no packet key", case.id));
    let direction = match frozen.direction.as_str() {
        "client-to-server" => Direction::ClientToServer,
        "server-to-client" => Direction::ServerToClient,
        other => panic!("case {} has unknown packet direction {other}", case.id),
    };
    let state = match frozen.state.as_str() {
        "login" => State::Login,
        "play" => State::Play,
        other => panic!("case {} has unknown packet state {other}", case.id),
    };
    PacketKey {
        direction,
        state,
        id: frozen.id,
    }
}

fn packet_key_evidence() -> &'static PacketKeyEvidence {
    static EVIDENCE: OnceLock<PacketKeyEvidence> = OnceLock::new();
    EVIDENCE.get_or_init(|| {
        use protocol::{Direction, ProtocolCodec, decode_client};

        let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
        let mut codec = ProtocolCodec::new().expect("protocol codec context");
        let mut families = BTreeMap::new();
        let mut decode_probes = 0;
        for case in &cases {
            if case.operation != "decode" || case.normalized["kind"] != "ok" {
                continue;
            }
            let frozen = frozen_packet_key(case);
            let decoded = match frozen.direction {
                Direction::ClientToServer => {
                    decode_client(frozen.state, frozen.id, &case.input).map(|packet| packet.key())
                }
                Direction::ServerToClient => codec
                    .decode_server(frozen.state, frozen.id, &case.input)
                    .map(|packet| packet.key()),
            }
            .unwrap_or_else(|error| panic!("case {} typed decode failed: {error:?}", case.id));
            assert_eq!(
                decoded, frozen,
                "case {} typed decoder returned a different packet key",
                case.id
            );
            if let Some(prior) = families.insert(case.family.clone(), frozen) {
                assert_eq!(
                    prior, frozen,
                    "family {} has inconsistent successful decode keys",
                    case.family
                );
            }
            decode_probes += 1;
        }
        assert_eq!(
            families.len(),
            50,
            "successful typed decode did not cover all packet families"
        );
        PacketKeyEvidence {
            families,
            decode_probes,
        }
    })
}

fn assert_family_packet_key(case: &FrozenCase) {
    let expected = packet_key_evidence()
        .families
        .get(&case.family)
        .unwrap_or_else(|| panic!("case {} has no successful decode family key", case.id));
    assert_eq!(
        frozen_packet_key(case),
        *expected,
        "case {} packet key differs from its family",
        case.id
    );
}

const FRAME_ENCODE_WIRE: [u8; 6] = [5, 0x80, 0x01, 1, 2, 3];

const LOGIN_START_FAMILY: &str = "protocol.client.LoginStart";
const LOGIN_SUCCESS_FAMILY: &str = "protocol.server.LoginSuccess";
const LOGIN_REJECT_FAMILY: &str = "protocol.server.LoginReject";
const KEEP_ALIVE_FAMILY: &str = "protocol.server.KeepAlive";
const KEEP_ALIVE_REPLY_FAMILY: &str = "protocol.client.KeepAliveReply";
const DISCONNECT_FAMILY: &str = "protocol.server.Disconnect";
const PLAYER_INPUT_FAMILY: &str = "protocol.client.PlayerInput";
const PLACE_BLOCK_FAMILY: &str = "protocol.client.PlaceBlock";
const REQUEST_CHUNK_RESYNC_FAMILY: &str = "protocol.client.RequestChunkResync";
const SELECT_HOTBAR_FAMILY: &str = "protocol.client.SelectHotbar";
const OPEN_CONTAINER_FAMILY: &str = "protocol.client.OpenContainer";
const TILL_SOIL_FAMILY: &str = "protocol.client.TillSoil";
const BONE_MEAL_FAMILY: &str = "protocol.client.BoneMeal";
const COLLECT_WATER_FAMILY: &str = "protocol.client.CollectWater";
const PLACE_WATER_FAMILY: &str = "protocol.client.PlaceWater";
const MENU_CLICK_FAMILY: &str = "protocol.client.MenuClick";
const CLOSE_CONTAINER_FAMILY: &str = "protocol.client.CloseContainer";
const DROP_SELECTED_ITEM_FAMILY: &str = "protocol.client.DropSelectedItem";
const EQUIP_ARMOR_FAMILY: &str = "protocol.client.EquipArmor";
const CHAT_COMMAND_FAMILY: &str = "protocol.client.ChatCommand";
const CHAT_EVENT_FAMILY: &str = "protocol.server.ChatEvent";
const BLOCK_CHANGES_FAMILY: &str = "protocol.server.BlockChanges";
const FORGET_CHUNKS_FAMILY: &str = "protocol.server.ForgetChunks";
const CHUNK_SNAPSHOT_FAMILY: &str = "protocol.server.ChunkSnapshot";
const PLAYER_STATE_FAMILY: &str = "protocol.server.PlayerState";
const COMMAND_REJECTED_FAMILY: &str = "protocol.server.CommandRejected";
const PLACE_BLOCK_SUCCEEDED_FAMILY: &str = "protocol.server.PlaceBlockSucceeded";
const COMBAT_HIT_FAMILY: &str = "protocol.server.CombatHit";
const INVENTORY_STATE_FAMILY: &str = "protocol.server.InventoryState";
const CRAFTING_STATE_FAMILY: &str = "protocol.server.CraftingState";
const FURNACE_STATE_FAMILY: &str = "protocol.server.FurnaceState";
const CHEST_STATE_FAMILY: &str = "protocol.server.ChestState";
const CONTAINER_CLOSED_FAMILY: &str = "protocol.server.ContainerClosed";
const REMOTE_PLAYER_SPAWN_FAMILY: &str = "protocol.server.RemotePlayerSpawn";
const REMOTE_PLAYER_DESPAWN_FAMILY: &str = "protocol.server.RemotePlayerDespawn";
const REMOTE_PLAYER_STATES_FAMILY: &str = "protocol.server.RemotePlayerStates";
const COMPANION_SPAWN_FAMILY: &str = "protocol.server.CompanionSpawn";
const COMPANION_DESPAWN_FAMILY: &str = "protocol.server.CompanionDespawn";
const COMPANION_STATES_FAMILY: &str = "protocol.server.CompanionStates";
const ITEM_DROP_UPSERTS_FAMILY: &str = "protocol.server.ItemDropUpserts";
const ITEM_DROP_REMOVES_FAMILY: &str = "protocol.server.ItemDropRemoves";
const HOSTILE_SPAWN_FAMILY: &str = "protocol.server.HostileSpawn";
const HOSTILE_STATE_FAMILY: &str = "protocol.server.HostileState";
const HOSTILE_DESPAWN_FAMILY: &str = "protocol.server.HostileDespawn";
const PASSIVE_SPAWN_FAMILY: &str = "protocol.server.PassiveSpawn";
const PASSIVE_STATE_FAMILY: &str = "protocol.server.PassiveState";
const PASSIVE_DESPAWN_FAMILY: &str = "protocol.server.PassiveDespawn";
const PROJECTILE_SPAWN_FAMILY: &str = "protocol.server.ProjectileSpawn";
const PROJECTILE_STATE_FAMILY: &str = "protocol.server.ProjectileState";
const PROJECTILE_DESPAWN_FAMILY: &str = "protocol.server.ProjectileDespawn";
const PACKET_VERSION: &str = "current";
const PACKET_OUTCOME_CATEGORY: &str = "packet";

const NEGOTIATION_CASE_IDS: [&str; 6] = [
    "protocol.client.LoginStart/current/decode-valid",
    "protocol.client.LoginStart/current/encode-valid",
    "protocol.client.LoginStart/current/decode-missing-distance",
    "protocol.client.LoginStart/current/decode-trailing-byte",
    "protocol.client.LoginStart/current/decode-invalid-utf8-name",
    "protocol.client.LoginStart/current/decode-oversized-payload",
];

fn hex_lower(bytes: &[u8]) -> String {
    let mut rendered = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        rendered.push_str(&format!("{byte:02x}"));
    }
    rendered
}

fn payload_bytes(case: &FrozenCase) -> Vec<u8> {
    let text = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("payload")
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no payload", case.id));
    payload_bytes_from_text(case, text)
}

fn dispatch_frame(case: &FrozenCase) -> serde_json::Value {
    assert_eq!(case.family, "protocol.frame", "unexpected corpus family");
    assert!(
        case.arguments.is_null(),
        "framing carries no typed arguments, got {}",
        case.arguments
    );
    match case.operation.as_str() {
        "decode" => match protocol::read_frame(&case.input) {
            Ok((packet_id, payload, used)) => {
                assert_eq!(
                    used,
                    case.input.len(),
                    "frame reader left {} of {} bytes unconsumed",
                    case.input.len() - used,
                    case.input.len()
                );
                serde_json::json!({
                    "category": "frame",
                    "fields": {
                        "packet_id": packet_id,
                        "payload": hex_lower(&payload),
                        "payload_len": payload.len()
                    },
                    "kind": "ok"
                })
            }
            Err(err) => {
                let category = match err {
                    protocol::ProtocolError::NonCanonicalUvarint => "invalid-varint",
                    other => panic!("unclassified framing rejection for {}: {other:?}", case.id),
                };
                serde_json::json!({
                    "category": category,
                    "kind": "error"
                })
            }
        },
        "encode" => {
            let packet_id = case
                .input_json
                .as_ref()
                .expect("encode case carries JSON fields")
                .get("packet_id")
                .and_then(|value| value.as_u64())
                .unwrap_or_else(|| panic!("case {} names no packet_id", case.id));
            let packet_id = u32::try_from(packet_id).expect("packet_id fits u32");
            let payload = payload_bytes(case);
            let wire = protocol::write_frame(packet_id, &payload)
                .unwrap_or_else(|err| panic!("case {} encode failed: {err:?}", case.id));
            let mut hasher = Sha256::new();
            hasher.update(&wire);
            let digest = format!("sha256:{:x}", hasher.finalize());
            serde_json::json!({
                "category": "frame",
                "encoded_payload_digest": digest,
                "fields": {
                    "packet_id": packet_id,
                    "payload": hex_lower(&payload),
                    "payload_len": payload.len()
                },
                "kind": "ok"
            })
        }
        other => panic!("unsupported framing operation for {}: {other}", case.id),
    }
}

fn packet_rejection_category(err: protocol::ProtocolError) -> String {
    let category = match err {
        protocol::ProtocolError::NonCanonicalUvarint | protocol::ProtocolError::InvalidUvarint => {
            "invalid-varint"
        }
        protocol::ProtocolError::Truncated | protocol::ProtocolError::EmptyFrame => "truncated",
        protocol::ProtocolError::TrailingBytes => "trailing",
        protocol::ProtocolError::InvalidEnum | protocol::ProtocolError::UnknownPacket => {
            "invalid-enum"
        }
        protocol::ProtocolError::Integrity => "integrity",
        protocol::ProtocolError::InvalidIdentity => "invalid-identity",
        protocol::ProtocolError::InvalidString
        | protocol::ProtocolError::InvalidRange
        | protocol::ProtocolError::InvalidFloat => "invalid-value",
        protocol::ProtocolError::FrameTooLarge
        | protocol::ProtocolError::Allocation
        | protocol::ProtocolError::OutputTooSmall { .. } => "capacity",
    };
    category.to_owned()
}

fn packet_error(err: protocol::ProtocolError) -> serde_json::Value {
    serde_json::json!({
        "category": packet_rejection_category(err),
        "kind": "error"
    })
}

fn player_id_bytes(case: &FrozenCase) -> [u8; 16] {
    let text = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("player_id")
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no player_id", case.id));
    let bytes = payload_bytes_from_text(case, text);
    bytes
        .try_into()
        .unwrap_or_else(|_| panic!("case {} player_id is not 16 bytes", case.id))
}

fn display_name_field(case: &FrozenCase) -> String {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("display_name")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("case {} names no display_name", case.id))
}

fn view_distance_field(case: &FrozenCase) -> u8 {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("view_distance")
        .and_then(|value| value.as_u64())
        .and_then(|value| u8::try_from(value).ok())
        .unwrap_or_else(|| panic!("case {} names no view_distance", case.id))
}

fn payload_bytes_from_text(case: &FrozenCase, text: &str) -> Vec<u8> {
    assert!(
        text.len().is_multiple_of(2),
        "case {} field is not whole bytes",
        case.id
    );
    let raw = text.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut index = 0;
    while index < raw.len() {
        let high = (raw[index] as char)
            .to_digit(16)
            .unwrap_or_else(|| panic!("case {} field is not hexadecimal", case.id));
        let low = (raw[index + 1] as char)
            .to_digit(16)
            .unwrap_or_else(|| panic!("case {} field is not hexadecimal", case.id));
        bytes.push((high * 16 + low) as u8);
        index += 2;
    }
    bytes
}

fn unsigned_field(case: &FrozenCase, name: &str) -> u64 {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_u64())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id))
}

fn byte_field(case: &FrozenCase, name: &str) -> u8 {
    u8::try_from(unsigned_field(case, name))
        .unwrap_or_else(|_| panic!("case {} field {name} exceeds u8", case.id))
}

fn text_field(case: &FrozenCase, name: &str) -> String {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id))
}

fn float_bits_text(value: f32) -> String {
    format!("{:08x}", value.to_bits())
}

fn float_bits_field(case: &FrozenCase, name: &str) -> f32 {
    let text = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    let bits = u32::from_str_radix(text, 16)
        .unwrap_or_else(|_| panic!("case {} field {name} is not hexadecimal bits", case.id));
    f32::from_bits(bits)
}

fn client_ray_request(case: &FrozenCase) -> (u64, f32, f32) {
    (
        unsigned_field(case, "sequence"),
        float_bits_field(case, "yaw"),
        float_bits_field(case, "pitch"),
    )
}

fn client_ray_fields(sequence: u64, yaw: f32, pitch: f32) -> serde_json::Value {
    serde_json::json!({
        "sequence": sequence.to_string(),
        "yaw": float_bits_text(yaw),
        "pitch": float_bits_text(pitch)
    })
}

fn client_sequence_fields(sequence: u64) -> serde_json::Value {
    serde_json::json!({
        "sequence": sequence.to_string()
    })
}

fn client_container_fields(container: &protocol::ContainerRef) -> serde_json::Value {
    serde_json::json!({
        "dimension": container.dimension,
        "chunk_x": container.chunk_x,
        "chunk_z": container.chunk_z,
        "kind": container.kind,
        "slot": container.slot,
        "generation": container.generation
    })
}

fn client_container_request(case: &FrozenCase) -> protocol::ContainerRef {
    let raw = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("container")
        .and_then(|value| value.as_object())
        .unwrap_or_else(|| panic!("case {} names no container reference", case.id));
    let field = |name: &str| -> i64 {
        raw.get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("case {} reference names no {name}", case.id))
    };
    let byte = |name: &str| -> u8 {
        u8::try_from(field(name))
            .unwrap_or_else(|_| panic!("case {} reference field {name} exceeds u8", case.id))
    };
    let generation = u32::try_from(field("generation"))
        .unwrap_or_else(|_| panic!("case {} reference generation exceeds u32", case.id));
    protocol::ContainerRef {
        dimension: i32::try_from(field("dimension"))
            .unwrap_or_else(|_| panic!("case {} reference dimension exceeds i32", case.id)),
        chunk_x: i32::try_from(field("chunk_x"))
            .unwrap_or_else(|_| panic!("case {} reference chunk_x exceeds i32", case.id)),
        chunk_z: i32::try_from(field("chunk_z"))
            .unwrap_or_else(|_| panic!("case {} reference chunk_z exceeds i32", case.id)),
        kind: byte("kind"),
        slot: byte("slot"),
        generation,
    }
}

fn client_menu_click_fields(record: &protocol::MenuClick) -> serde_json::Value {
    serde_json::json!({
        "sequence": record.sequence.to_string(),
        "target_kind": record.target_kind,
        "container": client_container_fields(&record.container),
        "action": record.action,
        "slot": record.slot,
        "param": record.param
    })
}

fn client_chat_fields(text: &str) -> serde_json::Value {
    serde_json::json!({
        "text": text
    })
}

fn block_change_fields(change: &protocol::BlockChange) -> serde_json::Value {
    serde_json::json!({
        "x": change.x,
        "y": change.y,
        "z": change.z,
        "block": change.block
    })
}

fn chunk_pos_fields(x: i32, z: i32) -> serde_json::Value {
    serde_json::json!({
        "x": x,
        "z": z
    })
}

fn block_changes_fields(changes: &protocol::BlockChanges) -> serde_json::Value {
    let records: Vec<serde_json::Value> = changes.changes.iter().map(block_change_fields).collect();
    serde_json::json!({
        "dimension": changes.dimension.get(),
        "chunk_x": changes.chunk_x,
        "chunk_z": changes.chunk_z,
        "base_revision": changes.base_revision.to_string(),
        "new_revision": changes.new_revision.to_string(),
        "changes": records
    })
}

fn forget_chunks_fields(forget: &protocol::ForgetChunks) -> serde_json::Value {
    let records: Vec<serde_json::Value> = forget
        .chunks
        .iter()
        .map(|(x, z)| chunk_pos_fields(*x, *z))
        .collect();
    serde_json::json!({
        "dimension": forget.dimension.get(),
        "chunks": records
    })
}

fn dimension_field(case: &FrozenCase) -> Result<domain::Dimension, protocol::ProtocolError> {
    match u8::try_from(unsigned_field(case, "dimension"))
        .ok()
        .and_then(|value| domain::Dimension::new(value).ok())
    {
        Some(dimension) => Ok(dimension),
        None => Err(protocol::ProtocolError::InvalidEnum),
    }
}

fn block_change_request(entry: &serde_json::Value, case: &FrozenCase) -> protocol::BlockChange {
    let field = |name: &str| -> i64 {
        entry
            .get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("case {} change names no {name}", case.id))
    };
    protocol::BlockChange {
        x: i32::try_from(field("x"))
            .unwrap_or_else(|_| panic!("case {} change x exceeds i32", case.id)),
        y: i32::try_from(field("y"))
            .unwrap_or_else(|_| panic!("case {} change y exceeds i32", case.id)),
        z: i32::try_from(field("z"))
            .unwrap_or_else(|_| panic!("case {} change z exceeds i32", case.id)),
        block: u16::try_from(field("block"))
            .unwrap_or_else(|_| panic!("case {} change block exceeds u16", case.id)),
    }
}

fn chunk_pos_request(entry: &serde_json::Value, case: &FrozenCase) -> (i32, i32) {
    let field = |name: &str| -> i32 {
        i32::try_from(
            entry
                .get(name)
                .and_then(|value| value.as_i64())
                .unwrap_or_else(|| panic!("case {} chunk names no {name}", case.id)),
        )
        .unwrap_or_else(|_| panic!("case {} chunk {name} exceeds i32", case.id))
    };
    (field("x"), field("z"))
}

fn record_array<'a>(case: &'a FrozenCase, name: &str) -> Vec<&'a serde_json::Value> {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("case {} names no {name} array", case.id))
        .iter()
        .collect()
}

fn signed_axis_field(case: &FrozenCase, name: &str) -> i8 {
    let value = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_i64())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    i8::try_from(value).unwrap_or_else(|_| panic!("case {} field {name} exceeds i8", case.id))
}

fn bool_field(case: &FrozenCase, name: &str) -> bool {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_bool())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id))
}

fn i32_field(case: &FrozenCase, name: &str) -> i32 {
    let value = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_i64())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    i32::try_from(value).unwrap_or_else(|_| panic!("case {} field {name} exceeds i32", case.id))
}

fn player_input_fields(input: &protocol::PlayerInput) -> serde_json::Value {
    serde_json::json!({
        "sequence": input.sequence.to_string(),
        "move_x": input.move_x,
        "move_z": input.move_z,
        "jump": input.jump,
        "yaw": float_bits_text(input.yaw),
        "pitch": float_bits_text(input.pitch),
        "mining": input.mining,
        "eating": input.eating,
        "sprinting": input.sprinting,
        "sneaking": input.sneaking
    })
}

fn payload_digest(payload: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    format!("sha256:{:x}", hasher.finalize())
}

fn encode_ok_outcome(
    encoded: Result<Vec<u8>, protocol::ProtocolError>,
    fields: serde_json::Value,
) -> serde_json::Value {
    match encoded {
        Ok(wire) => serde_json::json!({
            "category": PACKET_OUTCOME_CATEGORY,
            "encoded_payload_digest": payload_digest(&wire),
            "fields": fields,
            "kind": "ok"
        }),
        Err(err) => packet_error(err),
    }
}

fn section_i32_field(entry: &serde_json::Value, name: &str) -> i32 {
    i32::try_from(
        entry
            .get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("section names no {name}")),
    )
    .unwrap_or_else(|_| panic!("section field {name} exceeds i32"))
}

fn section_u16_field(entry: &serde_json::Value, name: &str) -> u16 {
    u16::try_from(
        entry
            .get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("section names no {name}")),
    )
    .unwrap_or_else(|_| panic!("section field {name} exceeds u16"))
}

fn section_palette_field(entry: &serde_json::Value) -> Vec<u16> {
    entry
        .get("palette")
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("paletted section names no palette"))
        .iter()
        .map(|id| {
            u16::try_from(
                id.as_i64()
                    .unwrap_or_else(|| panic!("palette names a non-integer")),
            )
            .unwrap_or_else(|_| panic!("palette entry exceeds u16"))
        })
        .collect()
}

fn section_words_field(entry: &serde_json::Value, case: &FrozenCase) -> Vec<u64> {
    entry
        .get("words")
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("case {} packed section names no words", case.id))
        .iter()
        .map(|word| {
            let text = word
                .as_str()
                .unwrap_or_else(|| panic!("case {} packed word is not text", case.id));
            u64::from_str_radix(text, 16)
                .unwrap_or_else(|_| panic!("case {} names invalid packed word {text}", case.id))
        })
        .collect()
}

fn snapshot_section_fields(section: &protocol::SectionData) -> serde_json::Value {
    let words: Vec<String> = section
        .packed
        .iter()
        .map(|word| format!("{word:016x}"))
        .collect();
    match section.storage {
        protocol::SectionStorage::Single => serde_json::json!({
            "y": section.y,
            "kind": "single",
            "block": section.single
        }),
        protocol::SectionStorage::Indexed => serde_json::json!({
            "y": section.y,
            "kind": if section.bits == 4 { "indexed4" } else { "indexed8" },
            "palette": section.palette,
            "words": words
        }),
        protocol::SectionStorage::Direct => serde_json::json!({
            "y": section.y,
            "kind": "direct",
            "words": words
        }),
    }
}

fn snapshot_biome_fields(biome: &protocol::BiomeSectionData) -> serde_json::Value {
    match biome {
        protocol::BiomeSectionData::Single(id) => serde_json::json!({
            "kind": "single",
            "biome": id
        }),
        protocol::BiomeSectionData::Dense(cells) => serde_json::json!({
            "kind": "dense",
            "cells": cells
        }),
    }
}

fn snapshot_fields(snapshot: &protocol::ChunkSnapshot) -> serde_json::Value {
    let sections: Vec<serde_json::Value> = snapshot
        .sections
        .iter()
        .map(snapshot_section_fields)
        .collect();
    let biomes: Vec<serde_json::Value> =
        snapshot.biomes.iter().map(snapshot_biome_fields).collect();
    serde_json::json!({
        "dimension": snapshot.dimension.get(),
        "chunk_x": snapshot.chunk_x,
        "chunk_z": snapshot.chunk_z,
        "revision": snapshot.revision.to_string(),
        "sections": sections,
        "biomes": biomes
    })
}

fn snapshot_request(case: &FrozenCase) -> Result<protocol::ChunkSnapshot, protocol::ProtocolError> {
    let dimension = dimension_field(case)?;
    let mut sections = Vec::new();
    for entry in record_array(case, "sections") {
        let kind = entry
            .get("kind")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} section names no kind", case.id))
            .to_owned();
        let y = section_i32_field(entry, "y");
        let section = match kind.as_str() {
            "single" => protocol::SectionData::single(y, section_u16_field(entry, "block")),
            "indexed4" => protocol::SectionData::indexed(
                y,
                4,
                section_palette_field(entry),
                section_words_field(entry, case),
            ),
            "indexed8" => protocol::SectionData::indexed(
                y,
                8,
                section_palette_field(entry),
                section_words_field(entry, case),
            ),
            "direct" => protocol::SectionData::direct(y, section_words_field(entry, case)),
            other => panic!("case {} section names unknown kind {other}", case.id),
        };
        sections.push(section);
    }
    let mut biomes = Vec::new();
    for entry in record_array(case, "biomes") {
        let kind = entry
            .get("kind")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} biome names no kind", case.id));
        let biome = match kind {
            "single" => {
                let raw = entry
                    .get("biome")
                    .and_then(|value| value.as_u64())
                    .and_then(|value| u8::try_from(value).ok())
                    .unwrap_or_else(|| panic!("case {} single biome names invalid id", case.id));
                protocol::BiomeSectionData::single(raw)
            }
            "dense" => {
                let cells = entry
                    .get("cells")
                    .and_then(|value| value.as_array())
                    .unwrap_or_else(|| panic!("case {} dense biome names no cells", case.id))
                    .iter()
                    .map(|value| {
                        value
                            .as_u64()
                            .and_then(|raw| u8::try_from(raw).ok())
                            .unwrap_or_else(|| panic!("case {} dense biome cell invalid", case.id))
                    })
                    .collect();
                protocol::BiomeSectionData::dense(cells)
            }
            other => panic!("case {} biome names unknown kind {other}", case.id),
        };
        biomes.push(biome);
    }
    protocol::ChunkSnapshot::new(
        dimension,
        i32_field(case, "chunk_x"),
        i32_field(case, "chunk_z"),
        unsigned_field(case, "revision"),
        sections,
        biomes,
    )
}

fn snapshot_encode_outcome(case: &FrozenCase) -> serde_json::Value {
    let snapshot = match snapshot_request(case) {
        Ok(snapshot) => snapshot,
        Err(err) => return packet_error(err),
    };
    let mut codec = match protocol::ProtocolCodec::new() {
        Ok(codec) => codec,
        Err(err) => return packet_error(err),
    };
    let mut dst = vec![0u8; protocol::MAX_COMPRESSED_SNAPSHOT];
    match codec.encode_snapshot_into(&snapshot, &mut dst) {
        Ok(written) => {
            dst.truncate(written);
            let logical = match protocol::ChunkSnapshot::decode_envelope(&dst)
                .and_then(|envelope| envelope.decompress())
            {
                Ok(logical) => logical,
                Err(err) => return packet_error(err),
            };
            serde_json::json!({
                "category": PACKET_OUTCOME_CATEGORY,
                "encoded_payload_digest": payload_digest(&logical),
                "fields": snapshot_fields(&snapshot),
                "kind": "ok"
            })
        }
        Err(err) => packet_error(err),
    }
}

fn u16_field(case: &FrozenCase, name: &str) -> u16 {
    u16::try_from(unsigned_field(case, name))
        .unwrap_or_else(|_| panic!("case {} field {name} exceeds u16", case.id))
}

fn i8_field(case: &FrozenCase, name: &str) -> i8 {
    let value = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_i64())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    i8::try_from(value).unwrap_or_else(|_| panic!("case {} field {name} exceeds i8", case.id))
}

fn vec3_bits_field(case: &FrozenCase, name: &str) -> [f32; 3] {
    let entries = record_array(case, name);
    if entries.len() != 3 {
        panic!(
            "case {} field {name} carries {} components",
            case.id,
            entries.len()
        );
    }
    let mut vector = [0f32; 3];
    for (slot, entry) in vector.iter_mut().zip(entries) {
        let text = entry
            .as_str()
            .unwrap_or_else(|| panic!("case {} field {name} is not a bit string", case.id));
        let bits = u32::from_str_radix(text, 16)
            .unwrap_or_else(|_| panic!("case {} field {name} is not hexadecimal", case.id));
        *slot = f32::from_bits(bits);
    }
    vector
}

fn triple_i32_field(case: &FrozenCase, name: &str) -> [i32; 3] {
    let object = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_object())
        .unwrap_or_else(|| panic!("case {} names no {name} object", case.id));
    let mut triple = [0i32; 3];
    for (index, axis) in ["x", "y", "z"].iter().enumerate() {
        triple[index] = i32::try_from(
            object
                .get(*axis)
                .and_then(|value| value.as_i64())
                .unwrap_or_else(|| panic!("case {} field {name} names no {axis}", case.id)),
        )
        .unwrap_or_else(|_| panic!("case {} field {name}.{axis} exceeds i32", case.id));
    }
    triple
}

fn player_state_fields(state: &protocol::PlayerState) -> serde_json::Value {
    let vector = |values: &[f32; 3]| -> Vec<String> {
        values.iter().map(|value| float_bits_text(*value)).collect()
    };
    serde_json::json!({
        "server_tick": state.server_tick.to_string(),
        "last_input_sequence": state.last_input_sequence.to_string(),
        "dimension": state.dimension.get(),
        "position": vector(&state.position),
        "velocity": vector(&state.velocity),
        "yaw": float_bits_text(state.yaw),
        "pitch": float_bits_text(state.pitch),
        "on_ground": state.on_ground,
        "ready": state.ready,
        "reset": state.reset,
        "mining_active": state.mining_active,
        "mining_target": {
            "x": state.mining_target.x,
            "y": state.mining_target.y,
            "z": state.mining_target.z
        },
        "mining_progress": float_bits_text(state.mining_progress),
        "mining_harvestable": state.mining_harvestable,
        "health": state.health,
        "oxygen": state.oxygen,
        "hunger": state.hunger,
        "saturation_zero": state.saturation_zero,
        "day_phase_offset": state.day_phase_offset,
        "world_time_ticks": state.world_time_ticks.to_string(),
        "weather_kind": state.weather_kind,
        "season": state.season,
        "season_progress": state.season_progress,
        "temperature": state.temperature,
        "armor_points": state.armor_points,
        "mining_destroy_delay": state.mining_destroy_delay,
        "attack_ticker": state.attack_ticker,
        "freeze_ticks": state.freeze_ticks
    })
}

fn command_rejected_fields(rejected: &protocol::CommandRejected) -> serde_json::Value {
    serde_json::json!({
        "sequence": rejected.sequence.to_string(),
        "reason": rejected.reason
    })
}

fn place_block_succeeded_fields(ack: &protocol::PlaceBlockSucceeded) -> serde_json::Value {
    serde_json::json!({
        "sequence": ack.sequence.to_string()
    })
}

fn combat_hit_fields(hit: &protocol::CombatHit) -> serde_json::Value {
    serde_json::json!({
        "server_tick": hit.server_tick.to_string(),
        "damage": hit.damage,
        "target_kind": hit.target_kind
    })
}

fn inventory_stack_fields(stack: protocol::ItemStack) -> serde_json::Value {
    serde_json::json!({
        "item": stack.item(),
        "count": stack.count(),
        "durability": stack.durability()
    })
}

fn inventory_stack_array(stacks: &[protocol::ItemStack]) -> Vec<serde_json::Value> {
    stacks
        .iter()
        .map(|stack| inventory_stack_fields(stack.clone()))
        .collect()
}

fn inventory_stack_request(entry: &serde_json::Value, case: &FrozenCase) -> protocol::ItemStack {
    let field = |name: &str| -> i64 {
        entry
            .get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("case {} stack names no {name}", case.id))
    };
    protocol::ItemStack::try_new(
        u16::try_from(field("item"))
            .unwrap_or_else(|_| panic!("case {} stack item exceeds u16", case.id)),
        u8::try_from(field("count"))
            .unwrap_or_else(|_| panic!("case {} stack count exceeds u8", case.id)),
        u16::try_from(field("durability"))
            .unwrap_or_else(|_| panic!("case {} stack durability exceeds u16", case.id)),
    )
    .unwrap_or_else(|_| panic!("case {} names an invalid item stack", case.id))
}

fn inventory_stack_array_request(
    case: &FrozenCase,
    name: &str,
    want: usize,
) -> Vec<protocol::ItemStack> {
    let stacks: Vec<protocol::ItemStack> = record_array(case, name)
        .into_iter()
        .map(|entry| inventory_stack_request(entry, case))
        .collect();
    assert_eq!(
        stacks.len(),
        want,
        "case {} field {name} carries {} stacks, want {want}",
        case.id,
        stacks.len()
    );
    stacks
}

fn inventory_container_request(case: &FrozenCase, name: &str) -> protocol::ContainerRef {
    let raw = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_object())
        .unwrap_or_else(|| panic!("case {} names no {name} reference", case.id));
    let field = |key: &str| -> i64 {
        raw.get(key)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("case {} reference names no {key}", case.id))
    };
    let byte = |key: &str| -> u8 {
        u8::try_from(field(key))
            .unwrap_or_else(|_| panic!("case {} reference field {key} exceeds u8", case.id))
    };
    let generation = u32::try_from(field("generation"))
        .unwrap_or_else(|_| panic!("case {} reference generation exceeds u32", case.id));
    protocol::ContainerRef {
        dimension: i32::try_from(field("dimension"))
            .unwrap_or_else(|_| panic!("case {} reference dimension exceeds i32", case.id)),
        chunk_x: i32::try_from(field("chunk_x"))
            .unwrap_or_else(|_| panic!("case {} reference chunk_x exceeds i32", case.id)),
        chunk_z: i32::try_from(field("chunk_z"))
            .unwrap_or_else(|_| panic!("case {} reference chunk_z exceeds i32", case.id)),
        kind: byte("kind"),
        slot: byte("slot"),
        generation,
    }
}

fn inventory_state_fields(state: &protocol::InventoryState) -> serde_json::Value {
    serde_json::json!({
        "selected": state.selected,
        "hotbar": inventory_stack_array(&state.hotbar),
        "backpack": inventory_stack_array(&state.backpack),
        "armor": inventory_stack_array(&state.armor),
        "carried": inventory_stack_fields(state.carried.clone())
    })
}

fn crafting_state_fields(state: &protocol::CraftingState) -> serde_json::Value {
    serde_json::json!({
        "size": state.size,
        "slots": inventory_stack_array(&state.slots),
        "output": inventory_stack_fields(state.output.clone())
    })
}

fn furnace_state_fields(state: &protocol::FurnaceState) -> serde_json::Value {
    serde_json::json!({
        "furnace": client_container_fields(&state.furnace),
        "input": inventory_stack_fields(state.input.clone()),
        "fuel": inventory_stack_fields(state.fuel.clone()),
        "output": inventory_stack_fields(state.output.clone()),
        "progress_ticks": state.progress_ticks,
        "burn_ticks": state.burn_ticks,
        "burn_total": state.burn_total
    })
}

fn chest_state_fields(state: &protocol::ChestState) -> serde_json::Value {
    serde_json::json!({
        "chest": client_container_fields(&state.chest),
        "items": inventory_stack_array(&state.items)
    })
}

fn container_closed_fields(closed: &protocol::ContainerClosed) -> serde_json::Value {
    serde_json::json!({
        "container": client_container_fields(&closed.container)
    })
}

fn remote_player_id_text(player_id: &protocol::PlayerId) -> String {
    hex_lower(&player_id.bytes())
}

fn companion_id_text(companion_id: &protocol::CompanionId) -> String {
    hex_lower(&companion_id.bytes())
}

fn remote_player_spawn_fields(spawn: &protocol::RemotePlayerSpawn) -> serde_json::Value {
    serde_json::json!({
        "player_id": remote_player_id_text(&spawn.player_id),
        "display_name": spawn.display_name,
        "server_tick": spawn.server_tick.to_string(),
        "dimension": spawn.dimension.get(),
        "position": [
            float_bits_text(spawn.position[0]),
            float_bits_text(spawn.position[1]),
            float_bits_text(spawn.position[2])
        ],
        "yaw": float_bits_text(spawn.yaw),
        "pitch": float_bits_text(spawn.pitch)
    })
}

fn remote_player_state_fields(record: &protocol::RemotePlayerState) -> serde_json::Value {
    serde_json::json!({
        "player_id": remote_player_id_text(&record.player_id),
        "dimension": record.dimension.get(),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "pitch": float_bits_text(record.pitch),
        "reset": record.reset
    })
}

fn remote_player_despawn_fields(despawn: &protocol::RemotePlayerDespawn) -> serde_json::Value {
    serde_json::json!({
        "player_id": remote_player_id_text(&despawn.player)
    })
}

fn remote_player_states_fields(states: &protocol::RemotePlayerStates) -> serde_json::Value {
    let players: Vec<serde_json::Value> = states
        .players
        .iter()
        .map(remote_player_state_fields)
        .collect();
    serde_json::json!({
        "server_tick": states.server_tick.to_string(),
        "players": players
    })
}

fn remote_player_id_request(case: &FrozenCase, name: &str) -> protocol::PlayerId {
    let text = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    let bytes: [u8; 16] = payload_bytes_from_text(case, text)
        .try_into()
        .unwrap_or_else(|_| panic!("case {} field {name} is not 16 bytes", case.id));
    protocol::PlayerId::try_from_bytes(bytes)
        .unwrap_or_else(|_| panic!("case {} field {name} is not a player identity", case.id))
}

fn float_bits_array_request(case: &FrozenCase, name: &str) -> [f32; 3] {
    let entries = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_array())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    let mut values = [0f32; 3];
    for (index, slot) in values.iter_mut().enumerate() {
        let text = entries
            .get(index)
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] is not text", case.id));
        let bits = u32::from_str_radix(text, 16)
            .unwrap_or_else(|_| panic!("case {} {name}[{index}] is not hexadecimal bits", case.id));
        *slot = f32::from_bits(bits);
    }
    values
}

fn remote_player_spawn_request(
    case: &FrozenCase,
) -> Result<protocol::RemotePlayerSpawn, protocol::ProtocolError> {
    let player_id = remote_player_id_request(case, "player_id");
    let display_name = display_name_field(case);
    let server_tick = unsigned_field(case, "server_tick");
    let dimension = remote_player_dimension_request(case, "dimension")?;
    let position = float_bits_array_request(case, "position");
    let yaw = float_bits_field(case, "yaw");
    let pitch = float_bits_field(case, "pitch");
    Ok(protocol::RemotePlayerSpawn {
        player_id,
        display_name,
        server_tick,
        dimension,
        position,
        yaw,
        pitch,
    })
}

fn remote_player_despawn_request(
    case: &FrozenCase,
) -> Result<protocol::RemotePlayerDespawn, protocol::ProtocolError> {
    Ok(protocol::RemotePlayerDespawn::new(
        remote_player_id_request(case, "player_id"),
    ))
}

fn remote_player_dimension_request(
    case: &FrozenCase,
    name: &str,
) -> Result<domain::Dimension, protocol::ProtocolError> {
    let dimension = i32_field(case, name);
    let narrowed = u8::try_from(dimension).unwrap_or(u8::MAX);
    domain::Dimension::new(narrowed).map_err(|_| protocol::ProtocolError::InvalidEnum)
}

fn remote_player_state_request(
    case: &FrozenCase,
    name: &str,
    index: usize,
) -> Result<protocol::RemotePlayerState, protocol::ProtocolError> {
    let entries = record_array(case, name);
    let entry = entries
        .get(index)
        .unwrap_or_else(|| panic!("case {} {name}[{index}] is missing", case.id));
    let player_id = {
        let text = entry
            .get("player_id")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no player_id", case.id));
        let bytes: [u8; 16] = payload_bytes_from_text(case, text)
            .try_into()
            .unwrap_or_else(|_| {
                panic!("case {} {name}[{index}] player_id is not 16 bytes", case.id)
            });
        protocol::PlayerId::try_from_bytes(bytes)
            .map_err(|_| protocol::ProtocolError::InvalidIdentity)?
    };
    let dimension = match entry.get("dimension").and_then(|value| value.as_i64()) {
        Some(dimension) => {
            let narrowed = u8::try_from(dimension).unwrap_or(u8::MAX);
            domain::Dimension::new(narrowed).map_err(|_| protocol::ProtocolError::InvalidEnum)?
        }
        None => panic!("case {} {name}[{index}] names no dimension", case.id),
    };
    let position = {
        let values = entry
            .get("position")
            .and_then(|value| value.as_array())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no position", case.id));
        let mut parsed = [0f32; 3];
        for (index, slot) in parsed.iter_mut().enumerate() {
            let text = values
                .get(index)
                .and_then(|value| value.as_str())
                .unwrap_or_else(|| {
                    panic!(
                        "case {} {name}[{index}] position[{index}] is not text",
                        case.id
                    )
                });
            let bits = u32::from_str_radix(text, 16).unwrap_or_else(|_| {
                panic!(
                    "case {} {name}[{index}] position[{index}] is not hexadecimal bits",
                    case.id
                )
            });
            *slot = f32::from_bits(bits);
        }
        parsed
    };
    let angle = |field: &str| -> f32 {
        let text = entry
            .get(field)
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no {field}", case.id));
        let bits = u32::from_str_radix(text, 16).unwrap_or_else(|_| {
            panic!(
                "case {} {name}[{index}] {field} is not hexadecimal bits",
                case.id
            )
        });
        f32::from_bits(bits)
    };
    let reset = entry
        .get("reset")
        .and_then(|value| value.as_bool())
        .unwrap_or_else(|| panic!("case {} {name}[{index}] names no reset", case.id));
    Ok(protocol::RemotePlayerState {
        player_id,
        dimension,
        position,
        yaw: angle("yaw"),
        pitch: angle("pitch"),
        reset,
    })
}

fn remote_player_states_request(
    case: &FrozenCase,
) -> Result<protocol::RemotePlayerStates, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let records = record_array(case, "players");
    let mut players = Vec::with_capacity(records.len());
    for index in 0..records.len() {
        players.push(remote_player_state_request(case, "players", index)?);
    }
    Ok(protocol::RemotePlayerStates {
        server_tick,
        players,
    })
}

fn companion_spawn_fields(spawn: &protocol::CompanionSpawn) -> serde_json::Value {
    serde_json::json!({
        "companion_id": companion_id_text(&spawn.companion_id),
        "name": spawn.name,
        "tick": spawn.tick.to_string(),
        "dimension": spawn.dimension.get(),
        "position": [
            float_bits_text(spawn.position[0]),
            float_bits_text(spawn.position[1]),
            float_bits_text(spawn.position[2])
        ],
        "yaw": float_bits_text(spawn.yaw),
        "pitch": float_bits_text(spawn.pitch)
    })
}

fn companion_state_fields(record: &protocol::CompanionState) -> serde_json::Value {
    serde_json::json!({
        "companion_id": companion_id_text(&record.companion_id),
        "dimension": record.dimension.get(),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "pitch": float_bits_text(record.pitch),
        "reset": record.reset
    })
}

fn companion_despawn_fields(despawn: &protocol::CompanionDespawn) -> serde_json::Value {
    serde_json::json!({
        "companion_id": companion_id_text(&despawn.companion)
    })
}

fn companion_states_fields(states: &protocol::CompanionStates) -> serde_json::Value {
    let records: Vec<serde_json::Value> =
        states.states.iter().map(companion_state_fields).collect();
    serde_json::json!({
        "tick": states.tick.to_string(),
        "states": records
    })
}

fn companion_id_request(case: &FrozenCase, name: &str) -> protocol::CompanionId {
    let text = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
    let bytes: [u8; 16] = payload_bytes_from_text(case, text)
        .try_into()
        .unwrap_or_else(|_| panic!("case {} field {name} is not 16 bytes", case.id));
    protocol::CompanionId::try_from_bytes(bytes)
        .unwrap_or_else(|_| panic!("case {} field {name} is not a companion identity", case.id))
}

fn companion_dimension_request(
    case: &FrozenCase,
    name: &str,
) -> Result<domain::Dimension, protocol::ProtocolError> {
    let dimension = i32_field(case, name);
    let narrowed = u8::try_from(dimension).unwrap_or(u8::MAX);
    domain::Dimension::new(narrowed).map_err(|_| protocol::ProtocolError::InvalidEnum)
}

fn companion_name_field(case: &FrozenCase) -> String {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("name")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("case {} names no name", case.id))
}

fn companion_spawn_request(
    case: &FrozenCase,
) -> Result<protocol::CompanionSpawn, protocol::ProtocolError> {
    let companion_id = companion_id_request(case, "companion_id");
    let name = companion_name_field(case);
    let tick = unsigned_field(case, "tick");
    let dimension = companion_dimension_request(case, "dimension")?;
    let position = float_bits_array_request(case, "position");
    let yaw = float_bits_field(case, "yaw");
    let pitch = float_bits_field(case, "pitch");
    Ok(protocol::CompanionSpawn {
        companion_id,
        name,
        tick,
        dimension,
        position,
        yaw,
        pitch,
    })
}

fn companion_despawn_request(
    case: &FrozenCase,
) -> Result<protocol::CompanionDespawn, protocol::ProtocolError> {
    Ok(protocol::CompanionDespawn::new(companion_id_request(
        case,
        "companion_id",
    )))
}

fn companion_state_request(
    case: &FrozenCase,
    name: &str,
    index: usize,
) -> Result<protocol::CompanionState, protocol::ProtocolError> {
    let entry = record_array(case, name)
        .get(index)
        .copied()
        .unwrap_or_else(|| panic!("case {} {name}[{index}] is missing", case.id));
    let companion_id = {
        let text = entry
            .get("companion_id")
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no companion_id", case.id));
        let bytes: [u8; 16] = payload_bytes_from_text(case, text)
            .try_into()
            .unwrap_or_else(|_| {
                panic!(
                    "case {} {name}[{index}] companion_id is not 16 bytes",
                    case.id
                )
            });
        protocol::CompanionId::try_from_bytes(bytes)
            .map_err(|_| protocol::ProtocolError::InvalidIdentity)?
    };
    let dimension = match entry.get("dimension").and_then(|value| value.as_i64()) {
        Some(dimension) => {
            let narrowed = u8::try_from(dimension).unwrap_or(u8::MAX);
            domain::Dimension::new(narrowed).map_err(|_| protocol::ProtocolError::InvalidEnum)?
        }
        None => panic!("case {} {name}[{index}] names no dimension", case.id),
    };
    let position = {
        let values = entry
            .get("position")
            .and_then(|value| value.as_array())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no position", case.id));
        let mut parsed = [0f32; 3];
        for (slot_index, slot) in parsed.iter_mut().enumerate() {
            let text = values
                .get(slot_index)
                .and_then(|value| value.as_str())
                .unwrap_or_else(|| {
                    panic!(
                        "case {} {name}[{index}] position[{slot_index}] is not text",
                        case.id
                    )
                });
            let bits = u32::from_str_radix(text, 16).unwrap_or_else(|_| {
                panic!(
                    "case {} {name}[{index}] position[{slot_index}] is not hexadecimal bits",
                    case.id
                )
            });
            *slot = f32::from_bits(bits);
        }
        parsed
    };
    let angle = |field: &str| -> f32 {
        let text = entry
            .get(field)
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} {name}[{index}] names no {field}", case.id));
        let bits = u32::from_str_radix(text, 16).unwrap_or_else(|_| {
            panic!(
                "case {} {name}[{index}] {field} is not hexadecimal bits",
                case.id
            )
        });
        f32::from_bits(bits)
    };
    let reset = entry
        .get("reset")
        .and_then(|value| value.as_bool())
        .unwrap_or_else(|| panic!("case {} {name}[{index}] names no reset", case.id));
    Ok(protocol::CompanionState {
        companion_id,
        dimension,
        position,
        yaw: angle("yaw"),
        pitch: angle("pitch"),
        reset,
    })
}

fn companion_states_request(
    case: &FrozenCase,
) -> Result<protocol::CompanionStates, protocol::ProtocolError> {
    let tick = unsigned_field(case, "tick");
    let records = record_array(case, "states");
    let mut states = Vec::with_capacity(records.len());
    for index in 0..records.len() {
        states.push(companion_state_request(case, "states", index)?);
    }
    Ok(protocol::CompanionStates { tick, states })
}

fn drop_id_fields(id: protocol::DropId) -> serde_json::Value {
    serde_json::json!({
        "dimension": id.dimension(),
        "chunk_x": id.chunk().x(),
        "chunk_z": id.chunk().z(),
        "slot": id.slot(),
        "generation": id.generation()
    })
}

fn item_drop_stack_fields(item: u16, count: u8, durability: u16) -> serde_json::Value {
    serde_json::json!({
        "item": item,
        "count": count,
        "durability": durability
    })
}

fn item_drop_fields(drop: &protocol::ItemDrop) -> serde_json::Value {
    serde_json::json!({
        "id": drop_id_fields(drop.id),
        "block_index": drop.block_index,
        "stack": item_drop_stack_fields(drop.item, drop.count, drop.durability)
    })
}

fn item_drop_upserts_fields(upserts: &protocol::ItemDropUpserts) -> serde_json::Value {
    let drops: Vec<serde_json::Value> = upserts.drops.iter().map(item_drop_fields).collect();
    serde_json::json!({
        "server_tick": upserts.server_tick.to_string(),
        "drops": drops
    })
}

fn item_drop_removes_fields(removes: &protocol::ItemDropRemoves) -> serde_json::Value {
    let ids: Vec<serde_json::Value> = removes.ids.iter().map(|id| drop_id_fields(*id)).collect();
    serde_json::json!({
        "server_tick": removes.server_tick.to_string(),
        "ids": ids
    })
}

fn drop_id_request(entry: &serde_json::Value, case: &FrozenCase) -> protocol::DropId {
    let field = |name: &str| -> i64 {
        entry
            .get(name)
            .and_then(|value| value.as_i64())
            .unwrap_or_else(|| panic!("case {} drop identity names no {name}", case.id))
    };
    let i32_field = |name: &str| -> i32 {
        i32::try_from(field(name))
            .unwrap_or_else(|_| panic!("case {} drop identity field {name} exceeds i32", case.id))
    };
    let u32_field = |name: &str| -> u32 {
        u32::try_from(field(name))
            .unwrap_or_else(|_| panic!("case {} drop identity field {name} exceeds u32", case.id))
    };
    protocol::DropId::try_new(
        i32_field("dimension"),
        domain::ChunkPos::new(i32_field("chunk_x"), i32_field("chunk_z")),
        u8::try_from(field("slot"))
            .unwrap_or_else(|_| panic!("case {} drop identity slot exceeds u8", case.id)),
        u32_field("generation"),
    )
    .expect("the reviewed drop identity satisfies the domain rule")
}

fn nested_object_field<'a>(
    entry: &'a serde_json::Value,
    name: &str,
    case: &FrozenCase,
) -> &'a serde_json::Value {
    entry
        .get(name)
        .unwrap_or_else(|| panic!("case {} drop record names no {name}", case.id))
}

fn nested_int_field(entry: &serde_json::Value, name: &str, case: &FrozenCase) -> i64 {
    entry
        .get(name)
        .and_then(|value| value.as_i64())
        .unwrap_or_else(|| panic!("case {} nested object names no {name}", case.id))
}

fn item_drop_record_request(entry: &serde_json::Value, case: &FrozenCase) -> protocol::ItemDrop {
    let id = drop_id_request(nested_object_field(entry, "id", case), case);
    let block_index = u32::try_from(nested_int_field(entry, "block_index", case))
        .unwrap_or_else(|_| panic!("case {} drop record block_index exceeds u32", case.id));
    let stack = nested_object_field(entry, "stack", case);
    protocol::ItemDrop {
        id,
        block_index,
        item: u16::try_from(nested_int_field(stack, "item", case))
            .unwrap_or_else(|_| panic!("case {} drop stack item exceeds u16", case.id)),
        count: u8::try_from(nested_int_field(stack, "count", case))
            .unwrap_or_else(|_| panic!("case {} drop stack count exceeds u8", case.id)),
        durability: u16::try_from(nested_int_field(stack, "durability", case))
            .unwrap_or_else(|_| panic!("case {} drop stack durability exceeds u16", case.id)),
        components: None,
    }
}

fn item_drop_upserts_request(case: &FrozenCase) -> protocol::ItemDropUpserts {
    let server_tick = unsigned_field(case, "server_tick");
    let drops: Vec<protocol::ItemDrop> = record_array(case, "drops")
        .into_iter()
        .map(|entry| item_drop_record_request(entry, case))
        .collect();
    protocol::ItemDropUpserts { server_tick, drops }
}

fn item_drop_removes_request(case: &FrozenCase) -> protocol::ItemDropRemoves {
    let server_tick = unsigned_field(case, "server_tick");
    let ids: Vec<protocol::DropId> = record_array(case, "ids")
        .into_iter()
        .map(|entry| drop_id_request(entry, case))
        .collect();
    protocol::ItemDropRemoves { server_tick, ids }
}

fn hostile_spawn_record_fields(record: &protocol::HostileSpawnRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "dimension": i32::from(record.dimension.get()),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "health": record.health,
        "kind": record.kind
    })
}

fn hostile_spawn_fields(spawn: &protocol::HostileSpawn) -> serde_json::Value {
    let records: Vec<serde_json::Value> = spawn
        .spawns
        .iter()
        .map(hostile_spawn_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": spawn.server_tick.to_string(),
        "spawns": records
    })
}

fn hostile_state_record_fields(record: &protocol::HostileStateRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "velocity": [
            float_bits_text(record.velocity[0]),
            float_bits_text(record.velocity[1]),
            float_bits_text(record.velocity[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "health": record.health,
        "kind": record.kind
    })
}

fn hostile_state_fields(state: &protocol::HostileState) -> serde_json::Value {
    let records: Vec<serde_json::Value> = state
        .states
        .iter()
        .map(hostile_state_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": state.server_tick.to_string(),
        "states": records
    })
}

fn hostile_despawn_fields(despawn: &protocol::HostileDespawn) -> serde_json::Value {
    let ids: Vec<String> = despawn.ids.iter().map(|id| id.get().to_string()).collect();
    serde_json::json!({
        "server_tick": despawn.server_tick.to_string(),
        "ids": ids
    })
}

fn hostile_id_field(value: &serde_json::Value) -> Result<protocol::HostileId, ()> {
    let id = value.as_u64().ok_or(())?;
    protocol::HostileId::try_new(id).map_err(|_| ())
}

fn record_dimension_field(
    value: &serde_json::Value,
) -> Result<domain::Dimension, protocol::ProtocolError> {
    let dimension = value.as_i64().ok_or(protocol::ProtocolError::InvalidEnum)?;
    let narrowed = u8::try_from(dimension).unwrap_or(u8::MAX);
    domain::Dimension::new(narrowed).map_err(|_| protocol::ProtocolError::InvalidEnum)
}

fn record_bits_array(entry: &serde_json::Value, name: &str) -> Result<[f32; 3], ()> {
    let values = entry
        .get(name)
        .and_then(|value| value.as_array())
        .ok_or(())?;
    let mut parsed = [0f32; 3];
    for (index, slot) in parsed.iter_mut().enumerate() {
        let text = values
            .get(index)
            .and_then(|value| value.as_str())
            .ok_or(())?;
        let bits = u32::from_str_radix(text, 16).map_err(|_| ())?;
        *slot = f32::from_bits(bits);
    }
    Ok(parsed)
}

fn record_bits_text(entry: &serde_json::Value, name: &str) -> Result<f32, ()> {
    let text = entry.get(name).and_then(|value| value.as_str()).ok_or(())?;
    let bits = u32::from_str_radix(text, 16).map_err(|_| ())?;
    Ok(f32::from_bits(bits))
}

fn record_byte(entry: &serde_json::Value, name: &str) -> Result<u8, ()> {
    u8::try_from(entry.get(name).and_then(|value| value.as_u64()).ok_or(())?).map_err(|_| ())
}

fn hostile_spawn_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::HostileSpawnRecord, protocol::ProtocolError> {
    let id = hostile_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let dimension = record_dimension_field(
        entry
            .get("dimension")
            .ok_or(protocol::ProtocolError::InvalidEnum)?,
    )?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let yaw = record_bits_text(entry, "yaw").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let health = record_byte(entry, "health").map_err(|_| protocol::ProtocolError::InvalidRange)?;
    let kind = record_byte(entry, "kind").map_err(|_| protocol::ProtocolError::InvalidEnum)?;
    Ok(protocol::HostileSpawnRecord {
        id,
        dimension,
        position,
        yaw,
        health,
        kind,
    })
}

fn hostile_state_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::HostileStateRecord, protocol::ProtocolError> {
    let id = hostile_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let velocity =
        record_bits_array(entry, "velocity").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let yaw = record_bits_text(entry, "yaw").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let health = record_byte(entry, "health").map_err(|_| protocol::ProtocolError::InvalidRange)?;
    let kind = record_byte(entry, "kind").map_err(|_| protocol::ProtocolError::InvalidEnum)?;
    Ok(protocol::HostileStateRecord {
        id,
        position,
        velocity,
        yaw,
        health,
        kind,
    })
}

fn hostile_spawn_request(
    case: &FrozenCase,
) -> Result<protocol::HostileSpawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut spawns = Vec::new();
    for entry in record_array(case, "spawns") {
        spawns.push(hostile_spawn_record_request(entry)?);
    }
    Ok(protocol::HostileSpawn {
        server_tick,
        spawns,
    })
}

fn hostile_state_request(
    case: &FrozenCase,
) -> Result<protocol::HostileState, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut states = Vec::new();
    for entry in record_array(case, "states") {
        states.push(hostile_state_record_request(entry)?);
    }
    Ok(protocol::HostileState {
        server_tick,
        states,
    })
}

fn hostile_despawn_request(
    case: &FrozenCase,
) -> Result<protocol::HostileDespawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut ids = Vec::new();
    for entry in record_array(case, "ids") {
        let id = hostile_id_field(entry).map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
        ids.push(id);
    }
    Ok(protocol::HostileDespawn { server_tick, ids })
}

fn passive_spawn_record_fields(record: &protocol::PassiveSpawnRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "dimension": i32::from(record.dimension.get()),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "health": record.health,
        "kind": record.kind
    })
}

fn passive_spawn_fields(spawn: &protocol::PassiveSpawn) -> serde_json::Value {
    let records: Vec<serde_json::Value> = spawn
        .spawns
        .iter()
        .map(passive_spawn_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": spawn.server_tick.to_string(),
        "spawns": records
    })
}

fn passive_state_record_fields(record: &protocol::PassiveStateRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "velocity": [
            float_bits_text(record.velocity[0]),
            float_bits_text(record.velocity[1]),
            float_bits_text(record.velocity[2])
        ],
        "yaw": float_bits_text(record.yaw),
        "health": record.health
    })
}

fn passive_state_fields(state: &protocol::PassiveState) -> serde_json::Value {
    let records: Vec<serde_json::Value> = state
        .states
        .iter()
        .map(passive_state_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": state.server_tick.to_string(),
        "states": records
    })
}

fn passive_despawn_record_fields(record: &protocol::PassiveDespawnRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "reason": record.reason
    })
}

fn passive_despawn_fields(despawn: &protocol::PassiveDespawn) -> serde_json::Value {
    let records: Vec<serde_json::Value> = despawn
        .despawns
        .iter()
        .map(passive_despawn_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": despawn.server_tick.to_string(),
        "despawns": records
    })
}

fn passive_id_field(value: &serde_json::Value) -> Result<protocol::PassiveId, ()> {
    let id = value.as_u64().ok_or(())?;
    protocol::PassiveId::try_new(id).map_err(|_| ())
}

fn passive_spawn_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::PassiveSpawnRecord, protocol::ProtocolError> {
    let id = passive_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let dimension = record_dimension_field(
        entry
            .get("dimension")
            .ok_or(protocol::ProtocolError::InvalidEnum)?,
    )?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let yaw = record_bits_text(entry, "yaw").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let health = record_byte(entry, "health").map_err(|_| protocol::ProtocolError::InvalidRange)?;
    let kind = record_byte(entry, "kind").map_err(|_| protocol::ProtocolError::InvalidEnum)?;
    Ok(protocol::PassiveSpawnRecord {
        id,
        dimension,
        position,
        yaw,
        health,
        kind,
    })
}

fn passive_state_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::PassiveStateRecord, protocol::ProtocolError> {
    let id = passive_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let velocity =
        record_bits_array(entry, "velocity").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let yaw = record_bits_text(entry, "yaw").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let health = record_byte(entry, "health").map_err(|_| protocol::ProtocolError::InvalidRange)?;
    Ok(protocol::PassiveStateRecord {
        id,
        position,
        velocity,
        yaw,
        health,
    })
}

fn passive_despawn_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::PassiveDespawnRecord, protocol::ProtocolError> {
    let id = passive_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let reason = record_byte(entry, "reason").map_err(|_| protocol::ProtocolError::InvalidEnum)?;
    Ok(protocol::PassiveDespawnRecord { id, reason })
}

fn passive_spawn_request(
    case: &FrozenCase,
) -> Result<protocol::PassiveSpawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut spawns = Vec::new();
    for entry in record_array(case, "spawns") {
        spawns.push(passive_spawn_record_request(entry)?);
    }
    Ok(protocol::PassiveSpawn {
        server_tick,
        spawns,
    })
}

fn passive_state_request(
    case: &FrozenCase,
) -> Result<protocol::PassiveState, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut states = Vec::new();
    for entry in record_array(case, "states") {
        states.push(passive_state_record_request(entry)?);
    }
    Ok(protocol::PassiveState {
        server_tick,
        states,
    })
}

fn passive_despawn_request(
    case: &FrozenCase,
) -> Result<protocol::PassiveDespawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut despawns = Vec::new();
    for entry in record_array(case, "despawns") {
        despawns.push(passive_despawn_record_request(entry)?);
    }
    Ok(protocol::PassiveDespawn {
        server_tick,
        despawns,
    })
}

fn projectile_spawn_record_fields(record: &protocol::ProjectileSpawnRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "kind": record.kind,
        "dimension": i32::from(record.dimension.get()),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ],
        "velocity": [
            float_bits_text(record.velocity[0]),
            float_bits_text(record.velocity[1]),
            float_bits_text(record.velocity[2])
        ]
    })
}

fn projectile_spawn_fields(spawn: &protocol::ProjectileSpawn) -> serde_json::Value {
    let records: Vec<serde_json::Value> = spawn
        .spawns
        .iter()
        .map(projectile_spawn_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": spawn.server_tick.to_string(),
        "spawns": records
    })
}

fn projectile_state_record_fields(record: &protocol::ProjectileStateRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id.get().to_string(),
        "position": [
            float_bits_text(record.position[0]),
            float_bits_text(record.position[1]),
            float_bits_text(record.position[2])
        ]
    })
}

fn projectile_state_fields(state: &protocol::ProjectileState) -> serde_json::Value {
    let records: Vec<serde_json::Value> = state
        .states
        .iter()
        .map(projectile_state_record_fields)
        .collect();
    serde_json::json!({
        "server_tick": state.server_tick.to_string(),
        "states": records
    })
}

fn projectile_despawn_fields(despawn: &protocol::ProjectileDespawn) -> serde_json::Value {
    let ids: Vec<String> = despawn.ids.iter().map(|id| id.get().to_string()).collect();
    serde_json::json!({
        "server_tick": despawn.server_tick.to_string(),
        "ids": ids
    })
}

fn projectile_id_field(value: &serde_json::Value) -> Result<protocol::ProjectileId, ()> {
    let id = value.as_u64().ok_or(())?;
    protocol::ProjectileId::try_new(id).map_err(|_| ())
}

fn projectile_spawn_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::ProjectileSpawnRecord, protocol::ProtocolError> {
    let id = projectile_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let dimension = record_dimension_field(
        entry
            .get("dimension")
            .ok_or(protocol::ProtocolError::InvalidEnum)?,
    )?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let velocity =
        record_bits_array(entry, "velocity").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    let kind = record_byte(entry, "kind").map_err(|_| protocol::ProtocolError::InvalidEnum)?;
    Ok(protocol::ProjectileSpawnRecord {
        id,
        kind,
        dimension,
        position,
        velocity,
    })
}

fn projectile_state_record_request(
    entry: &serde_json::Value,
) -> Result<protocol::ProjectileStateRecord, protocol::ProtocolError> {
    let id = projectile_id_field(
        entry
            .get("id")
            .ok_or(protocol::ProtocolError::InvalidIdentity)?,
    )
    .map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
    let position =
        record_bits_array(entry, "position").map_err(|_| protocol::ProtocolError::InvalidFloat)?;
    Ok(protocol::ProjectileStateRecord { id, position })
}

fn projectile_spawn_request(
    case: &FrozenCase,
) -> Result<protocol::ProjectileSpawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut spawns = Vec::new();
    for entry in record_array(case, "spawns") {
        spawns.push(projectile_spawn_record_request(entry)?);
    }
    Ok(protocol::ProjectileSpawn {
        server_tick,
        spawns,
    })
}

fn projectile_state_request(
    case: &FrozenCase,
) -> Result<protocol::ProjectileState, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut states = Vec::new();
    for entry in record_array(case, "states") {
        states.push(projectile_state_record_request(entry)?);
    }
    Ok(protocol::ProjectileState {
        server_tick,
        states,
    })
}

fn projectile_despawn_request(
    case: &FrozenCase,
) -> Result<protocol::ProjectileDespawn, protocol::ProtocolError> {
    let server_tick = unsigned_field(case, "server_tick");
    let mut ids = Vec::new();
    for entry in record_array(case, "ids") {
        let id =
            projectile_id_field(entry).map_err(|_| protocol::ProtocolError::InvalidIdentity)?;
        ids.push(id);
    }
    Ok(protocol::ProjectileDespawn { server_tick, ids })
}

fn inventory_state_request(
    case: &FrozenCase,
) -> Result<protocol::InventoryState, protocol::ProtocolError> {
    let selected = byte_field(case, "selected");
    let mut hotbar = [protocol::ItemStack::EMPTY; 9];
    let mut requested = inventory_stack_array_request(case, "hotbar", 9).into_iter();
    for slot in &mut hotbar {
        *slot = requested
            .next()
            .expect("the request carries nine hotbar slots");
    }
    let mut backpack = [protocol::ItemStack::EMPTY; 27];
    let mut requested = inventory_stack_array_request(case, "backpack", 27).into_iter();
    for slot in &mut backpack {
        *slot = requested
            .next()
            .expect("the request carries twenty-seven backpack slots");
    }
    let mut armor = [protocol::ItemStack::EMPTY; 4];
    let mut requested = inventory_stack_array_request(case, "armor", 4).into_iter();
    for slot in &mut armor {
        *slot = requested.next().expect("four armor slots");
    }
    let carried = inventory_stack_request(inventory_stack_object_field(case, "carried"), case);
    Ok(protocol::InventoryState {
        selected,
        hotbar,
        backpack,
        armor,
        carried,
    })
}

fn inventory_stack_object_field<'a>(case: &'a FrozenCase, name: &str) -> &'a serde_json::Value {
    case.input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get(name)
        .unwrap_or_else(|| panic!("case {} names no {name} stack", case.id))
}

fn crafting_state_request(
    case: &FrozenCase,
) -> Result<protocol::CraftingState, protocol::ProtocolError> {
    let size = byte_field(case, "size");
    let mut slots = [protocol::ItemStack::EMPTY; 9];
    let mut requested = inventory_stack_array_request(case, "slots", 9).into_iter();
    for slot in &mut slots {
        *slot = requested
            .next()
            .expect("the request carries nine grid slots");
    }
    let output = inventory_stack_request(inventory_stack_object_field(case, "output"), case);
    Ok(protocol::CraftingState {
        size,
        slots,
        output,
    })
}

fn furnace_state_request(
    case: &FrozenCase,
) -> Result<protocol::FurnaceState, protocol::ProtocolError> {
    let stack = |name: &str| -> protocol::ItemStack {
        inventory_stack_request(inventory_stack_object_field(case, name), case)
    };
    Ok(protocol::FurnaceState {
        furnace: inventory_container_request(case, "furnace"),
        input: stack("input"),
        fuel: stack("fuel"),
        output: stack("output"),
        progress_ticks: byte_field(case, "progress_ticks"),
        burn_ticks: u16_field(case, "burn_ticks"),
        burn_total: u16_field(case, "burn_total"),
    })
}

fn chest_state_request(case: &FrozenCase) -> Result<protocol::ChestState, protocol::ProtocolError> {
    let mut items = [protocol::ItemStack::EMPTY; 27];
    let mut requested = inventory_stack_array_request(case, "items", 27).into_iter();
    for slot in &mut items {
        *slot = requested
            .next()
            .expect("the request carries twenty-seven chest slots");
    }
    Ok(protocol::ChestState {
        chest: inventory_container_request(case, "chest"),
        items,
    })
}

fn container_closed_request(
    case: &FrozenCase,
) -> Result<protocol::ContainerClosed, protocol::ProtocolError> {
    Ok(protocol::ContainerClosed {
        container: inventory_container_request(case, "container"),
    })
}

fn player_state_request(
    case: &FrozenCase,
) -> Result<protocol::PlayerState, protocol::ProtocolError> {
    let dimension = dimension_field(case)?;
    let mining_target = triple_i32_field(case, "mining_target");
    protocol::PlayerState::new(
        unsigned_field(case, "server_tick"),
        unsigned_field(case, "last_input_sequence"),
        dimension,
        vec3_bits_field(case, "position"),
        vec3_bits_field(case, "velocity"),
        float_bits_field(case, "yaw"),
        float_bits_field(case, "pitch"),
        bool_field(case, "on_ground"),
        bool_field(case, "ready"),
        bool_field(case, "reset"),
        bool_field(case, "mining_active"),
        protocol::BlockPos {
            x: mining_target[0],
            y: mining_target[1],
            z: mining_target[2],
        },
        float_bits_field(case, "mining_progress"),
        bool_field(case, "mining_harvestable"),
        byte_field(case, "health"),
        u16_field(case, "oxygen"),
        byte_field(case, "hunger"),
        bool_field(case, "saturation_zero"),
        u16_field(case, "day_phase_offset"),
        unsigned_field(case, "world_time_ticks"),
        byte_field(case, "weather_kind"),
        byte_field(case, "season"),
        byte_field(case, "season_progress"),
        i8_field(case, "temperature"),
        byte_field(case, "armor_points"),
        0,
        0,
        0,
        0,
        0,
        byte_field(case, "attack_ticker"),
        byte_field(case, "freeze_ticks"),
    )
}

fn dispatch_packet(case: &FrozenCase) -> serde_json::Value {
    assert_eq!(case.version, PACKET_VERSION, "unexpected packet version");
    assert_family_packet_key(case);
    match case.family.as_str() {
        LOGIN_START_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::LoginStart::decode_inbound(&case.input) {
                Ok(start) => serde_json::json!({
                    "category": "packet",
                    "fields": {
                        "display_name": start.display_name(),
                        "player_id": hex_lower(start.player_id()),
                        "view_distance": start.view_distance()
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let player_id = protocol::PlayerId::try_from_bytes(player_id_bytes(case))
                    .unwrap_or_else(|_| panic!("case {} names an invalid identity", case.id));
                let start = protocol::LoginStart::new(
                    player_id,
                    display_name_field(case),
                    view_distance_field(case),
                )
                .unwrap_or_else(|err| panic!("case {} encode refused: {err:?}", case.id));
                let wire = start.encode().expect("validated login start encodes");
                let mut hasher = Sha256::new();
                hasher.update(&wire);
                serde_json::json!({
                    "category": "packet",
                    "encoded_payload_digest": format!("sha256:{:x}", hasher.finalize()),
                    "fields": {
                        "display_name": start.display_name,
                        "player_id": hex_lower(&start.player_id.bytes()),
                        "view_distance": start.view_distance
                    },
                    "kind": "ok"
                })
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        LOGIN_SUCCESS_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::LoginSuccess::decode(&case.input) {
                Ok(success) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {
                        "player_id": hex_lower(&success.player_id.bytes()),
                        "world_preset": success.world_preset.name(),
                        "world_seed": success.world_seed.to_string()
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let player_id = protocol::PlayerId::try_from_bytes(player_id_bytes(case))
                    .unwrap_or_else(|_| panic!("case {} names an invalid identity", case.id));
                let world_seed = unsigned_field(case, "world_seed");
                let preset_name = case
                    .input_json
                    .as_ref()
                    .and_then(|value| value.get("world_preset"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("default");
                let world_preset = domain::WorldPreset::from_name(preset_name)
                    .unwrap_or_else(|| panic!("case {} names an invalid world preset", case.id));
                let success = protocol::LoginSuccess::new(player_id, world_seed)
                    .with_world_preset(world_preset);
                encode_ok_outcome(
                    success.encode(),
                    serde_json::json!({
                        "player_id": hex_lower(&success.player_id.bytes()),
                        "world_preset": success.world_preset.name(),
                        "world_seed": success.world_seed.to_string()
                    }),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        LOGIN_REJECT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::LoginReject::decode(&case.input) {
                Ok(reject) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {"code": reject.code, "message": reject.message},
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let reject = protocol::LoginReject {
                    code: byte_field(case, "code"),
                    message: text_field(case, "message"),
                };
                encode_ok_outcome(
                    reject.encode(),
                    serde_json::json!({"code": reject.code, "message": reject.message}),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        KEEP_ALIVE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::KeepAlive::decode(&case.input) {
                Ok(keep_alive) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {"token": keep_alive.token.to_string()},
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let keep_alive = protocol::KeepAlive {
                    token: unsigned_field(case, "token"),
                };
                encode_ok_outcome(
                    keep_alive.encode(),
                    serde_json::json!({"token": keep_alive.token.to_string()}),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        KEEP_ALIVE_REPLY_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::KeepAliveReply::decode(&case.input) {
                Ok(reply) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {"token": reply.token.to_string()},
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let reply = protocol::KeepAliveReply {
                    token: unsigned_field(case, "token"),
                };
                encode_ok_outcome(
                    reply.encode(),
                    serde_json::json!({"token": reply.token.to_string()}),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        DISCONNECT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::Disconnect::decode(&case.input) {
                Ok(disconnect) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {"code": disconnect.code, "message": disconnect.message},
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let disconnect = protocol::Disconnect {
                    code: byte_field(case, "code"),
                    message: text_field(case, "message"),
                };
                encode_ok_outcome(
                    disconnect.encode(),
                    serde_json::json!({"code": disconnect.code, "message": disconnect.message}),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PLAYER_INPUT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PlayerInput::decode(&case.input) {
                Ok(input) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {
                        "sequence": input.sequence.to_string(),
                        "move_x": input.move_x,
                        "move_z": input.move_z,
                        "jump": input.jump,
                        "yaw": float_bits_text(input.yaw),
                        "pitch": float_bits_text(input.pitch),
                        "mining": input.mining,
                        "eating": input.eating,
                        "sprinting": input.sprinting,
                        "sneaking": input.sneaking
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let input = protocol::PlayerInput {
                    sequence: unsigned_field(case, "sequence"),
                    move_x: signed_axis_field(case, "move_x"),
                    move_z: signed_axis_field(case, "move_z"),
                    jump: bool_field(case, "jump"),
                    yaw: float_bits_field(case, "yaw"),
                    pitch: float_bits_field(case, "pitch"),
                    mining: bool_field(case, "mining"),
                    eating: bool_field(case, "eating"),
                    sprinting: bool_field(case, "sprinting"),
                    sneaking: bool_field(case, "sneaking"),
                };
                encode_ok_outcome(input.encode(), player_input_fields(&input))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PLACE_BLOCK_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PlaceBlock::decode(&case.input) {
                Ok(place) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {
                        "sequence": place.sequence.to_string(),
                        "yaw": float_bits_text(place.yaw),
                        "pitch": float_bits_text(place.pitch),
                        "slot": place.slot
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let place = protocol::PlaceBlock {
                    sequence: unsigned_field(case, "sequence"),
                    yaw: float_bits_field(case, "yaw"),
                    pitch: float_bits_field(case, "pitch"),
                    slot: byte_field(case, "slot"),
                };
                encode_ok_outcome(
                    place.encode(),
                    serde_json::json!({
                        "sequence": place.sequence.to_string(),
                        "yaw": float_bits_text(place.yaw),
                        "pitch": float_bits_text(place.pitch),
                        "slot": place.slot
                    }),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        REQUEST_CHUNK_RESYNC_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::RequestChunkResync::decode(&case.input) {
                Ok(resync) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {
                        "sequence": resync.sequence.to_string(),
                        "dimension": resync.dimension.get(),
                        "chunk_x": resync.chunk_x,
                        "chunk_z": resync.chunk_z,
                        "have_revision": resync.have_revision.to_string()
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let dimension = match u8::try_from(unsigned_field(case, "dimension"))
                    .ok()
                    .and_then(|value| domain::Dimension::new(value).ok())
                {
                    Some(dimension) => dimension,
                    None => return packet_error(protocol::ProtocolError::InvalidEnum),
                };
                let resync = protocol::RequestChunkResync::new(
                    unsigned_field(case, "sequence"),
                    dimension,
                    i32_field(case, "chunk_x"),
                    i32_field(case, "chunk_z"),
                    unsigned_field(case, "have_revision"),
                );
                encode_ok_outcome(
                    resync.encode(),
                    serde_json::json!({
                        "sequence": resync.sequence.to_string(),
                        "dimension": resync.dimension.get(),
                        "chunk_x": resync.chunk_x,
                        "chunk_z": resync.chunk_z,
                        "have_revision": resync.have_revision.to_string()
                    }),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        SELECT_HOTBAR_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::SelectHotbar::decode(&case.input) {
                Ok(select) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": {
                        "sequence": select.sequence.to_string(),
                        "slot": select.slot
                    },
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let select = protocol::SelectHotbar {
                    sequence: unsigned_field(case, "sequence"),
                    slot: byte_field(case, "slot"),
                };
                encode_ok_outcome(
                    select.encode(),
                    serde_json::json!({
                        "sequence": select.sequence.to_string(),
                        "slot": select.slot
                    }),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        OPEN_CONTAINER_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::OpenContainer::decode(&case.input) {
                Ok(open) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_ray_fields(open.sequence, open.yaw, open.pitch),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let (sequence, yaw, pitch) = client_ray_request(case);
                let open = protocol::OpenContainer {
                    sequence,
                    yaw,
                    pitch,
                };
                encode_ok_outcome(
                    open.encode(),
                    client_ray_fields(open.sequence, open.yaw, open.pitch),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        TILL_SOIL_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::TillSoil::decode(&case.input) {
                Ok(till) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_ray_fields(till.sequence, till.yaw, till.pitch),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let (sequence, yaw, pitch) = client_ray_request(case);
                let till = protocol::TillSoil {
                    sequence,
                    yaw,
                    pitch,
                };
                encode_ok_outcome(
                    till.encode(),
                    client_ray_fields(till.sequence, till.yaw, till.pitch),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        BONE_MEAL_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::BoneMeal::decode(&case.input) {
                Ok(meal) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_ray_fields(meal.sequence, meal.yaw, meal.pitch),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let (sequence, yaw, pitch) = client_ray_request(case);
                let meal = protocol::BoneMeal {
                    sequence,
                    yaw,
                    pitch,
                };
                encode_ok_outcome(
                    meal.encode(),
                    client_ray_fields(meal.sequence, meal.yaw, meal.pitch),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COLLECT_WATER_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CollectWater::decode(&case.input) {
                Ok(collect) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_ray_fields(collect.sequence, collect.yaw, collect.pitch),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let (sequence, yaw, pitch) = client_ray_request(case);
                let collect = protocol::CollectWater {
                    sequence,
                    yaw,
                    pitch,
                };
                encode_ok_outcome(
                    collect.encode(),
                    client_ray_fields(collect.sequence, collect.yaw, collect.pitch),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PLACE_WATER_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PlaceWater::decode(&case.input) {
                Ok(place) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_ray_fields(place.sequence, place.yaw, place.pitch),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let (sequence, yaw, pitch) = client_ray_request(case);
                let place = protocol::PlaceWater {
                    sequence,
                    yaw,
                    pitch,
                };
                encode_ok_outcome(
                    place.encode(),
                    client_ray_fields(place.sequence, place.yaw, place.pitch),
                )
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        MENU_CLICK_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::MenuClick::decode(&case.input) {
                Ok(click) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_menu_click_fields(&click),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let click = protocol::MenuClick {
                    sequence: unsigned_field(case, "sequence"),
                    target_kind: byte_field(case, "target_kind"),
                    container: client_container_request(case),
                    action: byte_field(case, "action"),
                    slot: byte_field(case, "slot"),
                    param: byte_field(case, "param"),
                };
                encode_ok_outcome(click.encode(), client_menu_click_fields(&click))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CLOSE_CONTAINER_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CloseContainer::decode(&case.input) {
                Ok(close) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_sequence_fields(close.sequence),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let close = protocol::CloseContainer {
                    sequence: unsigned_field(case, "sequence"),
                };
                encode_ok_outcome(close.encode(), client_sequence_fields(close.sequence))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        DROP_SELECTED_ITEM_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::DropSelectedItem::decode(&case.input) {
                Ok(drop) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_sequence_fields(drop.sequence),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let drop = protocol::DropSelectedItem {
                    sequence: unsigned_field(case, "sequence"),
                };
                encode_ok_outcome(drop.encode(), client_sequence_fields(drop.sequence))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        EQUIP_ARMOR_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::EquipArmor::decode(&case.input) {
                Ok(equip) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_sequence_fields(equip.sequence),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let equip = protocol::EquipArmor {
                    sequence: unsigned_field(case, "sequence"),
                };
                encode_ok_outcome(equip.encode(), client_sequence_fields(equip.sequence))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CHAT_COMMAND_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ChatCommand::decode(&case.input) {
                Ok(command) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": client_chat_fields(&command.text),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let command = protocol::ChatCommand {
                    text: text_field(case, "text"),
                };
                encode_ok_outcome(command.encode(), client_chat_fields(&command.text))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        BLOCK_CHANGES_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::BlockChanges::decode(&case.input) {
                Ok(changes) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": block_changes_fields(&changes),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let dimension = match dimension_field(case) {
                    Ok(dimension) => dimension,
                    Err(err) => return packet_error(err),
                };
                let changes: Vec<protocol::BlockChange> = record_array(case, "changes")
                    .into_iter()
                    .map(|entry| block_change_request(entry, case))
                    .collect();
                let record = protocol::BlockChanges {
                    dimension,
                    chunk_x: i32_field(case, "chunk_x"),
                    chunk_z: i32_field(case, "chunk_z"),
                    base_revision: unsigned_field(case, "base_revision"),
                    new_revision: unsigned_field(case, "new_revision"),
                    changes,
                };
                encode_ok_outcome(record.encode(), block_changes_fields(&record))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        FORGET_CHUNKS_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ForgetChunks::decode(&case.input) {
                Ok(forget) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": forget_chunks_fields(&forget),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let dimension = match dimension_field(case) {
                    Ok(dimension) => dimension,
                    Err(err) => return packet_error(err),
                };
                let chunks: Vec<(i32, i32)> = record_array(case, "chunks")
                    .into_iter()
                    .map(|entry| chunk_pos_request(entry, case))
                    .collect();
                let record = protocol::ForgetChunks { dimension, chunks };
                encode_ok_outcome(record.encode(), forget_chunks_fields(&record))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CHUNK_SNAPSHOT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ChunkSnapshot::decode(&case.input) {
                Ok(snapshot) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": snapshot_fields(&snapshot),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => snapshot_encode_outcome(case),
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PLAYER_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PlayerState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": player_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => match player_state_request(case) {
                Ok(state) => encode_ok_outcome(state.encode(), player_state_fields(&state)),
                Err(err) => packet_error(err),
            },
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COMMAND_REJECTED_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CommandRejected::decode(&case.input) {
                Ok(rejected) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": command_rejected_fields(&rejected),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let rejected = protocol::CommandRejected {
                    sequence: unsigned_field(case, "sequence"),
                    reason: byte_field(case, "reason"),
                };
                encode_ok_outcome(rejected.encode(), command_rejected_fields(&rejected))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PLACE_BLOCK_SUCCEEDED_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PlaceBlockSucceeded::decode(&case.input) {
                Ok(ack) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": place_block_succeeded_fields(&ack),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let ack = protocol::PlaceBlockSucceeded {
                    sequence: unsigned_field(case, "sequence"),
                };
                encode_ok_outcome(ack.encode(), place_block_succeeded_fields(&ack))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COMBAT_HIT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CombatHit::decode(&case.input) {
                Ok(hit) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": combat_hit_fields(&hit),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let hit = protocol::CombatHit {
                    server_tick: unsigned_field(case, "server_tick"),
                    damage: byte_field(case, "damage"),
                    target_kind: byte_field(case, "target_kind"),
                };
                encode_ok_outcome(hit.encode(), combat_hit_fields(&hit))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        INVENTORY_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::InventoryState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": inventory_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match inventory_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), inventory_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CRAFTING_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CraftingState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": crafting_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match crafting_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), crafting_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        FURNACE_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::FurnaceState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": furnace_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match furnace_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), furnace_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CHEST_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ChestState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": chest_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match chest_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), chest_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CONTAINER_CLOSED_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ContainerClosed::decode(&case.input) {
                Ok(closed) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": container_closed_fields(&closed),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let closed = match container_closed_request(case) {
                    Ok(closed) => closed,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(closed.encode(), container_closed_fields(&closed))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        REMOTE_PLAYER_SPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::RemotePlayerSpawn::decode(&case.input) {
                Ok(spawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": remote_player_spawn_fields(&spawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let spawn = match remote_player_spawn_request(case) {
                    Ok(spawn) => spawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(spawn.encode(), remote_player_spawn_fields(&spawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        REMOTE_PLAYER_DESPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::RemotePlayerDespawn::decode(&case.input) {
                Ok(despawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": remote_player_despawn_fields(&despawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let despawn = match remote_player_despawn_request(case) {
                    Ok(despawn) => despawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(despawn.encode(), remote_player_despawn_fields(&despawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        REMOTE_PLAYER_STATES_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::RemotePlayerStates::decode(&case.input) {
                Ok(states) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": remote_player_states_fields(&states),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let states = match remote_player_states_request(case) {
                    Ok(states) => states,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(states.encode(), remote_player_states_fields(&states))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COMPANION_SPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CompanionSpawn::decode(&case.input) {
                Ok(spawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": companion_spawn_fields(&spawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let spawn = match companion_spawn_request(case) {
                    Ok(spawn) => spawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(spawn.encode(), companion_spawn_fields(&spawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COMPANION_DESPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CompanionDespawn::decode(&case.input) {
                Ok(despawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": companion_despawn_fields(&despawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let despawn = match companion_despawn_request(case) {
                    Ok(despawn) => despawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(despawn.encode(), companion_despawn_fields(&despawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        CHAT_EVENT_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ChatEvent::decode(&case.input) {
                Ok(event) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": chat_event_fields(&event),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let event = match chat_event_request(case) {
                    Ok(event) => event,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(event.encode(), chat_event_fields(&event))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        COMPANION_STATES_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::CompanionStates::decode(&case.input) {
                Ok(states) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": companion_states_fields(&states),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let states = match companion_states_request(case) {
                    Ok(states) => states,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(states.encode(), companion_states_fields(&states))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        ITEM_DROP_UPSERTS_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ItemDropUpserts::decode(&case.input) {
                Ok(upserts) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": item_drop_upserts_fields(&upserts),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let upserts = item_drop_upserts_request(case);
                encode_ok_outcome(upserts.encode(), item_drop_upserts_fields(&upserts))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        ITEM_DROP_REMOVES_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ItemDropRemoves::decode(&case.input) {
                Ok(removes) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": item_drop_removes_fields(&removes),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let removes = item_drop_removes_request(case);
                encode_ok_outcome(removes.encode(), item_drop_removes_fields(&removes))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        HOSTILE_SPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::HostileSpawn::decode(&case.input) {
                Ok(spawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": hostile_spawn_fields(&spawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let spawn = match hostile_spawn_request(case) {
                    Ok(spawn) => spawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(spawn.encode(), hostile_spawn_fields(&spawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        HOSTILE_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::HostileState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": hostile_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match hostile_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), hostile_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        HOSTILE_DESPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::HostileDespawn::decode(&case.input) {
                Ok(despawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": hostile_despawn_fields(&despawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let despawn = match hostile_despawn_request(case) {
                    Ok(despawn) => despawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(despawn.encode(), hostile_despawn_fields(&despawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PASSIVE_SPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PassiveSpawn::decode(&case.input) {
                Ok(spawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": passive_spawn_fields(&spawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let spawn = match passive_spawn_request(case) {
                    Ok(spawn) => spawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(spawn.encode(), passive_spawn_fields(&spawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PASSIVE_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PassiveState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": passive_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match passive_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), passive_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PASSIVE_DESPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::PassiveDespawn::decode(&case.input) {
                Ok(despawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": passive_despawn_fields(&despawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let despawn = match passive_despawn_request(case) {
                    Ok(despawn) => despawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(despawn.encode(), passive_despawn_fields(&despawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PROJECTILE_SPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ProjectileSpawn::decode(&case.input) {
                Ok(spawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": projectile_spawn_fields(&spawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let spawn = match projectile_spawn_request(case) {
                    Ok(spawn) => spawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(spawn.encode(), projectile_spawn_fields(&spawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PROJECTILE_STATE_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ProjectileState::decode(&case.input) {
                Ok(state) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": projectile_state_fields(&state),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let state = match projectile_state_request(case) {
                    Ok(state) => state,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(state.encode(), projectile_state_fields(&state))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        PROJECTILE_DESPAWN_FAMILY => match case.operation.as_str() {
            "decode" => match protocol::ProjectileDespawn::decode(&case.input) {
                Ok(despawn) => serde_json::json!({
                    "category": PACKET_OUTCOME_CATEGORY,
                    "fields": projectile_despawn_fields(&despawn),
                    "kind": "ok"
                }),
                Err(err) => packet_error(err),
            },
            "encode" => {
                let despawn = match projectile_despawn_request(case) {
                    Ok(despawn) => despawn,
                    Err(err) => return packet_error(err),
                };
                encode_ok_outcome(despawn.encode(), projectile_despawn_fields(&despawn))
            }
            other => panic!("unsupported packet operation for {}: {other}", case.id),
        },
        other => panic!("unsupported packet family for {}: {other}", case.id),
    }
}

fn dispatch_case(case: &FrozenCase) -> serde_json::Value {
    match case.family.as_str() {
        "protocol.frame" => dispatch_frame(case),
        LOGIN_START_FAMILY
        | LOGIN_SUCCESS_FAMILY
        | LOGIN_REJECT_FAMILY
        | KEEP_ALIVE_FAMILY
        | KEEP_ALIVE_REPLY_FAMILY
        | DISCONNECT_FAMILY
        | PLAYER_INPUT_FAMILY
        | PLACE_BLOCK_FAMILY
        | REQUEST_CHUNK_RESYNC_FAMILY
        | SELECT_HOTBAR_FAMILY
        | OPEN_CONTAINER_FAMILY
        | TILL_SOIL_FAMILY
        | BONE_MEAL_FAMILY
        | COLLECT_WATER_FAMILY
        | PLACE_WATER_FAMILY
        | MENU_CLICK_FAMILY
        | CLOSE_CONTAINER_FAMILY
        | DROP_SELECTED_ITEM_FAMILY
        | EQUIP_ARMOR_FAMILY
        | CHAT_COMMAND_FAMILY
        | BLOCK_CHANGES_FAMILY
        | FORGET_CHUNKS_FAMILY
        | CHUNK_SNAPSHOT_FAMILY
        | PLAYER_STATE_FAMILY
        | COMMAND_REJECTED_FAMILY
        | PLACE_BLOCK_SUCCEEDED_FAMILY
        | COMBAT_HIT_FAMILY
        | INVENTORY_STATE_FAMILY
        | CRAFTING_STATE_FAMILY
        | FURNACE_STATE_FAMILY
        | CHEST_STATE_FAMILY
        | CONTAINER_CLOSED_FAMILY
        | REMOTE_PLAYER_SPAWN_FAMILY
        | REMOTE_PLAYER_DESPAWN_FAMILY
        | REMOTE_PLAYER_STATES_FAMILY
        | COMPANION_SPAWN_FAMILY
        | COMPANION_DESPAWN_FAMILY
        | COMPANION_STATES_FAMILY
        | ITEM_DROP_UPSERTS_FAMILY
        | ITEM_DROP_REMOVES_FAMILY
        | HOSTILE_SPAWN_FAMILY
        | HOSTILE_STATE_FAMILY
        | HOSTILE_DESPAWN_FAMILY
        | PASSIVE_SPAWN_FAMILY
        | PASSIVE_STATE_FAMILY
        | PASSIVE_DESPAWN_FAMILY
        | PROJECTILE_SPAWN_FAMILY
        | PROJECTILE_STATE_FAMILY
        | PROJECTILE_DESPAWN_FAMILY => dispatch_packet(case),
        CHAT_EVENT_FAMILY => dispatch_packet(case),
        other => panic!("unregistered protocol family for {}: {other}", case.id),
    }
}

fn execute_selection(consumer: CorpusConsumer, cases: &[FrozenCase]) {
    for case in cases {
        assert_eq!(case.consumer, consumer, "case carries the wrong consumer");
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_case(case));
    }
}

#[test]
fn protocol_corpus_executes_every_frame_case() {
    let cases = load_cases_for_consumer(CorpusConsumer::Frame);
    assert!(
        !cases.is_empty(),
        "the framing consumer selection executed zero cases"
    );
    execute_selection(CorpusConsumer::Frame, &cases);
}

#[test]
fn protocol_corpus_packet_consumer_selection_is_executable() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    execute_selection(CorpusConsumer::Protocol, &cases);
}

#[test]
fn protocol_corpus_rejects_mutated_packet_keys_without_payload_changes() {
    let case = load_case("protocol.client.PlayerInput/current/decode-valid");
    execute_selection(CorpusConsumer::Protocol, std::slice::from_ref(&case));

    for (part, value) in [
        ("direction", "server-to-client"),
        ("state", "login"),
        ("id", "1"),
    ] {
        let mut mutated = case.clone();
        let key = mutated
            .packet_key
            .as_mut()
            .expect("PlayerInput has a frozen packet key");
        match part {
            "direction" => key.direction = value.to_string(),
            "state" => key.state = value.to_string(),
            "id" => key.id = value.parse().expect("literal packet id"),
            _ => unreachable!(),
        }
        assert_eq!(mutated.input, case.input, "{part} mutation changed payload");
        assert_eq!(
            mutated.normalized, case.normalized,
            "{part} mutation changed expected fields"
        );
        let result = std::panic::catch_unwind(|| {
            execute_selection(CorpusConsumer::Protocol, std::slice::from_ref(&mutated));
        });
        assert!(
            result.is_err(),
            "{part} mutation did not fail Rust corpus verification"
        );
    }
}

#[test]
fn protocol_corpus_packet_negotiation_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let negotiation: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| case.family == LOGIN_START_FAMILY)
        .collect();
    let executed: Vec<&str> = negotiation.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = NEGOTIATION_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the negotiation selection does not carry the reviewed case set"
    );
    assert!(
        !negotiation.is_empty(),
        "the negotiation selection executed zero cases"
    );
    for case in negotiation {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CONTROL_CASE_IDS: [&str; 27] = [
    "protocol.client.KeepAliveReply/current/decode-valid",
    "protocol.client.KeepAliveReply/current/decode-zero-token",
    "protocol.client.KeepAliveReply/current/encode-valid",
    "protocol.client.KeepAliveReply/current/encode-zero-token",
    "protocol.server.Disconnect/current/decode-code-one-empty-message",
    "protocol.server.Disconnect/current/decode-code-six",
    "protocol.server.Disconnect/current/decode-code-zero",
    "protocol.server.Disconnect/current/decode-declared-length-above-bound",
    "protocol.server.Disconnect/current/decode-message-length-exceeds-payload",
    "protocol.server.Disconnect/current/decode-trailing-byte",
    "protocol.server.Disconnect/current/encode-code-five-maximum-message",
    "protocol.server.Disconnect/current/encode-message-above-bound",
    "protocol.server.KeepAlive/current/decode-valid",
    "protocol.server.KeepAlive/current/decode-zero-token",
    "protocol.server.KeepAlive/current/encode-valid",
    "protocol.server.LoginReject/current/decode-code-eight",
    "protocol.server.LoginReject/current/decode-code-one-empty-message",
    "protocol.server.LoginReject/current/decode-code-zero",
    "protocol.server.LoginReject/current/decode-declared-length-above-bound",
    "protocol.server.LoginReject/current/decode-message-length-exceeds-payload",
    "protocol.server.LoginReject/current/encode-code-seven-maximum-message",
    "protocol.server.LoginReject/current/encode-message-above-bound",
    "protocol.server.LoginSuccess/current/decode-invalid-uuid",
    "protocol.server.LoginSuccess/current/decode-trailing-byte",
    "protocol.server.LoginSuccess/current/decode-unknown-preset",
    "protocol.server.LoginSuccess/current/decode-zero-seed",
    "protocol.server.LoginSuccess/current/encode-zero-seed",
];

fn is_control_family(family: &str) -> bool {
    matches!(
        family,
        LOGIN_SUCCESS_FAMILY
            | LOGIN_REJECT_FAMILY
            | KEEP_ALIVE_FAMILY
            | KEEP_ALIVE_REPLY_FAMILY
            | DISCONNECT_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_control_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let control: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_control_family(&case.family))
        .collect();
    let executed: Vec<&str> = control.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = CONTROL_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the control selection does not carry the reviewed case set"
    );
    for case in control {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CLIENT_CONTROL_CASE_IDS: [&str; 19] = [
    "protocol.client.PlaceBlock/current/decode-infinite-pitch",
    "protocol.client.PlaceBlock/current/decode-slot-nine",
    "protocol.client.PlaceBlock/current/decode-valid",
    "protocol.client.PlaceBlock/current/encode-slot-nine",
    "protocol.client.PlaceBlock/current/encode-valid",
    "protocol.client.PlayerInput/current/decode-bool-two",
    "protocol.client.PlayerInput/current/decode-nan-yaw",
    "protocol.client.PlayerInput/current/decode-trailing-byte",
    "protocol.client.PlayerInput/current/decode-valid",
    "protocol.client.PlayerInput/current/encode-nan-yaw",
    "protocol.client.PlayerInput/current/encode-valid",
    "protocol.client.RequestChunkResync/current/decode-dimension-two",
    "protocol.client.RequestChunkResync/current/decode-valid",
    "protocol.client.RequestChunkResync/current/encode-dimension-two",
    "protocol.client.RequestChunkResync/current/encode-valid",
    "protocol.client.SelectHotbar/current/decode-slot-nine",
    "protocol.client.SelectHotbar/current/decode-valid",
    "protocol.client.SelectHotbar/current/encode-slot-nine",
    "protocol.client.SelectHotbar/current/encode-valid",
];

fn is_client_control_family(family: &str) -> bool {
    matches!(
        family,
        PLAYER_INPUT_FAMILY
            | PLACE_BLOCK_FAMILY
            | REQUEST_CHUNK_RESYNC_FAMILY
            | SELECT_HOTBAR_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_client_control_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let client_control: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_client_control_family(&case.family))
        .collect();
    let executed: Vec<&str> = client_control.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = CLIENT_CONTROL_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the client control selection does not carry the reviewed case set"
    );
    assert!(
        !client_control.is_empty(),
        "the client control selection executed zero cases"
    );
    for case in client_control {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CLIENT_RAYS_CASE_IDS: [&str; 25] = [
    "protocol.client.BoneMeal/current/decode-infinite-pitch",
    "protocol.client.BoneMeal/current/decode-nan-yaw",
    "protocol.client.BoneMeal/current/decode-valid",
    "protocol.client.BoneMeal/current/encode-nan-yaw",
    "protocol.client.BoneMeal/current/encode-valid",
    "protocol.client.CollectWater/current/decode-infinite-pitch",
    "protocol.client.CollectWater/current/decode-nan-yaw",
    "protocol.client.CollectWater/current/decode-valid",
    "protocol.client.CollectWater/current/encode-nan-yaw",
    "protocol.client.CollectWater/current/encode-valid",
    "protocol.client.OpenContainer/current/decode-infinite-pitch",
    "protocol.client.OpenContainer/current/decode-nan-yaw",
    "protocol.client.OpenContainer/current/decode-valid",
    "protocol.client.OpenContainer/current/encode-nan-yaw",
    "protocol.client.OpenContainer/current/encode-valid",
    "protocol.client.PlaceWater/current/decode-infinite-pitch",
    "protocol.client.PlaceWater/current/decode-nan-yaw",
    "protocol.client.PlaceWater/current/decode-valid",
    "protocol.client.PlaceWater/current/encode-nan-yaw",
    "protocol.client.PlaceWater/current/encode-valid",
    "protocol.client.TillSoil/current/decode-infinite-pitch",
    "protocol.client.TillSoil/current/decode-nan-yaw",
    "protocol.client.TillSoil/current/decode-valid",
    "protocol.client.TillSoil/current/encode-nan-yaw",
    "protocol.client.TillSoil/current/encode-valid",
];

fn is_client_rays_family(family: &str) -> bool {
    matches!(
        family,
        OPEN_CONTAINER_FAMILY
            | TILL_SOIL_FAMILY
            | BONE_MEAL_FAMILY
            | COLLECT_WATER_FAMILY
            | PLACE_WATER_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_client_rays_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let client_rays: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_client_rays_family(&case.family))
        .collect();
    let executed: Vec<&str> = client_rays.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = CLIENT_RAYS_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the client ray selection does not carry the reviewed case set"
    );
    assert!(
        !client_rays.is_empty(),
        "the client ray selection executed zero cases"
    );
    for case in client_rays {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CLIENT_INVENTORY_CASE_IDS: [&str; 18] = [
    "protocol.client.CloseContainer/current/decode-trailing-byte",
    "protocol.client.CloseContainer/current/decode-truncated-byte",
    "protocol.client.CloseContainer/current/decode-valid",
    "protocol.client.CloseContainer/current/encode-valid",
    "protocol.client.DropSelectedItem/current/decode-trailing-byte",
    "protocol.client.DropSelectedItem/current/decode-truncated-byte",
    "protocol.client.DropSelectedItem/current/decode-valid",
    "protocol.client.DropSelectedItem/current/encode-valid",
    "protocol.client.EquipArmor/current/decode-trailing-byte",
    "protocol.client.EquipArmor/current/decode-truncated-byte",
    "protocol.client.EquipArmor/current/decode-valid",
    "protocol.client.EquipArmor/current/encode-valid",
    "protocol.client.MenuClick/current/decode-invalid-action",
    "protocol.client.MenuClick/current/decode-invalid-slot",
    "protocol.client.MenuClick/current/decode-invalid-target",
    "protocol.client.MenuClick/current/decode-trailing-byte",
    "protocol.client.MenuClick/current/decode-valid",
    "protocol.client.MenuClick/current/encode-valid",
];

fn is_client_inventory_family(family: &str) -> bool {
    matches!(
        family,
        MENU_CLICK_FAMILY | CLOSE_CONTAINER_FAMILY | DROP_SELECTED_ITEM_FAMILY | EQUIP_ARMOR_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_client_inventory_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let client_inventory: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_client_inventory_family(&case.family))
        .collect();
    let executed: Vec<&str> = client_inventory
        .iter()
        .map(|case| case.id.as_str())
        .collect();
    let mut expected: Vec<&str> = CLIENT_INVENTORY_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the client inventory selection does not carry the reviewed case set"
    );
    assert!(
        !client_inventory.is_empty(),
        "the client inventory selection executed zero cases"
    );
    for case in client_inventory {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CLIENT_CHAT_CASE_IDS: [&str; 13] = [
    "protocol.client.ChatCommand/current/decode-control-text",
    "protocol.client.ChatCommand/current/decode-empty-text",
    "protocol.client.ChatCommand/current/decode-invalid-utf8",
    "protocol.client.ChatCommand/current/decode-max-text",
    "protocol.client.ChatCommand/current/decode-noncanonical-length",
    "protocol.client.ChatCommand/current/decode-payload-above-wire-ceiling",
    "protocol.client.ChatCommand/current/decode-trailing-byte",
    "protocol.client.ChatCommand/current/decode-truncated",
    "protocol.client.ChatCommand/current/decode-untrimmed-leading-nbsp",
    "protocol.client.ChatCommand/current/decode-valid",
    "protocol.client.ChatCommand/current/encode-empty-text",
    "protocol.client.ChatCommand/current/encode-text-above-bound",
    "protocol.client.ChatCommand/current/encode-valid",
];

fn is_client_chat_family(family: &str) -> bool {
    family == CHAT_COMMAND_FAMILY
}
#[test]
fn protocol_corpus_packet_client_chat_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let client_chat: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_client_chat_family(&case.family))
        .collect();
    let executed: Vec<&str> = client_chat.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = CLIENT_CHAT_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the client chat selection does not carry the reviewed case set"
    );
    assert!(
        !client_chat.is_empty(),
        "the client chat selection executed zero cases"
    );
    for case in client_chat {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const WORLD_DELTA_CASE_IDS: [&str; 22] = [
    "protocol.server.BlockChanges/current/decode-base-zero",
    "protocol.server.BlockChanges/current/decode-count-above-max",
    "protocol.server.BlockChanges/current/decode-empty-barrier",
    "protocol.server.BlockChanges/current/decode-revision-gap",
    "protocol.server.BlockChanges/current/decode-trailing-byte",
    "protocol.server.BlockChanges/current/decode-truncated",
    "protocol.server.BlockChanges/current/decode-unregistered-block",
    "protocol.server.BlockChanges/current/decode-unsorted-index",
    "protocol.server.BlockChanges/current/decode-valid",
    "protocol.server.BlockChanges/current/decode-wrong-chunk",
    "protocol.server.BlockChanges/current/decode-y-above-world",
    "protocol.server.BlockChanges/current/encode-empty-barrier",
    "protocol.server.BlockChanges/current/encode-valid",
    "protocol.server.BlockChanges/current/encode-y-above-world",
    "protocol.server.ForgetChunks/current/decode-dimension-two",
    "protocol.server.ForgetChunks/current/decode-duplicate-chunk",
    "protocol.server.ForgetChunks/current/decode-trailing-byte",
    "protocol.server.ForgetChunks/current/decode-truncated",
    "protocol.server.ForgetChunks/current/decode-valid",
    "protocol.server.ForgetChunks/current/decode-zero-count",
    "protocol.server.ForgetChunks/current/encode-duplicate-chunk",
    "protocol.server.ForgetChunks/current/encode-valid",
];

fn is_world_delta_family(family: &str) -> bool {
    family == BLOCK_CHANGES_FAMILY || family == FORGET_CHUNKS_FAMILY
}
#[test]
fn protocol_corpus_packet_world_delta_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let world_delta: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_world_delta_family(&case.family))
        .collect();
    let executed: Vec<&str> = world_delta.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = WORLD_DELTA_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the world delta selection does not carry the reviewed case set"
    );
    assert!(
        !world_delta.is_empty(),
        "the world delta selection executed zero cases"
    );
    for case in world_delta {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

#[test]
fn protocol_corpus_frame_encode_matches_the_reviewed_wire() {
    let case = load_case("protocol.frame/current/encode-id-128");
    assert_eq!(case.family, "protocol.frame");
    assert_eq!(case.operation, "encode");

    let packet_id = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("packet_id")
        .and_then(|value| value.as_u64())
        .expect("encode case names a packet_id");
    assert_eq!(packet_id, 128, "encode case names packet id {packet_id}");
    let payload = payload_bytes(&case);
    assert_eq!(
        payload,
        vec![1, 2, 3],
        "encode case names payload {payload:?}"
    );

    let wire = protocol::write_frame(u32::try_from(packet_id).expect("id fits u32"), &payload)
        .expect("frame encode");
    assert_eq!(
        wire, FRAME_ENCODE_WIRE,
        "encoded frame is {wire:?}, want {FRAME_ENCODE_WIRE:?}"
    );

    let (decoded_id, decoded_payload, used) =
        protocol::read_frame(&wire).expect("read back the encoded frame");
    assert_eq!(decoded_id, u32::try_from(packet_id).expect("id fits u32"));
    assert_eq!(decoded_payload, payload);
    assert_eq!(used, wire.len(), "frame reader left bytes unconsumed");

    let normalized = dispatch_frame(&case);
    assert_normalized(&case, normalized.clone());

    let mut mutated_id = normalized.clone();
    mutated_id["fields"]["packet_id"] = serde_json::json!(127);
    assert_ne!(case.normalized, mutated_id);

    let mut mutated_digest = normalized;
    mutated_digest["encoded_payload_digest"] = serde_json::json!("sha256:0");
    assert_ne!(case.normalized, mutated_digest);
}

const SNAPSHOT_CASE_IDS: [&str; 13] = [
    "protocol.server.ChunkSnapshot/current/decode-checksum-failure",
    "protocol.server.ChunkSnapshot/current/decode-compressed-length-above-cap",
    "protocol.server.ChunkSnapshot/current/decode-decoded-length-above-cap",
    "protocol.server.ChunkSnapshot/current/decode-fixture",
    "protocol.server.ChunkSnapshot/current/decode-truncated-zstd-frame",
    "protocol.server.ChunkSnapshot/current/decode-valid-mixed",
    "protocol.server.ChunkSnapshot/current/encode-23-sections",
    "protocol.server.ChunkSnapshot/current/encode-direct-high-bits",
    "protocol.server.ChunkSnapshot/current/encode-palette-index-out-of-range",
    "protocol.server.ChunkSnapshot/current/encode-revision-zero",
    "protocol.server.ChunkSnapshot/current/encode-valid-all-single",
    "protocol.server.ChunkSnapshot/current/encode-valid-mixed",
    "protocol.server.ChunkSnapshot/current/encode-y-order-swap",
];

fn is_chunk_snapshot_family(family: &str) -> bool {
    family == CHUNK_SNAPSHOT_FAMILY
}

#[test]
fn protocol_corpus_packet_chunk_snapshot_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let snapshot: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_chunk_snapshot_family(&case.family))
        .collect();
    let executed: Vec<&str> = snapshot.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = SNAPSHOT_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the chunk snapshot selection does not carry the reviewed case set"
    );
    assert!(
        !snapshot.is_empty(),
        "the chunk snapshot selection executed zero cases"
    );
    for case in snapshot {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const PLAYER_OUTCOMES_CASE_IDS: [&str; 32] = [
    "protocol.server.PlayerState/current/decode-valid",
    "protocol.server.PlayerState/current/encode-valid",
    "protocol.server.PlayerState/current/decode-active-mining",
    "protocol.server.PlayerState/current/decode-mining-combination-invalid",
    "protocol.server.PlayerState/current/decode-nan-position",
    "protocol.server.PlayerState/current/decode-health-above",
    "protocol.server.PlayerState/current/encode-health-above",
    "protocol.server.PlayerState/current/decode-oxygen-above",
    "protocol.server.PlayerState/current/decode-hunger-above",
    "protocol.server.PlayerState/current/decode-day-offset-above",
    "protocol.server.PlayerState/current/decode-weather-three",
    "protocol.server.PlayerState/current/decode-season-four",
    "protocol.server.PlayerState/current/decode-armor-above",
    "protocol.server.PlayerState/current/decode-trailing-byte",
    "protocol.server.CommandRejected/current/decode-valid",
    "protocol.server.CommandRejected/current/encode-valid",
    "protocol.server.CommandRejected/current/decode-reason-fifteen",
    "protocol.server.CommandRejected/current/decode-reason-zero",
    "protocol.server.CommandRejected/current/encode-reason-zero",
    "protocol.server.CommandRejected/current/decode-reason-sixteen",
    "protocol.server.PlaceBlockSucceeded/current/decode-valid",
    "protocol.server.PlaceBlockSucceeded/current/encode-valid",
    "protocol.server.PlaceBlockSucceeded/current/decode-truncated",
    "protocol.server.PlaceBlockSucceeded/current/decode-trailing-byte",
    "protocol.server.CombatHit/current/decode-valid",
    "protocol.server.CombatHit/current/encode-valid",
    "protocol.server.CombatHit/current/decode-kind-three",
    "protocol.server.CombatHit/current/decode-tick-zero",
    "protocol.server.CombatHit/current/decode-damage-zero",
    "protocol.server.CombatHit/current/decode-damage-above",
    "protocol.server.CombatHit/current/decode-kind-zero",
    "protocol.server.CombatHit/current/decode-kind-four",
];

fn is_player_outcomes_family(family: &str) -> bool {
    family == PLAYER_STATE_FAMILY
        || family == COMMAND_REJECTED_FAMILY
        || family == PLACE_BLOCK_SUCCEEDED_FAMILY
        || family == COMBAT_HIT_FAMILY
}

#[test]
fn protocol_corpus_packet_player_outcomes_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let outcomes: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_player_outcomes_family(&case.family))
        .collect();
    let executed: Vec<&str> = outcomes.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = PLAYER_OUTCOMES_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the player and private outcome selection does not carry the reviewed case set"
    );
    assert!(
        !outcomes.is_empty(),
        "the player and private outcome selection executed zero cases"
    );
    for case in outcomes {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const INVENTORY_PUBLICATION_CASE_IDS: [&str; 37] = [
    "protocol.server.InventoryState/current/decode-valid",
    "protocol.server.InventoryState/current/encode-valid",
    "protocol.server.InventoryState/current/decode-selected-nine",
    "protocol.server.InventoryState/current/encode-selected-nine",
    "protocol.server.InventoryState/current/decode-tool-at-durability-zero",
    "protocol.server.InventoryState/current/decode-trailing-byte",
    "protocol.server.InventoryState/current/decode-truncated",
    "protocol.server.CraftingState/current/decode-valid",
    "protocol.server.CraftingState/current/encode-valid",
    "protocol.server.CraftingState/current/decode-size-three",
    "protocol.server.CraftingState/current/decode-size-zero",
    "protocol.server.CraftingState/current/decode-size-four",
    "protocol.server.CraftingState/current/decode-personal-residue-slot-four",
    "protocol.server.CraftingState/current/encode-personal-residue-slot-four",
    "protocol.server.CraftingState/current/decode-trailing-byte",
    "protocol.server.FurnaceState/current/decode-valid",
    "protocol.server.FurnaceState/current/encode-valid",
    "protocol.server.FurnaceState/current/decode-progress-at-limit",
    "protocol.server.FurnaceState/current/decode-burn-above",
    "protocol.server.FurnaceState/current/decode-wrong-kind",
    "protocol.server.FurnaceState/current/decode-zero-generation",
    "protocol.server.FurnaceState/current/decode-invalid-fuel",
    "protocol.server.FurnaceState/current/decode-invalid-output",
    "protocol.server.FurnaceState/current/encode-invalid-fuel",
    "protocol.server.FurnaceState/current/decode-trailing-byte",
    "protocol.server.ChestState/current/decode-valid",
    "protocol.server.ChestState/current/encode-valid",
    "protocol.server.ChestState/current/decode-wrong-kind",
    "protocol.server.ChestState/current/decode-ref-slot-above",
    "protocol.server.ChestState/current/decode-invalid-stack",
    "protocol.server.ChestState/current/decode-truncated",
    "protocol.server.ChestState/current/decode-trailing-byte",
    "protocol.server.ContainerClosed/current/decode-valid",
    "protocol.server.ContainerClosed/current/encode-valid",
    "protocol.server.ContainerClosed/current/decode-exact-none",
    "protocol.server.ContainerClosed/current/decode-foreign-dimension",
    "protocol.server.ContainerClosed/current/decode-kind-two",
];

fn is_inventory_publication_family(family: &str) -> bool {
    matches!(
        family,
        INVENTORY_STATE_FAMILY
            | CRAFTING_STATE_FAMILY
            | FURNACE_STATE_FAMILY
            | CHEST_STATE_FAMILY
            | CONTAINER_CLOSED_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_inventory_publication_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let publications: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_inventory_publication_family(&case.family))
        .collect();
    let executed: Vec<&str> = publications.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = INVENTORY_PUBLICATION_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the inventory and container publication selection does not carry the reviewed case set"
    );
    assert!(
        !publications.is_empty(),
        "the inventory and container publication selection executed zero cases"
    );
    for case in publications {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const REMOTE_PLAYERS_CASE_IDS: [&str; 20] = [
    "protocol.server.RemotePlayerSpawn/current/decode-valid",
    "protocol.server.RemotePlayerSpawn/current/encode-valid",
    "protocol.server.RemotePlayerSpawn/current/decode-padded-name",
    "protocol.server.RemotePlayerSpawn/current/encode-padded-name",
    "protocol.server.RemotePlayerSpawn/current/decode-nan-pitch",
    "protocol.server.RemotePlayerDespawn/current/decode-valid",
    "protocol.server.RemotePlayerDespawn/current/encode-valid",
    "protocol.server.RemotePlayerDespawn/current/decode-zero-uuid",
    "protocol.server.RemotePlayerDespawn/current/decode-trailing-byte",
    "protocol.server.RemotePlayerStates/current/decode-valid",
    "protocol.server.RemotePlayerStates/current/encode-valid",
    "protocol.server.RemotePlayerStates/current/decode-count-one",
    "protocol.server.RemotePlayerStates/current/decode-count-seven",
    "protocol.server.RemotePlayerStates/current/decode-count-zero",
    "protocol.server.RemotePlayerStates/current/decode-count-eight",
    "protocol.server.RemotePlayerStates/current/decode-duplicate-uuids",
    "protocol.server.RemotePlayerStates/current/decode-reversed-uuids",
    "protocol.server.RemotePlayerStates/current/decode-dimension-two",
    "protocol.server.RemotePlayerStates/current/decode-infinite-coordinate",
    "protocol.server.RemotePlayerStates/current/decode-trailing-byte",
];

fn is_remote_players_family(family: &str) -> bool {
    matches!(
        family,
        REMOTE_PLAYER_SPAWN_FAMILY | REMOTE_PLAYER_DESPAWN_FAMILY | REMOTE_PLAYER_STATES_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_remote_players_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let remote_players: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_remote_players_family(&case.family))
        .collect();
    let executed: Vec<&str> = remote_players.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = REMOTE_PLAYERS_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the remote player selection does not carry the reviewed case set"
    );
    assert!(
        !remote_players.is_empty(),
        "the remote player selection executed zero cases"
    );
    for case in remote_players {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const COMPANIONS_CASE_IDS: [&str; 19] = [
    "protocol.server.CompanionSpawn/current/decode-valid",
    "protocol.server.CompanionSpawn/current/encode-valid",
    "protocol.server.CompanionSpawn/current/decode-embedded-space-name",
    "protocol.server.CompanionSpawn/current/encode-embedded-space-name",
    "protocol.server.CompanionSpawn/current/decode-pitch-above-limit",
    "protocol.server.CompanionSpawn/current/decode-nan-yaw",
    "protocol.server.CompanionDespawn/current/decode-valid",
    "protocol.server.CompanionDespawn/current/encode-valid",
    "protocol.server.CompanionDespawn/current/decode-zero-id",
    "protocol.server.CompanionDespawn/current/decode-trailing-byte",
    "protocol.server.CompanionStates/current/decode-valid",
    "protocol.server.CompanionStates/current/encode-valid",
    "protocol.server.CompanionStates/current/decode-count-four",
    "protocol.server.CompanionStates/current/decode-count-zero",
    "protocol.server.CompanionStates/current/decode-count-five",
    "protocol.server.CompanionStates/current/decode-duplicate-ids",
    "protocol.server.CompanionStates/current/decode-reversed-ids",
    "protocol.server.CompanionStates/current/decode-pitch-above-limit",
    "protocol.server.CompanionStates/current/decode-trailing-byte",
];

fn is_companions_family(family: &str) -> bool {
    matches!(
        family,
        COMPANION_SPAWN_FAMILY | COMPANION_DESPAWN_FAMILY | COMPANION_STATES_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_companions_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let companions: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_companions_family(&case.family))
        .collect();
    let executed: Vec<&str> = companions.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = COMPANIONS_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the companion selection does not carry the reviewed case set"
    );
    assert!(
        !companions.is_empty(),
        "the companion selection executed zero cases"
    );
    for case in companions {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const ITEM_DROPS_CASE_IDS: [&str; 19] = [
    "protocol.server.ItemDropUpserts/current/decode-valid",
    "protocol.server.ItemDropUpserts/current/encode-valid",
    "protocol.server.ItemDropUpserts/current/decode-block-index-above",
    "protocol.server.ItemDropUpserts/current/decode-generation-zero",
    "protocol.server.ItemDropUpserts/current/decode-slot-above",
    "protocol.server.ItemDropUpserts/current/decode-count-above-stack-limit",
    "protocol.server.ItemDropUpserts/current/decode-duplicate-ids",
    "protocol.server.ItemDropUpserts/current/decode-reversed-ids",
    "protocol.server.ItemDropUpserts/current/encode-block-index-above",
    "protocol.server.ItemDropUpserts/current/decode-trailing-byte",
    "protocol.server.ItemDropRemoves/current/decode-valid",
    "protocol.server.ItemDropRemoves/current/encode-valid",
    "protocol.server.ItemDropRemoves/current/decode-count-one",
    "protocol.server.ItemDropRemoves/current/decode-count-thirty-two",
    "protocol.server.ItemDropRemoves/current/decode-count-zero",
    "protocol.server.ItemDropRemoves/current/decode-count-thirty-three",
    "protocol.server.ItemDropRemoves/current/decode-duplicate-ids",
    "protocol.server.ItemDropRemoves/current/decode-reversed-ids",
    "protocol.server.ItemDropRemoves/current/decode-bad-generation",
];

fn is_item_drops_family(family: &str) -> bool {
    matches!(family, ITEM_DROP_UPSERTS_FAMILY | ITEM_DROP_REMOVES_FAMILY)
}

#[test]
fn protocol_corpus_packet_item_drops_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let drops: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_item_drops_family(&case.family))
        .collect();
    let executed: Vec<&str> = drops.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = ITEM_DROPS_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the item drop selection does not carry the reviewed case set"
    );
    assert!(
        !drops.is_empty(),
        "the item drop selection executed zero cases"
    );
    for case in drops {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const HOSTILES_CASE_IDS: [&str; 30] = [
    "protocol.server.HostileDespawn/current/decode-valid",
    "protocol.server.HostileDespawn/current/encode-valid",
    "protocol.server.HostileDespawn/current/decode-id-zero",
    "protocol.server.HostileDespawn/current/decode-duplicate-ids",
    "protocol.server.HostileDespawn/current/decode-reversed-ids",
    "protocol.server.HostileDespawn/current/decode-count-above",
    "protocol.server.HostileDespawn/current/decode-count-sixty-four",
    "protocol.server.HostileDespawn/current/decode-trailing-byte",
    "protocol.server.HostileSpawn/current/decode-valid",
    "protocol.server.HostileSpawn/current/encode-valid",
    "protocol.server.HostileSpawn/current/decode-count-sixty-four",
    "protocol.server.HostileSpawn/current/decode-id-zero",
    "protocol.server.HostileSpawn/current/decode-dimension-depths",
    "protocol.server.HostileSpawn/current/decode-health-zero",
    "protocol.server.HostileSpawn/current/decode-health-above",
    "protocol.server.HostileSpawn/current/decode-kind-two",
    "protocol.server.HostileSpawn/current/encode-kind-two",
    "protocol.server.HostileSpawn/current/decode-nan-position",
    "protocol.server.HostileSpawn/current/decode-reversed-ids",
    "protocol.server.HostileSpawn/current/decode-trailing-byte",
    "protocol.server.HostileState/current/decode-valid",
    "protocol.server.HostileState/current/encode-valid",
    "protocol.server.HostileState/current/decode-id-zero",
    "protocol.server.HostileState/current/decode-nan-velocity",
    "protocol.server.HostileState/current/decode-health-above",
    "protocol.server.HostileState/current/decode-kind-two",
    "protocol.server.HostileState/current/decode-duplicate-ids",
    "protocol.server.HostileState/current/decode-count-above",
    "protocol.server.HostileState/current/decode-count-sixty-four",
    "protocol.server.HostileState/current/decode-trailing-byte",
];

fn is_hostiles_family(family: &str) -> bool {
    matches!(
        family,
        HOSTILE_SPAWN_FAMILY | HOSTILE_STATE_FAMILY | HOSTILE_DESPAWN_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_hostiles_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let hostiles: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_hostiles_family(&case.family))
        .collect();
    let executed: Vec<&str> = hostiles.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = HOSTILES_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the hostile selection does not carry the reviewed case set"
    );
    assert!(
        !hostiles.is_empty(),
        "the hostile selection executed zero cases"
    );
    for case in hostiles {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const PASSIVES_CASE_IDS: [&str; 28] = [
    "protocol.server.PassiveDespawn/current/decode-valid",
    "protocol.server.PassiveDespawn/current/encode-valid",
    "protocol.server.PassiveDespawn/current/decode-reason-two",
    "protocol.server.PassiveDespawn/current/encode-reason-two",
    "protocol.server.PassiveDespawn/current/decode-id-zero",
    "protocol.server.PassiveDespawn/current/decode-duplicate-ids",
    "protocol.server.PassiveDespawn/current/decode-reversed-ids",
    "protocol.server.PassiveDespawn/current/decode-count-above",
    "protocol.server.PassiveDespawn/current/decode-trailing-byte",
    "protocol.server.PassiveSpawn/current/decode-valid",
    "protocol.server.PassiveSpawn/current/encode-valid",
    "protocol.server.PassiveSpawn/current/decode-count-sixty-four",
    "protocol.server.PassiveSpawn/current/decode-id-zero",
    "protocol.server.PassiveSpawn/current/decode-dimension-depths",
    "protocol.server.PassiveSpawn/current/decode-health-zero",
    "protocol.server.PassiveSpawn/current/decode-health-above",
    "protocol.server.PassiveSpawn/current/encode-health-above",
    "protocol.server.PassiveSpawn/current/decode-nan-position",
    "protocol.server.PassiveSpawn/current/decode-reversed-ids",
    "protocol.server.PassiveSpawn/current/decode-trailing-byte",
    "protocol.server.PassiveState/current/decode-valid",
    "protocol.server.PassiveState/current/encode-valid",
    "protocol.server.PassiveState/current/decode-nan-velocity",
    "protocol.server.PassiveState/current/decode-id-zero",
    "protocol.server.PassiveState/current/decode-duplicate-ids",
    "protocol.server.PassiveState/current/decode-count-above",
    "protocol.server.PassiveState/current/decode-count-sixty-four",
    "protocol.server.PassiveState/current/decode-trailing-byte",
];

fn is_passives_family(family: &str) -> bool {
    matches!(
        family,
        PASSIVE_SPAWN_FAMILY | PASSIVE_STATE_FAMILY | PASSIVE_DESPAWN_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_passives_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let passives: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_passives_family(&case.family))
        .collect();
    let executed: Vec<&str> = passives.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = PASSIVES_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the passive selection does not carry the reviewed case set"
    );
    assert!(
        !passives.is_empty(),
        "the passive selection executed zero cases"
    );
    for case in passives {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const PROJECTILES_CASE_IDS: [&str; 29] = [
    "protocol.server.ProjectileDespawn/current/decode-valid",
    "protocol.server.ProjectileDespawn/current/encode-valid",
    "protocol.server.ProjectileDespawn/current/decode-id-zero",
    "protocol.server.ProjectileDespawn/current/decode-duplicate-ids",
    "protocol.server.ProjectileDespawn/current/decode-reversed-ids",
    "protocol.server.ProjectileDespawn/current/decode-count-above",
    "protocol.server.ProjectileDespawn/current/decode-count-one-hundred-twenty-eight",
    "protocol.server.ProjectileDespawn/current/decode-trailing-byte",
    "protocol.server.ProjectileDespawn/current/decode-over-ceiling",
    "protocol.server.ProjectileSpawn/current/decode-valid",
    "protocol.server.ProjectileSpawn/current/encode-valid",
    "protocol.server.ProjectileSpawn/current/decode-count-one-hundred-twenty-eight",
    "protocol.server.ProjectileSpawn/current/decode-id-zero",
    "protocol.server.ProjectileSpawn/current/decode-kind-two",
    "protocol.server.ProjectileSpawn/current/encode-kind-two",
    "protocol.server.ProjectileSpawn/current/decode-dimension-two",
    "protocol.server.ProjectileSpawn/current/decode-nan-position",
    "protocol.server.ProjectileSpawn/current/decode-reversed-ids",
    "protocol.server.ProjectileSpawn/current/decode-count-above",
    "protocol.server.ProjectileSpawn/current/decode-trailing-byte",
    "protocol.server.ProjectileState/current/decode-valid",
    "protocol.server.ProjectileState/current/encode-valid",
    "protocol.server.ProjectileState/current/decode-id-zero",
    "protocol.server.ProjectileState/current/decode-nan-position",
    "protocol.server.ProjectileState/current/encode-nan-position",
    "protocol.server.ProjectileState/current/decode-duplicate-ids",
    "protocol.server.ProjectileState/current/decode-count-above",
    "protocol.server.ProjectileState/current/decode-count-one-hundred-twenty-eight",
    "protocol.server.ProjectileState/current/decode-trailing-byte",
];

fn chat_event_fields(event: &protocol::ChatEvent) -> serde_json::Value {
    serde_json::json!({
        "event_id": event.event_id.to_string(),
        "player_id": hex_lower(&event.player_id.bytes()),
        "player_name": event.player_name,
        "companion_id": hex_lower(&event.companion_id),
        "companion_name": event.companion_name,
        "kind": event.kind,
        "reason": event.reject_reason,
        "command": event.command,
        "speech": event.speech
    })
}

fn chat_event_request(case: &FrozenCase) -> Result<protocol::ChatEvent, protocol::ProtocolError> {
    let identity = |name: &str| -> Result<protocol::PlayerId, protocol::ProtocolError> {
        let text = case
            .input_json
            .as_ref()
            .expect("encode case carries JSON fields")
            .get(name)
            .and_then(|value| value.as_str())
            .unwrap_or_else(|| panic!("case {} names no {name}", case.id));
        let bytes: [u8; 16] = payload_bytes_from_text(case, text)
            .try_into()
            .unwrap_or_else(|_| panic!("case {} field {name} is not 16 bytes", case.id));
        protocol::PlayerId::try_from_bytes(bytes)
            .map_err(|_| protocol::ProtocolError::InvalidIdentity)
    };
    let companion = case
        .input_json
        .as_ref()
        .expect("encode case carries JSON fields")
        .get("companion_id")
        .and_then(|value| value.as_str())
        .unwrap_or_else(|| panic!("case {} names no companion_id", case.id));
    let companion_id: [u8; 16] = payload_bytes_from_text(case, companion)
        .try_into()
        .unwrap_or_else(|_| panic!("case {} companion_id is not 16 bytes", case.id));
    Ok(protocol::ChatEvent {
        event_id: unsigned_field(case, "event_id"),
        player_id: identity("player_id")?,
        player_name: text_field(case, "player_name"),
        companion_id,
        companion_name: text_field(case, "companion_name"),
        kind: byte_field(case, "kind"),
        reject_reason: byte_field(case, "reason"),
        command: text_field(case, "command"),
        speech: text_field(case, "speech"),
    })
}

fn is_projectiles_family(family: &str) -> bool {
    matches!(
        family,
        PROJECTILE_SPAWN_FAMILY | PROJECTILE_STATE_FAMILY | PROJECTILE_DESPAWN_FAMILY
    )
}

#[test]
fn protocol_corpus_packet_projectiles_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let projectiles: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_projectiles_family(&case.family))
        .collect();
    let executed: Vec<&str> = projectiles.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = PROJECTILES_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the projectile selection does not carry the reviewed case set"
    );
    assert!(
        !projectiles.is_empty(),
        "the projectile selection executed zero cases"
    );
    for case in projectiles {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const CHAT_EVENT_CASE_IDS: [&str; 24] = [
    "protocol.server.ChatEvent/current/decode-accepted",
    "protocol.server.ChatEvent/current/decode-invalid-format",
    "protocol.server.ChatEvent/current/decode-unknown-companion",
    "protocol.server.ChatEvent/current/decode-queue-full",
    "protocol.server.ChatEvent/current/decode-not-following",
    "protocol.server.ChatEvent/current/decode-task-started",
    "protocol.server.ChatEvent/current/decode-task-progress",
    "protocol.server.ChatEvent/current/decode-task-completed",
    "protocol.server.ChatEvent/current/decode-task-failed",
    "protocol.server.ChatEvent/current/decode-task-timed-out",
    "protocol.server.ChatEvent/current/decode-task-stopped",
    "protocol.server.ChatEvent/current/decode-speech",
    "protocol.server.ChatEvent/current/encode-accepted",
    "protocol.server.ChatEvent/current/encode-speech",
    "protocol.server.ChatEvent/current/decode-reserved-reason-three",
    "protocol.server.ChatEvent/current/decode-failed-reason-zero",
    "protocol.server.ChatEvent/current/decode-non-speech-with-speech",
    "protocol.server.ChatEvent/current/decode-speech-with-command",
    "protocol.server.ChatEvent/current/decode-zero-player-uuid",
    "protocol.server.ChatEvent/current/decode-noncanonical-player-name",
    "protocol.server.ChatEvent/current/encode-command-above-bound",
    "protocol.server.ChatEvent/current/decode-speech-above-bound",
    "protocol.server.ChatEvent/current/decode-zero-event-id",
    "protocol.server.ChatEvent/current/decode-trailing-byte",
];

fn is_chat_event_family(family: &str) -> bool {
    family == CHAT_EVENT_FAMILY
}

#[test]
fn protocol_corpus_packet_chat_event_cases_are_executed() {
    let cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    let chat_event: Vec<&FrozenCase> = cases
        .iter()
        .filter(|case| is_chat_event_family(&case.family))
        .collect();
    let executed: Vec<&str> = chat_event.iter().map(|case| case.id.as_str()).collect();
    let mut expected: Vec<&str> = CHAT_EVENT_CASE_IDS.to_vec();
    expected.sort_unstable();
    assert_eq!(
        executed, expected,
        "the chat event selection does not carry the reviewed case set"
    );
    assert!(
        !chat_event.is_empty(),
        "the chat event selection executed zero cases"
    );
    for case in chat_event {
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        assert!(
            !case.operation.is_empty(),
            "case {} names no operation",
            case.id
        );
        assert_normalized(case, dispatch_packet(case));
    }
}

const PROTOCOL_CORPUS_FAMILY_IDS: [&str; 51] = [
    "protocol.client.BoneMeal",
    "protocol.client.ChatCommand",
    "protocol.client.CloseContainer",
    "protocol.client.CollectWater",
    "protocol.client.DropSelectedItem",
    "protocol.client.EquipArmor",
    "protocol.client.KeepAliveReply",
    "protocol.client.LoginStart",
    "protocol.client.MenuClick",
    "protocol.client.OpenContainer",
    "protocol.client.PlaceBlock",
    "protocol.client.PlaceWater",
    "protocol.client.PlayerInput",
    "protocol.client.RequestChunkResync",
    "protocol.client.SelectHotbar",
    "protocol.client.TillSoil",
    "protocol.frame",
    "protocol.server.BlockChanges",
    "protocol.server.ChatEvent",
    "protocol.server.ChestState",
    "protocol.server.ChunkSnapshot",
    "protocol.server.CombatHit",
    "protocol.server.CommandRejected",
    "protocol.server.CompanionDespawn",
    "protocol.server.CompanionSpawn",
    "protocol.server.CompanionStates",
    "protocol.server.ContainerClosed",
    "protocol.server.CraftingState",
    "protocol.server.Disconnect",
    "protocol.server.ForgetChunks",
    "protocol.server.FurnaceState",
    "protocol.server.HostileDespawn",
    "protocol.server.HostileSpawn",
    "protocol.server.HostileState",
    "protocol.server.InventoryState",
    "protocol.server.ItemDropRemoves",
    "protocol.server.ItemDropUpserts",
    "protocol.server.KeepAlive",
    "protocol.server.LoginReject",
    "protocol.server.LoginSuccess",
    "protocol.server.PassiveDespawn",
    "protocol.server.PassiveSpawn",
    "protocol.server.PassiveState",
    "protocol.server.PlaceBlockSucceeded",
    "protocol.server.PlayerState",
    "protocol.server.ProjectileDespawn",
    "protocol.server.ProjectileSpawn",
    "protocol.server.ProjectileState",
    "protocol.server.RemotePlayerDespawn",
    "protocol.server.RemotePlayerSpawn",
    "protocol.server.RemotePlayerStates",
];

fn load_complete_protocol_selection() -> Vec<FrozenCase> {
    let mut cases = load_cases_for_consumer(CorpusConsumer::Protocol);
    cases.extend(load_cases_for_consumer(CorpusConsumer::Frame));
    cases
}

#[derive(Default)]
struct ProtocolFamilyProfile {
    decode_ok: usize,
    decode_error: usize,
    encode_ok: usize,
    encode_error: usize,
    versions: Vec<String>,
}

fn tally_protocol_families(
    cases: &[FrozenCase],
) -> std::collections::BTreeMap<String, ProtocolFamilyProfile> {
    let mut profiles: std::collections::BTreeMap<String, ProtocolFamilyProfile> =
        std::collections::BTreeMap::new();
    for case in cases {
        if case.normalized["kind"] != "ok" && case.normalized["kind"] != "error" {
            panic!(
                "case {} records neither an ok nor an error outcome",
                case.id
            );
        }
        let profile = profiles.entry(case.family.clone()).or_default();
        match (case.operation.as_str(), case.normalized["kind"].as_str()) {
            ("decode", Some("ok")) => profile.decode_ok += 1,
            ("decode", Some("error")) => profile.decode_error += 1,
            ("encode", Some("ok")) => profile.encode_ok += 1,
            ("encode", Some("error")) => profile.encode_error += 1,
            (operation, kind) => {
                panic!(
                    "case {} names operation {operation} with outcome {kind:?}",
                    case.id
                )
            }
        }
        if !profile
            .versions
            .iter()
            .any(|version| version == &case.version)
        {
            profile.versions.push(case.version.clone());
        }
    }
    profiles
}

#[test]
fn protocol_corpus_protocol_family_set_is_closed() {
    let cases = load_complete_protocol_selection();
    let mut executed: Vec<&str> = cases.iter().map(|case| case.family.as_str()).collect();
    executed.sort_unstable();
    executed.dedup();
    let mut closed: Vec<&str> = PROTOCOL_CORPUS_FAMILY_IDS.to_vec();
    closed.sort_unstable();
    assert_eq!(
        executed, closed,
        "the executed protocol family set does not equal the closed set"
    );

    let packet_cases = cases
        .iter()
        .filter(|case| case.consumer == CorpusConsumer::Protocol)
        .count();
    let frame_cases = cases
        .iter()
        .filter(|case| case.consumer == CorpusConsumer::Frame)
        .count();
    let key_bearing_packet_cases = cases
        .iter()
        .filter(|case| case.consumer == CorpusConsumer::Protocol && case.packet_key.is_some())
        .count();
    assert_eq!(
        packet_cases, 381,
        "packet selection changed from the reviewed corpus"
    );
    assert_eq!(
        key_bearing_packet_cases, 381,
        "a packet case lost its frozen key"
    );
    assert!(
        cases
            .iter()
            .filter(|case| case.consumer == CorpusConsumer::Frame)
            .all(|case| case.packet_key.is_none()),
        "a frame case carries a packet key"
    );
    let key_evidence = packet_key_evidence();
    assert_eq!(
        key_evidence.families.len(),
        50,
        "packet family keys are incomplete"
    );
    assert!(
        key_evidence.decode_probes >= 50,
        "too few typed valid decode probes"
    );
    assert!(
        packet_cases >= 177,
        "the packet selection executes {packet_cases} cases, want at least 177"
    );
    assert!(
        frame_cases >= 3,
        "the frame selection executes {frame_cases} cases, want at least 3"
    );

    let profiles = tally_protocol_families(&cases);
    for family in PROTOCOL_CORPUS_FAMILY_IDS {
        let profile = profiles
            .get(family)
            .unwrap_or_else(|| panic!("closed family {family} executed no case"));
        assert!(
            profile.decode_ok >= 1,
            "family {family} carries {} valid decode cases",
            profile.decode_ok
        );
        assert!(
            profile.encode_ok >= 1,
            "family {family} carries {} valid encode cases",
            profile.encode_ok
        );
        assert!(
            profile.decode_error + profile.encode_error >= 1,
            "family {family} carries no invalid or boundary case"
        );
        assert_eq!(
            profile.versions,
            vec![PACKET_VERSION.to_string()],
            "family {family} names versions {:?}, want exactly {PACKET_VERSION}",
            profile.versions
        );
    }
    println!(
        "protocol corpus closure: {} families, {} packet cases, {} frame cases",
        profiles.len(),
        packet_cases,
        frame_cases
    );
}

#[derive(Clone, Copy, Debug)]
enum ExpectationDrift {
    BumpNumber,
    ExtendText,
}

impl ExpectationDrift {
    fn apply(&self, leaf: &mut serde_json::Value) -> bool {
        match self {
            ExpectationDrift::BumpNumber => {
                if let Some(next) = leaf.as_u64().and_then(|value| value.checked_add(1)) {
                    *leaf = serde_json::Value::from(next);
                    return true;
                }
                if let Some(next) = leaf.as_i64().and_then(|value| value.checked_add(1)) {
                    *leaf = serde_json::Value::from(next);
                    return true;
                }
                false
            }
            ExpectationDrift::ExtendText => {
                if let Some(text) = leaf.as_str() {
                    let mut extended = text.to_string();
                    extended.push('0');
                    *leaf = serde_json::Value::from(extended);
                    return true;
                }
                false
            }
        }
    }
}

struct ProtocolGroupMutation {
    group: &'static str,
    case_id: &'static str,
    field: &'static [&'static str],
    drift: ExpectationDrift,
}

fn expectation_leaf<'a>(
    normalized: &'a mut serde_json::Value,
    path: &[&str],
) -> &'a mut serde_json::Value {
    let mut current = normalized;
    for segment in path {
        current = current
            .as_object_mut()
            .unwrap_or_else(|| panic!("path segment {segment} is not an object"))
            .get_mut(*segment)
            .unwrap_or_else(|| panic!("path segment {segment} is absent"));
    }
    current
}

const PROTOCOL_GROUP_MUTATIONS: &[ProtocolGroupMutation] = &[
    ProtocolGroupMutation {
        group: "negotiation",
        case_id: "protocol.client.LoginStart/current/decode-valid",
        field: &["fields", "view_distance"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "control",
        case_id: "protocol.client.KeepAliveReply/current/decode-valid",
        field: &["fields", "token"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "client-control",
        case_id: "protocol.client.PlaceBlock/current/decode-valid",
        field: &["fields", "slot"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "client-rays",
        case_id: "protocol.client.BoneMeal/current/decode-valid",
        field: &["fields", "sequence"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "client-inventory",
        case_id: "protocol.client.CloseContainer/current/decode-valid",
        field: &["fields", "sequence"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "client-stack-views",
        case_id: "protocol.client.MenuClick/current/decode-valid",
        field: &["fields", "slot"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "client-chat",
        case_id: "protocol.client.ChatCommand/current/decode-max-text",
        field: &["fields", "text"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "world-delta",
        case_id: "protocol.server.BlockChanges/current/decode-empty-barrier",
        field: &["fields", "dimension"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "snapshot",
        case_id: "protocol.server.ChunkSnapshot/current/decode-fixture",
        field: &["fields", "dimension"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "player-outcomes",
        case_id: "protocol.server.CombatHit/current/decode-kind-three",
        field: &["fields", "damage"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "inventory-publication",
        case_id: "protocol.server.CraftingState/current/decode-valid",
        field: &["fields", "size"],
        drift: ExpectationDrift::BumpNumber,
    },
    ProtocolGroupMutation {
        group: "remote-players",
        case_id: "protocol.server.RemotePlayerDespawn/current/decode-valid",
        field: &["fields", "player_id"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "companions",
        case_id: "protocol.server.CompanionDespawn/current/decode-valid",
        field: &["fields", "companion_id"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "drops",
        case_id: "protocol.server.ItemDropRemoves/current/decode-count-one",
        field: &["fields", "server_tick"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "hostiles",
        case_id: "protocol.server.HostileDespawn/current/decode-count-sixty-four",
        field: &["fields", "server_tick"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "passives",
        case_id: "protocol.server.PassiveDespawn/current/decode-valid",
        field: &["fields", "server_tick"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "projectiles",
        case_id: "protocol.server.ProjectileDespawn/current/decode-count-one-hundred-twenty-eight",
        field: &["fields", "server_tick"],
        drift: ExpectationDrift::ExtendText,
    },
    ProtocolGroupMutation {
        group: "chat-event",
        case_id: "protocol.server.ChatEvent/current/decode-accepted",
        field: &["fields", "event_id"],
        drift: ExpectationDrift::ExtendText,
    },
];

#[test]
fn protocol_corpus_every_group_mutation_fails_the_comparison() {
    let cases = load_complete_protocol_selection();
    let mut seen_groups: Vec<&str> = Vec::new();
    for entry in PROTOCOL_GROUP_MUTATIONS {
        assert!(
            !seen_groups.contains(&entry.group),
            "producer group {} is registered twice in the mutation table",
            entry.group
        );
        seen_groups.push(entry.group);
        let case = cases
            .iter()
            .find(|case| case.id == entry.case_id)
            .unwrap_or_else(|| panic!("mutation table names missing case {}", entry.case_id));
        assert_eq!(
            case.consumer,
            CorpusConsumer::Protocol,
            "case {} carries the wrong consumer",
            case.id
        );
        let actual = dispatch_packet(case);
        assert_normalized(case, actual.clone());

        let mut mutated = case.clone();
        let leaf = expectation_leaf(&mut mutated.normalized, entry.field);
        let prior = leaf.clone();
        assert!(
            entry.drift.apply(leaf),
            "group {}: drift does not fit field {:?}",
            entry.group,
            entry.field
        );
        let drifted = {
            let leaf = expectation_leaf(&mut mutated.normalized, entry.field);
            leaf.clone()
        };
        assert_ne!(
            prior, drifted,
            "group {}: the drift did not change the pinned leaf",
            entry.group
        );
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_normalized(&mutated, actual.clone());
        }));
        assert!(
            outcome.is_err(),
            "group {}: a drifted expectation must fail the Rust value comparison",
            entry.group
        );
    }
    assert_eq!(
        seen_groups.len(),
        18,
        "the mutation table names {} groups, want 18",
        seen_groups.len()
    );
}
