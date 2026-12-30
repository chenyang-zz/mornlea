use protocol::{
    ClientPacket, Direction, MAX_COMPRESSED_SNAPSHOT, MAX_SMALL_PAYLOAD_BYTES, PacketKey,
    ProtocolCodec, ProtocolError, SNAPSHOT_ENVELOPE_LENGTH, ServerPacket, State, decode_client,
    encode_client_into,
};

const SENTINEL: u8 = 0xa5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reencode {
    Bytes,
    Logical,
}

struct RegistryCase {
    name: &'static str,
    key: PacketKey,
    payload: &'static [u8],
    variant: &'static str,
    reencode: Reencode,
}

fn case(name: &str) -> &'static RegistryCase {
    CASES
        .iter()
        .find(|candidate| candidate.name == name)
        .unwrap_or_else(|| panic!("the dispatch table carries no row for {name}"))
}

fn is_registered(key: &PacketKey) -> bool {
    CASES.iter().any(|candidate| candidate.key == *key)
}

fn mutated_keys(key: PacketKey) -> Vec<PacketKey> {
    let mut keys = Vec::new();
    for direction in [Direction::ClientToServer, Direction::ServerToClient] {
        for state in [State::Login, State::Play] {
            let mutated = PacketKey {
                direction,
                state,
                id: key.id,
            };
            if mutated != key {
                keys.push(mutated);
            }
        }
    }
    keys
}

fn client_variant(packet: &ClientPacket) -> &'static str {
    match packet {
        ClientPacket::LoginStart(_) => "LoginStart",
        ClientPacket::PlayerInput(_) => "PlayerInput",
        ClientPacket::PlaceBlock(_) => "PlaceBlock",
        ClientPacket::RequestChunkResync(_) => "RequestChunkResync",
        ClientPacket::KeepAliveReply(_) => "KeepAliveReply",
        ClientPacket::SelectHotbar(_) => "SelectHotbar",
        ClientPacket::MenuClick(_) => "MenuClick",
        ClientPacket::OpenContainer(_) => "OpenContainer",
        ClientPacket::CloseContainer(_) => "CloseContainer",
        ClientPacket::DropSelectedItem(_) => "DropSelectedItem",
        ClientPacket::ChatCommand(_) => "ChatCommand",
        ClientPacket::TillSoil(_) => "TillSoil",
        ClientPacket::BoneMeal(_) => "BoneMeal",
        ClientPacket::CollectWater(_) => "CollectWater",
        ClientPacket::PlaceWater(_) => "PlaceWater",
        ClientPacket::EquipArmor(_) => "EquipArmor",
        ClientPacket::ToggleDoor(_) => "ToggleDoor",
        ClientPacket::SleepBed(_) => "SleepBed",
    }
}

fn server_variant(packet: &ServerPacket) -> &'static str {
    match packet {
        ServerPacket::LoginSuccess(_) => "LoginSuccess",
        ServerPacket::LoginReject(_) => "LoginReject",
        ServerPacket::ChunkSnapshot(_) => "ChunkSnapshot",
        ServerPacket::BlockChanges(_) => "BlockChanges",
        ServerPacket::ForgetChunks(_) => "ForgetChunks",
        ServerPacket::PlayerState(_) => "PlayerState",
        ServerPacket::CommandRejected(_) => "CommandRejected",
        ServerPacket::KeepAlive(_) => "KeepAlive",
        ServerPacket::Disconnect(_) => "Disconnect",
        ServerPacket::RemotePlayerSpawn(_) => "RemotePlayerSpawn",
        ServerPacket::RemotePlayerDespawn(_) => "RemotePlayerDespawn",
        ServerPacket::RemotePlayerStates(_) => "RemotePlayerStates",
        ServerPacket::InventoryState(_) => "InventoryState",
        ServerPacket::ItemDropUpserts(_) => "ItemDropUpserts",
        ServerPacket::ItemDropRemoves(_) => "ItemDropRemoves",
        ServerPacket::FurnaceState(_) => "FurnaceState",
        ServerPacket::ContainerClosed(_) => "ContainerClosed",
        ServerPacket::ChestState(_) => "ChestState",
        ServerPacket::ChatEvent(_) => "ChatEvent",
        ServerPacket::CompanionSpawn(_) => "CompanionSpawn",
        ServerPacket::CompanionStates(_) => "CompanionStates",
        ServerPacket::CompanionDespawn(_) => "CompanionDespawn",
        ServerPacket::PlaceBlockSucceeded(_) => "PlaceBlockSucceeded",
        ServerPacket::CraftingState(_) => "CraftingState",
        ServerPacket::HostileSpawn(_) => "HostileSpawn",
        ServerPacket::HostileState(_) => "HostileState",
        ServerPacket::HostileDespawn(_) => "HostileDespawn",
        ServerPacket::CombatHit(_) => "CombatHit",
        ServerPacket::PassiveSpawn(_) => "PassiveSpawn",
        ServerPacket::PassiveState(_) => "PassiveState",
        ServerPacket::PassiveDespawn(_) => "PassiveDespawn",
        ServerPacket::ProjectileSpawn(_) => "ProjectileSpawn",
        ServerPacket::ProjectileState(_) => "ProjectileState",
        ServerPacket::ProjectileDespawn(_) => "ProjectileDespawn",
        ServerPacket::FallingBlockSpawn(_) => "FallingBlockSpawn",
        ServerPacket::FallingBlockState(_) => "FallingBlockState",
        ServerPacket::FallingBlockDespawn(_) => "FallingBlockDespawn",
        ServerPacket::PrimedTntSpawn(_) => "PrimedTntSpawn",
        ServerPacket::PrimedTntState(_) => "PrimedTntState",
        ServerPacket::PrimedTntDespawn(_) => "PrimedTntDespawn",
        ServerPacket::ItemCooldown(_) => "ItemCooldown",
    }
}

fn assert_short_destination_is_refused(
    row: &RegistryCase,
    needed: usize,
    encode: impl FnOnce(&mut [u8]) -> Result<usize, ProtocolError>,
) {
    assert!(
        needed > 0,
        "{}: every packet publishes at least one byte",
        row.name
    );
    let mut short = vec![SENTINEL; needed - 1];
    let error = match encode(&mut short) {
        Ok(written) => panic!(
            "{}: a destination one byte short published {written} bytes",
            row.name
        ),
        Err(error) => error,
    };
    assert_eq!(
        error,
        ProtocolError::OutputTooSmall {
            needed,
            available: needed - 1,
        },
        "{}: a short destination must report the exact capacity refusal",
        row.name
    );
    assert!(
        short.iter().all(|byte| *byte == SENTINEL),
        "{}: a short destination must leave every caller byte unchanged",
        row.name
    );
}

fn assert_unreachable(key: PacketKey, payload: &[u8]) {
    for mutated in mutated_keys(key) {
        let outcome = match mutated.direction {
            Direction::ClientToServer => {
                decode_client(mutated.state, mutated.id, payload).map(|packet| packet.key())
            }
            Direction::ServerToClient => {
                let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
                codec
                    .decode_server(mutated.state, mutated.id, payload)
                    .map(|packet| packet.key())
            }
        };
        match outcome {
            Ok(dispatched) => assert_eq!(
                dispatched, mutated,
                "{key:?} mutated into {mutated:?} dispatched {dispatched:?}: \
                 the dispatcher must answer the requested key"
            ),
            Err(error) => {
                if !is_registered(&mutated) {
                    assert_eq!(
                        error,
                        ProtocolError::UnknownPacket,
                        "{mutated:?} is not one of the registered keys, so the refusal \
                         must name the key rather than a field"
                    );
                }
            }
        }
    }
}

fn dispatch_client_case(row: &RegistryCase) {
    let packet = decode_client(row.key.state, row.key.id, row.payload).unwrap_or_else(|error| {
        panic!(
            "{}: the dispatcher refused a reviewed Go payload: {error:?}",
            row.name
        )
    });
    assert_eq!(
        packet.key(),
        row.key,
        "{}: the dispatched key is not the registry key",
        row.name
    );
    assert_eq!(
        client_variant(&packet),
        row.variant,
        "{}: the dispatched variant is not the mapped variant",
        row.name
    );

    let mut dst = vec![SENTINEL; row.payload.len()];
    let written = encode_client_into(&packet, &mut dst).unwrap_or_else(|error| {
        panic!(
            "{}: the encoder refused a dispatched packet: {error:?}",
            row.name
        )
    });
    assert_eq!(
        written,
        row.payload.len(),
        "{}: the encoded length is not the reviewed payload length",
        row.name
    );
    assert_eq!(
        dst, row.payload,
        "{}: the re-encoded payload is not the reviewed Go literal",
        row.name
    );
    assert_short_destination_is_refused(row, written, |dst| encode_client_into(&packet, dst));
    assert_unreachable(row.key, row.payload);
}

fn dispatch_server_case(row: &RegistryCase, codec: &mut ProtocolCodec) {
    let packet = codec
        .decode_server(row.key.state, row.key.id, row.payload)
        .unwrap_or_else(|error| {
            panic!(
                "{}: the dispatcher refused a reviewed Go payload: {error:?}",
                row.name
            )
        });
    assert_eq!(
        packet.key(),
        row.key,
        "{}: the dispatched key is not the registry key",
        row.name
    );
    assert_eq!(
        server_variant(&packet),
        row.variant,
        "{}: the dispatched variant is not the mapped variant",
        row.name
    );

    let capacity = if row.reencode == Reencode::Logical {
        MAX_COMPRESSED_SNAPSHOT + SNAPSHOT_ENVELOPE_LENGTH
    } else {
        row.payload.len()
    };
    let mut dst = vec![SENTINEL; capacity];
    let written = codec
        .encode_server_into(&packet, &mut dst)
        .unwrap_or_else(|error| {
            panic!(
                "{}: the encoder refused a dispatched packet: {error:?}",
                row.name
            )
        });
    dst.truncate(written);
    match row.reencode {
        Reencode::Bytes => assert_eq!(
            dst, row.payload,
            "{}: the re-encoded payload is not the reviewed Go literal",
            row.name
        ),
        Reencode::Logical => {
            let again = codec
                .decode_server(row.key.state, row.key.id, &dst)
                .unwrap_or_else(|error| {
                    panic!(
                        "{}: the re-encoded snapshot did not decode: {error:?}",
                        row.name
                    )
                });
            assert_eq!(
                again, packet,
                "{}: the re-encoded snapshot does not decode to the same record",
                row.name
            );
            assert_eq!(
                server_variant(&again),
                row.variant,
                "{}: the re-decoded snapshot is not the mapped variant",
                row.name
            );
        }
    }
    assert_short_destination_is_refused(row, written, |dst| codec.encode_server_into(&packet, dst));
    assert_unreachable(row.key, row.payload);
}

fn dispatch_case(row: &RegistryCase) {
    if row.key.direction == Direction::ServerToClient {
        let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
        dispatch_server_case(row, &mut codec);
    } else {
        dispatch_client_case(row);
    }
}

const LOGIN_START_WIRE: [u8; 23] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x05, 0x41, 0x6c, 0x69, 0x63, 0x65, 0x02,
];

const PLAYER_INPUT_WIRE: [u8; 23] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x7f, 0x01, 0x00, 0x00, 0x00, 0x80, 0x00,
    0x00, 0x00, 0x40, 0x01, 0x00, 0x01, 0x00,
];

const PLACE_BLOCK_WIRE: [u8; 17] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa0, 0x3f, 0x00, 0x00, 0x00, 0x80,
    0x08,
];

const REQUEST_CHUNK_RESYNC_WIRE: [u8; 28] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const KEEP_ALIVE_REPLY_WIRE: [u8; 8] = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const SELECT_HOTBAR_WIRE: [u8; 9] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08];

const MENU_CLICK_WIRE: [u8; 30] = [
    0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x01,
];

const OPEN_CONTAINER_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const CLOSE_CONTAINER_WIRE: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const DROP_SELECTED_ITEM_WIRE: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const CHAT_COMMAND_WIRE: [u8; 13] = [
    0x0c, 0x40, 0x6d, 0x69, 0x72, 0x61, 0x20, 0x66, 0x6f, 0x6c, 0x6c, 0x6f, 0x77,
];

const TILL_SOIL_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const BONE_MEAL_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const COLLECT_WATER_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const PLACE_WATER_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const EQUIP_ARMOR_WIRE: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const TOGGLE_DOOR_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const SLEEP_BED_WIRE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0x3f,
];

const LOGIN_SUCCESS_WIRE: [u8; 25] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const LOGIN_REJECT_WIRE: [u8; 2] = [0x01, 0x00];

const CHUNK_SNAPSHOT_WIRE: [u8; 446] = [
    0x13, 0x55, 0x01, 0x00, 0xb6, 0x01, 0x00, 0x00, 0x28, 0xb5, 0x2f, 0xfd, 0xa4, 0x13, 0x55, 0x01,
    0x00, 0x35, 0x0d, 0x00, 0x66, 0x56, 0x4b, 0x35, 0x40, 0x89, 0xb5, 0x06, 0xc3, 0x30, 0x0c, 0xc3,
    0x30, 0x0c, 0xc3, 0x30, 0x0c, 0xc3, 0x30, 0xec, 0x64, 0x51, 0x14, 0xc5, 0xc7, 0x15, 0x57, 0x5c,
    0x71, 0xc5, 0x15, 0x57, 0x2c, 0x0f, 0x85, 0x5d, 0x1e, 0x76, 0x79, 0xd8, 0xe5, 0x61, 0x97, 0x87,
    0x5d, 0x1e, 0x76, 0xc9, 0x77, 0x22, 0xac, 0xb1, 0x88, 0xdd, 0x7b, 0xcb, 0x14, 0x34, 0x00, 0x33,
    0x00, 0x40, 0x00, 0xdf, 0xd3, 0x23, 0x43, 0x7e, 0x8c, 0xee, 0xb8, 0xf1, 0x39, 0xe3, 0x45, 0xf9,
    0xc4, 0x69, 0x1f, 0xd6, 0x5a, 0xf4, 0xde, 0xeb, 0xb0, 0xd6, 0x36, 0xee, 0xbd, 0xa7, 0x65, 0x5c,
    0x52, 0x9d, 0xdc, 0x92, 0xa6, 0x5d, 0xac, 0x58, 0xb1, 0xb9, 0x79, 0x79, 0x39, 0x39, 0xb9, 0xcd,
    0x6c, 0xff, 0xd7, 0x75, 0x5d, 0x7f, 0x1b, 0xfb, 0xee, 0xcd, 0x7b, 0xb7, 0xee, 0xdc, 0xb8, 0x6f,
    0xdb, 0xae, 0x4d, 0x7b, 0xb6, 0xec, 0xd8, 0xb0, 0x5f, 0xbb, 0x6e, 0xcd, 0x7a, 0xb5, 0xea, 0xd4,
    0xa8, 0x4f, 0x9b, 0x2e, 0x4d, 0x7a, 0xb4, 0xe8, 0xd0, 0xa0, 0x3f, 0x7b, 0xee, 0xcc, 0x79, 0xb3,
    0xe6, 0xcc, 0x98, 0x2f, 0x5b, 0xae, 0x4c, 0x79, 0xb2, 0x24, 0xac, 0x95, 0x2a, 0x85, 0x3a, 0x99,
    0x4a, 0xa4, 0x91, 0x28, 0x04, 0xfa, 0x78, 0x3a, 0x9c, 0x8d, 0x26, 0x83, 0xb9, 0x58, 0x2a, 0x94,
    0x89, 0xe4, 0xa6, 0x11, 0xc8, 0xc3, 0x54, 0x97, 0x38, 0x62, 0x88, 0x1f, 0x76, 0xb8, 0x61, 0x86,
    0x17, 0x56, 0x38, 0x61, 0x84, 0x0f, 0x36, 0xb8, 0x60, 0x82, 0x07, 0x16, 0x38, 0x60, 0x80, 0x8f,
    0x1b, 0x2f, 0x4e, 0x7c, 0xb8, 0xf0, 0xe0, 0xc0, 0x7f, 0x01, 0xa3, 0x98, 0x8b, 0xa5, 0x42, 0xf9,
    0xd0, 0xc1, 0x55, 0x7b, 0xaa, 0x29, 0x39, 0xf9, 0x49, 0x7c, 0xb7, 0x97, 0xf2, 0x22, 0x3b, 0x08,
    0xea, 0x68, 0x9c, 0x8c, 0x85, 0xc2, 0x2c, 0x49, 0xbb, 0x44, 0x04, 0xc4, 0x83, 0x43, 0x03, 0xc3,
    0x82, 0x42, 0x02, 0xc2, 0x81, 0x41, 0x01, 0xc1, 0x80, 0x40, 0x00, 0xc0, 0xd1, 0x58, 0x24, 0x0e,
    0x85, 0x41, 0xe0, 0xcf, 0xd7, 0xe3, 0xed, 0x74, 0x39, 0xdc, 0xcd, 0x56, 0xa3, 0xcd, 0x64, 0x31,
    0xd8, 0xcb, 0xd5, 0x0a, 0x21, 0x20, 0xd0, 0x82, 0x11, 0x09, 0x24, 0xc6, 0xf8, 0x31, 0xc2, 0xff,
    0xa7, 0x67, 0x01, 0x20, 0x2f, 0x01, 0x20, 0x7f, 0x01, 0xa0, 0x79, 0x16, 0x00, 0x10, 0x40, 0xe2,
    0x85, 0xfa, 0x9f, 0x5e, 0xf9, 0xaf, 0x0f, 0x6c, 0xbd, 0x20, 0x85, 0xfc, 0xcf, 0x0f, 0xb6, 0x5e,
    0x40, 0x21, 0xff, 0xf7, 0x83, 0xad, 0x17, 0xa6, 0x90, 0xff, 0xfa, 0xc1, 0xd6, 0x0b, 0x51, 0xc8,
    0x7f, 0x5e, 0xd0, 0x0f, 0x5b, 0x2f, 0x7c, 0xea, 0x22, 0x18, 0x7d, 0x07, 0x7e, 0xa2, 0x60, 0x84,
    0x5d, 0xc1, 0xaf, 0xd0, 0xbf, 0xbf, 0x1a, 0xa0, 0x96, 0xfa, 0xfb, 0x43, 0x03, 0xd4, 0x48, 0x7f,
    0x3f, 0x68, 0x80, 0x35, 0xd2, 0x9f, 0x02, 0xf8, 0xd0, 0x00, 0xd7, 0x8e, 0x7f, 0xf8, 0x59, 0x03,
    0x4e, 0x13, 0xf1, 0xcf, 0xfa, 0x0e, 0xe1, 0x6b, 0x28, 0x4a, 0x1b, 0x13, 0x57, 0x90,
];

const BLOCK_CHANGES_WIRE: [u8; 43] = [
    0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0xff, 0xff, 0xff,
    0xff, 0xc0, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];

const FORGET_CHUNKS_WIRE: [u8; 21] = [
    0x01, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff,
    0xff, 0x00, 0x00, 0x00, 0x00,
];

const PLAYER_STATE_WIRE: [u8; 100] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x2c, 0x01, 0x14, 0x00, 0xbf, 0x5d,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x03, 0xff, 0x80, 0x14, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00,
];

const COMMAND_REJECTED_WIRE: [u8; 9] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01];

const KEEP_ALIVE_WIRE: [u8; 8] = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const DISCONNECT_WIRE: [u8; 2] = [0x01, 0x00];

const REMOTE_PLAYER_SPAWN_WIRE: [u8; 54] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x05, 0x41, 0x6c, 0x69, 0x63, 0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
];

const REMOTE_PLAYER_DESPAWN_WIRE: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
];

const REMOTE_PLAYER_STATES_WIRE: [u8; 91] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46,
    0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
    0x0e, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0xc0, 0xbf, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x01,
];

const INVENTORY_STATE_WIRE: [u8; 206] = [
    0x08, 0x01, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x01, 0x3c, 0x00, 0x02, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05,
    0x00, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const ITEM_DROP_UPSERTS_WIRE: [u8; 61] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xff, 0xff, 0xff, 0x07, 0x00, 0x00,
    0x00, 0xfd, 0xff, 0xff, 0xff, 0x1f, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0xfc, 0xff, 0xff, 0xff, 0x09, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0xff, 0x7f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const ITEM_DROP_REMOVES_WIRE: [u8; 26] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0xfe, 0xff, 0xff, 0xff, 0x03, 0x07, 0x00, 0x00, 0x00,
];

const FURNACE_STATE_WIRE: [u8; 38] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x00, 0x1f, 0x01, 0x00,
    0x00, 0x00, 0x35, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x00, 0x00, 0x36, 0x00, 0x01, 0x00,
    0x00, 0xc7, 0x40, 0x06, 0x40, 0x06,
];

const CONTAINER_CLOSED_WIRE: [u8; 18] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x00, 0x1f, 0x01, 0x00,
    0x00, 0x00,
];

const CHEST_STATE_WIRE: [u8; 153] = [
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x02, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x01,
    0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00,
];

const CHAT_EVENT_WIRE: [u8; 66] = [
    0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07,
    0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x05, 0x41, 0x6c, 0x69, 0x63, 0x65, 0x00, 0x01,
    0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x10, 0x04, 0x4d,
    0x69, 0x72, 0x61, 0x01, 0x00, 0x0c, 0x40, 0x6d, 0x69, 0x72, 0x61, 0x20, 0x66, 0x6f, 0x6c, 0x6c,
    0x6f, 0x77,
];

const COMPANION_SPAWN_WIRE: [u8; 53] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
    0x04, 0x4d, 0x69, 0x72, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x00, 0xdb, 0x0f, 0xc9, 0x3f,
];

const COMPANION_STATES_WIRE: [u8; 50] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46,
    0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x0f, 0xc9,
    0x3f, 0x00,
];

const COMPANION_DESPAWN_WIRE: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x46, 0x07, 0x88, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
];

const PLACE_BLOCK_SUCCEEDED_WIRE: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

const CRAFTING_STATE_WIRE: [u8; 51] = [
    0x02, 0x01, 0x00, 0x02, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x25, 0x00, 0x01, 0x00, 0x00,
    0x25, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00,
    0x01, 0x00, 0x00,
];

const HOSTILE_SPAWN_WIRE: [u8; 69] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00,
    0x00, 0x20, 0xc0, 0x14, 0x01,
];

const HOSTILE_STATE_WIRE: [u8; 85] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x80, 0x3e, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x0d, 0x01, 0x02,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00,
    0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x20, 0xc0, 0x07, 0x00,
];

const HOSTILE_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const COMBAT_HIT_WIRE: [u8; 10] = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01];

const PASSIVE_SPAWN_WIRE: [u8; 69] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00,
    0x00, 0x20, 0xc0, 0x14, 0x01,
];

const PASSIVE_STATE_WIRE: [u8; 83] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x80, 0x3e, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x0d, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00,
    0xa0, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x20, 0xc0, 0x07,
];

const PASSIVE_DESPAWN_WIRE: [u8; 27] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
];

const PROJECTILE_SPAWN_WIRE: [u8; 83] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00,
    0x00, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00,
    0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00,
    0x00, 0x40, 0x40,
];

const PROJECTILE_STATE_WIRE: [u8; 49] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x02, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0,
    0x40,
];

const PROJECTILE_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const FALLING_BLOCK_SPAWN_WIRE: [u8; 85] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
    0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x40, 0x40,
];

const FALLING_BLOCK_STATE_WIRE: [u8; 73] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00,
    0x80, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40,
];

const FALLING_BLOCK_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const PRIMED_TNT_SPAWN_WIRE: [u8; 85] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x50, 0x00, 0x02,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00,
    0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00,
    0x00, 0x40, 0x40, 0x00, 0x00,
];

const PRIMED_TNT_STATE_WIRE: [u8; 77] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00,
    0x3f, 0x00, 0x00, 0xa0, 0xbf, 0x00, 0x00, 0x00, 0x00, 0x4f, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0xa0, 0x40, 0x00,
    0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40, 0xff, 0xff,
];

const PRIMED_TNT_DESPAWN_WIRE: [u8; 25] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const ITEM_COOLDOWN_WIRE: [u8; 7] = [0x00, 0x01, 0x00, 0x14, 0x00, 0x00, 0x00];

macro_rules! registry_cases {
    (
        $(
            $test:ident => {
                key: $key:expr,
                payload: $payload:expr,
                variant: $variant:literal,
                reencode: $reencode:expr,
            }
        )*
    ) => {
        const CASES: &[RegistryCase] = &[
            $(
                RegistryCase {
                    name: stringify!($test),
                    key: $key,
                    payload: $payload,
                    variant: $variant,
                    reencode: $reencode,
                },
            )*
        ];

        $(
            #[test]
            fn $test() {
                dispatch_case(case(stringify!($test)));
            }
        )*
    };
}

registry_cases! {
    dispatch_client_login_zero_login_start => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Login,
            id: 0,
        },
        payload: &LOGIN_START_WIRE,
        variant: "LoginStart",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_zero_player_input => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 0,
        },
        payload: &PLAYER_INPUT_WIRE,
        variant: "PlayerInput",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_two_place_block => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 2,
        },
        payload: &PLACE_BLOCK_WIRE,
        variant: "PlaceBlock",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_three_request_chunk_resync => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 3,
        },
        payload: &REQUEST_CHUNK_RESYNC_WIRE,
        variant: "RequestChunkResync",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_four_keep_alive_reply => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 4,
        },
        payload: &KEEP_ALIVE_REPLY_WIRE,
        variant: "KeepAliveReply",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_five_select_hotbar => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 5,
        },
        payload: &SELECT_HOTBAR_WIRE,
        variant: "SelectHotbar",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_six_move_inventory_stack => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 6,
        },
        payload: &MENU_CLICK_WIRE,
        variant: "MenuClick",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_eight_open_container => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 8,
        },
        payload: &OPEN_CONTAINER_WIRE,
        variant: "OpenContainer",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_ten_close_container => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 10,
        },
        payload: &CLOSE_CONTAINER_WIRE,
        variant: "CloseContainer",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_eleven_drop_selected_item => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 11,
        },
        payload: &DROP_SELECTED_ITEM_WIRE,
        variant: "DropSelectedItem",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_twelve_chat_command => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 12,
        },
        payload: &CHAT_COMMAND_WIRE,
        variant: "ChatCommand",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_thirteen_till_soil => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 13,
        },
        payload: &TILL_SOIL_WIRE,
        variant: "TillSoil",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_fourteen_bone_meal => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 14,
        },
        payload: &BONE_MEAL_WIRE,
        variant: "BoneMeal",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_sixteen_collect_water => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 16,
        },
        payload: &COLLECT_WATER_WIRE,
        variant: "CollectWater",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_seventeen_place_water => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 17,
        },
        payload: &PLACE_WATER_WIRE,
        variant: "PlaceWater",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_eighteen_equip_armor => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 18,
        },
        payload: &EQUIP_ARMOR_WIRE,
        variant: "EquipArmor",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_nineteen_toggle_door => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 19,
        },
        payload: &TOGGLE_DOOR_WIRE,
        variant: "ToggleDoor",
        reencode: Reencode::Bytes,
    }
    dispatch_client_play_twenty_sleep_bed => {
        key: PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 20,
        },
        payload: &SLEEP_BED_WIRE,
        variant: "SleepBed",
        reencode: Reencode::Bytes,
    }
    dispatch_server_login_zero_login_success => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Login,
            id: 0,
        },
        payload: &LOGIN_SUCCESS_WIRE,
        variant: "LoginSuccess",
        reencode: Reencode::Bytes,
    }
    dispatch_server_login_one_login_reject => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Login,
            id: 1,
        },
        payload: &LOGIN_REJECT_WIRE,
        variant: "LoginReject",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_zero_chunk_snapshot => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 0,
        },
        payload: &CHUNK_SNAPSHOT_WIRE,
        variant: "ChunkSnapshot",
        reencode: Reencode::Logical,
    }
    dispatch_server_play_one_block_changes => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 1,
        },
        payload: &BLOCK_CHANGES_WIRE,
        variant: "BlockChanges",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_two_forget_chunks => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 2,
        },
        payload: &FORGET_CHUNKS_WIRE,
        variant: "ForgetChunks",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_three_player_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 3,
        },
        payload: &PLAYER_STATE_WIRE,
        variant: "PlayerState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_four_command_rejected => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 4,
        },
        payload: &COMMAND_REJECTED_WIRE,
        variant: "CommandRejected",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_five_keep_alive => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 5,
        },
        payload: &KEEP_ALIVE_WIRE,
        variant: "KeepAlive",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_six_disconnect => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 6,
        },
        payload: &DISCONNECT_WIRE,
        variant: "Disconnect",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_seven_remote_player_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 7,
        },
        payload: &REMOTE_PLAYER_SPAWN_WIRE,
        variant: "RemotePlayerSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_eight_remote_player_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 8,
        },
        payload: &REMOTE_PLAYER_DESPAWN_WIRE,
        variant: "RemotePlayerDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_nine_remote_player_states => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 9,
        },
        payload: &REMOTE_PLAYER_STATES_WIRE,
        variant: "RemotePlayerStates",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_ten_inventory_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 10,
        },
        payload: &INVENTORY_STATE_WIRE,
        variant: "InventoryState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_eleven_item_drop_upserts => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 11,
        },
        payload: &ITEM_DROP_UPSERTS_WIRE,
        variant: "ItemDropUpserts",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twelve_item_drop_removes => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 12,
        },
        payload: &ITEM_DROP_REMOVES_WIRE,
        variant: "ItemDropRemoves",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirteen_furnace_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 13,
        },
        payload: &FURNACE_STATE_WIRE,
        variant: "FurnaceState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_fourteen_container_closed => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 14,
        },
        payload: &CONTAINER_CLOSED_WIRE,
        variant: "ContainerClosed",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_fifteen_chest_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 15,
        },
        payload: &CHEST_STATE_WIRE,
        variant: "ChestState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_sixteen_chat_event => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 16,
        },
        payload: &CHAT_EVENT_WIRE,
        variant: "ChatEvent",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_seventeen_companion_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 17,
        },
        payload: &COMPANION_SPAWN_WIRE,
        variant: "CompanionSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_eighteen_companion_states => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 18,
        },
        payload: &COMPANION_STATES_WIRE,
        variant: "CompanionStates",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_nineteen_companion_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 19,
        },
        payload: &COMPANION_DESPAWN_WIRE,
        variant: "CompanionDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_place_block_succeeded => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 20,
        },
        payload: &PLACE_BLOCK_SUCCEEDED_WIRE,
        variant: "PlaceBlockSucceeded",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_one_crafting_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 21,
        },
        payload: &CRAFTING_STATE_WIRE,
        variant: "CraftingState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_two_hostile_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 22,
        },
        payload: &HOSTILE_SPAWN_WIRE,
        variant: "HostileSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_three_hostile_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 23,
        },
        payload: &HOSTILE_STATE_WIRE,
        variant: "HostileState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_four_hostile_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 24,
        },
        payload: &HOSTILE_DESPAWN_WIRE,
        variant: "HostileDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_five_combat_hit => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 25,
        },
        payload: &COMBAT_HIT_WIRE,
        variant: "CombatHit",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_six_passive_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 26,
        },
        payload: &PASSIVE_SPAWN_WIRE,
        variant: "PassiveSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_seven_passive_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 27,
        },
        payload: &PASSIVE_STATE_WIRE,
        variant: "PassiveState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_eight_passive_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 28,
        },
        payload: &PASSIVE_DESPAWN_WIRE,
        variant: "PassiveDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_twenty_nine_projectile_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 29,
        },
        payload: &PROJECTILE_SPAWN_WIRE,
        variant: "ProjectileSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_projectile_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 30,
        },
        payload: &PROJECTILE_STATE_WIRE,
        variant: "ProjectileState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_one_projectile_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 31,
        },
        payload: &PROJECTILE_DESPAWN_WIRE,
        variant: "ProjectileDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_two_falling_block_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 32,
        },
        payload: &FALLING_BLOCK_SPAWN_WIRE,
        variant: "FallingBlockSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_three_falling_block_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 33,
        },
        payload: &FALLING_BLOCK_STATE_WIRE,
        variant: "FallingBlockState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_four_falling_block_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 34,
        },
        payload: &FALLING_BLOCK_DESPAWN_WIRE,
        variant: "FallingBlockDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_five_primed_tnt_spawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 35,
        },
        payload: &PRIMED_TNT_SPAWN_WIRE,
        variant: "PrimedTntSpawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_six_primed_tnt_state => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 36,
        },
        payload: &PRIMED_TNT_STATE_WIRE,
        variant: "PrimedTntState",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_seven_primed_tnt_despawn => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 37,
        },
        payload: &PRIMED_TNT_DESPAWN_WIRE,
        variant: "PrimedTntDespawn",
        reencode: Reencode::Bytes,
    }
    dispatch_server_play_thirty_eight_item_cooldown => {
        key: PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 38,
        },
        payload: &ITEM_COOLDOWN_WIRE,
        variant: "ItemCooldown",
        reencode: Reencode::Bytes,
    }
}

struct ExpectedKey {
    name: &'static str,
    key: PacketKey,
    variant: &'static str,
}

fn expected_registry() -> Vec<ExpectedKey> {
    vec![
        ExpectedKey {
            name: "dispatch_client_login_zero_login_start",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Login,
                id: 0,
            },
            variant: "LoginStart",
        },
        ExpectedKey {
            name: "dispatch_client_play_zero_player_input",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 0,
            },
            variant: "PlayerInput",
        },
        ExpectedKey {
            name: "dispatch_client_play_two_place_block",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 2,
            },
            variant: "PlaceBlock",
        },
        ExpectedKey {
            name: "dispatch_client_play_three_request_chunk_resync",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 3,
            },
            variant: "RequestChunkResync",
        },
        ExpectedKey {
            name: "dispatch_client_play_four_keep_alive_reply",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 4,
            },
            variant: "KeepAliveReply",
        },
        ExpectedKey {
            name: "dispatch_client_play_five_select_hotbar",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 5,
            },
            variant: "SelectHotbar",
        },
        ExpectedKey {
            name: "dispatch_client_play_six_move_inventory_stack",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 6,
            },
            variant: "MenuClick",
        },
        ExpectedKey {
            name: "dispatch_client_play_eight_open_container",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 8,
            },
            variant: "OpenContainer",
        },
        ExpectedKey {
            name: "dispatch_client_play_ten_close_container",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 10,
            },
            variant: "CloseContainer",
        },
        ExpectedKey {
            name: "dispatch_client_play_eleven_drop_selected_item",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 11,
            },
            variant: "DropSelectedItem",
        },
        ExpectedKey {
            name: "dispatch_client_play_twelve_chat_command",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 12,
            },
            variant: "ChatCommand",
        },
        ExpectedKey {
            name: "dispatch_client_play_thirteen_till_soil",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 13,
            },
            variant: "TillSoil",
        },
        ExpectedKey {
            name: "dispatch_client_play_fourteen_bone_meal",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 14,
            },
            variant: "BoneMeal",
        },
        ExpectedKey {
            name: "dispatch_client_play_sixteen_collect_water",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 16,
            },
            variant: "CollectWater",
        },
        ExpectedKey {
            name: "dispatch_client_play_seventeen_place_water",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 17,
            },
            variant: "PlaceWater",
        },
        ExpectedKey {
            name: "dispatch_client_play_eighteen_equip_armor",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 18,
            },
            variant: "EquipArmor",
        },
        ExpectedKey {
            name: "dispatch_client_play_nineteen_toggle_door",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 19,
            },
            variant: "ToggleDoor",
        },
        ExpectedKey {
            name: "dispatch_client_play_twenty_sleep_bed",
            key: PacketKey {
                direction: Direction::ClientToServer,
                state: State::Play,
                id: 20,
            },
            variant: "SleepBed",
        },
        ExpectedKey {
            name: "dispatch_server_login_zero_login_success",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Login,
                id: 0,
            },
            variant: "LoginSuccess",
        },
        ExpectedKey {
            name: "dispatch_server_login_one_login_reject",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Login,
                id: 1,
            },
            variant: "LoginReject",
        },
        ExpectedKey {
            name: "dispatch_server_play_zero_chunk_snapshot",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 0,
            },
            variant: "ChunkSnapshot",
        },
        ExpectedKey {
            name: "dispatch_server_play_one_block_changes",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 1,
            },
            variant: "BlockChanges",
        },
        ExpectedKey {
            name: "dispatch_server_play_two_forget_chunks",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 2,
            },
            variant: "ForgetChunks",
        },
        ExpectedKey {
            name: "dispatch_server_play_three_player_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 3,
            },
            variant: "PlayerState",
        },
        ExpectedKey {
            name: "dispatch_server_play_four_command_rejected",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 4,
            },
            variant: "CommandRejected",
        },
        ExpectedKey {
            name: "dispatch_server_play_five_keep_alive",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 5,
            },
            variant: "KeepAlive",
        },
        ExpectedKey {
            name: "dispatch_server_play_six_disconnect",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 6,
            },
            variant: "Disconnect",
        },
        ExpectedKey {
            name: "dispatch_server_play_seven_remote_player_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 7,
            },
            variant: "RemotePlayerSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_eight_remote_player_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 8,
            },
            variant: "RemotePlayerDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_nine_remote_player_states",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 9,
            },
            variant: "RemotePlayerStates",
        },
        ExpectedKey {
            name: "dispatch_server_play_ten_inventory_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 10,
            },
            variant: "InventoryState",
        },
        ExpectedKey {
            name: "dispatch_server_play_eleven_item_drop_upserts",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 11,
            },
            variant: "ItemDropUpserts",
        },
        ExpectedKey {
            name: "dispatch_server_play_twelve_item_drop_removes",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 12,
            },
            variant: "ItemDropRemoves",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirteen_furnace_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 13,
            },
            variant: "FurnaceState",
        },
        ExpectedKey {
            name: "dispatch_server_play_fourteen_container_closed",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 14,
            },
            variant: "ContainerClosed",
        },
        ExpectedKey {
            name: "dispatch_server_play_fifteen_chest_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 15,
            },
            variant: "ChestState",
        },
        ExpectedKey {
            name: "dispatch_server_play_sixteen_chat_event",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 16,
            },
            variant: "ChatEvent",
        },
        ExpectedKey {
            name: "dispatch_server_play_seventeen_companion_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 17,
            },
            variant: "CompanionSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_eighteen_companion_states",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 18,
            },
            variant: "CompanionStates",
        },
        ExpectedKey {
            name: "dispatch_server_play_nineteen_companion_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 19,
            },
            variant: "CompanionDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_place_block_succeeded",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 20,
            },
            variant: "PlaceBlockSucceeded",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_one_crafting_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 21,
            },
            variant: "CraftingState",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_two_hostile_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 22,
            },
            variant: "HostileSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_three_hostile_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 23,
            },
            variant: "HostileState",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_four_hostile_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 24,
            },
            variant: "HostileDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_five_combat_hit",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 25,
            },
            variant: "CombatHit",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_six_passive_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 26,
            },
            variant: "PassiveSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_seven_passive_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 27,
            },
            variant: "PassiveState",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_eight_passive_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 28,
            },
            variant: "PassiveDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_twenty_nine_projectile_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 29,
            },
            variant: "ProjectileSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_projectile_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 30,
            },
            variant: "ProjectileState",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_one_projectile_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 31,
            },
            variant: "ProjectileDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_two_falling_block_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 32,
            },
            variant: "FallingBlockSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_three_falling_block_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 33,
            },
            variant: "FallingBlockState",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_four_falling_block_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 34,
            },
            variant: "FallingBlockDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_five_primed_tnt_spawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 35,
            },
            variant: "PrimedTntSpawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_six_primed_tnt_state",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 36,
            },
            variant: "PrimedTntState",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_seven_primed_tnt_despawn",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 37,
            },
            variant: "PrimedTntDespawn",
        },
        ExpectedKey {
            name: "dispatch_server_play_thirty_eight_item_cooldown",
            key: PacketKey {
                direction: Direction::ServerToClient,
                state: State::Play,
                id: 38,
            },
            variant: "ItemCooldown",
        },
    ]
}

fn compare_registry(expected: &[ExpectedKey]) -> Result<(), String> {
    let mut problems: Vec<String> = Vec::new();
    for row in CASES {
        match expected.iter().find(|candidate| candidate.name == row.name) {
            None => problems.push(format!(
                "the expected key table dropped {} under {:?}",
                row.name, row.key
            )),
            Some(wanted) => {
                if wanted.key != row.key {
                    problems.push(format!(
                        "{}: the expected key {:?} is not the registry key {:?}",
                        row.name, wanted.key, row.key
                    ));
                }
                if wanted.variant != row.variant {
                    problems.push(format!(
                        "{}: the expected variant {} is not the registry variant {}",
                        row.name, wanted.variant, row.variant
                    ));
                }
            }
        }
    }
    for row in expected {
        if !CASES.iter().any(|candidate| candidate.name == row.name) {
            problems.push(format!(
                "the expected key table carries {} under {:?}, which no dispatched case names",
                row.name, row.key
            ));
        }
    }
    for (index, row) in expected.iter().enumerate() {
        if let Some(earlier) = expected[..index]
            .iter()
            .find(|candidate| candidate.key == row.key)
        {
            problems.push(format!(
                "the expected key table publishes {:?} twice, first as {} and again as {}",
                row.key, earlier.name, row.name
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

fn verify_registry(expected: &[ExpectedKey]) {
    compare_registry(expected).unwrap_or_else(|message| panic!("{message}"));
}

#[test]
fn registry_tables_cover_exactly_the_fifty_nine_keys() {
    let expected = expected_registry();
    assert_eq!(
        CASES.len(),
        59,
        "the dispatch table must carry one row per registered key"
    );
    assert_eq!(
        expected.len(),
        59,
        "the expected key table must carry one row per registered key"
    );
    let client = CASES
        .iter()
        .filter(|row| row.key.direction == Direction::ClientToServer)
        .count();
    let server = CASES
        .iter()
        .filter(|row| row.key.direction == Direction::ServerToClient)
        .count();
    assert_eq!(client, 18, "the registry publishes 18 client keys");
    assert_eq!(server, 41, "the registry publishes 41 server keys");
    verify_registry(&expected);
}

#[test]
fn registry_expected_table_dropping_one_key_fails_by_key() {
    let mut expected = expected_registry();
    expected.retain(|row| row.name != "dispatch_server_play_twenty_four_hostile_despawn");
    let message = compare_registry(&expected)
        .expect_err("a dropped key must be reported rather than accepted");
    assert!(
        message.contains("hostile_despawn"),
        "the rejection must name the dropped case: {message}"
    );
    assert!(
        message.contains("24"),
        "the rejection must name the dropped key: {message}"
    );
}

#[test]
fn registry_expected_table_duplicating_one_key_fails_by_key() {
    let mut expected = expected_registry();
    let duplicated = expected
        .iter()
        .find(|row| row.name == "dispatch_server_play_twenty_one_crafting_state")
        .expect("the crafting state case is registered");
    expected.push(ExpectedKey {
        name: duplicated.name,
        key: duplicated.key,
        variant: duplicated.variant,
    });
    let message =
        compare_registry(&expected).expect_err("a duplicated key must be reported, not counted");
    assert!(
        message.contains("crafting_state"),
        "the rejection must name the duplicated case: {message}"
    );
    assert!(
        message.contains("21"),
        "the rejection must name the duplicated key: {message}"
    );
}

#[test]
fn registry_expected_table_swapping_two_server_ids_fails_by_key() {
    let mut expected = expected_registry();
    let spawn = expected
        .iter()
        .position(|row| row.name == "dispatch_server_play_twenty_two_hostile_spawn")
        .expect("the hostile spawn case is registered");
    let state = expected
        .iter()
        .position(|row| row.name == "dispatch_server_play_twenty_three_hostile_state")
        .expect("the hostile state case is registered");
    let swapped_key = expected[spawn].key;
    let swapped_variant = expected[spawn].variant;
    expected[spawn].key = expected[state].key;
    expected[spawn].variant = expected[state].variant;
    expected[state].key = swapped_key;
    expected[state].variant = swapped_variant;
    let message =
        compare_registry(&expected).expect_err("a swapped key pair must be reported by key");
    assert!(
        message.contains("hostile_spawn") && message.contains("hostile_state"),
        "the rejection must name both swapped cases: {message}"
    );
    assert!(
        message.contains("22") && message.contains("23"),
        "the rejection must name both swapped keys: {message}"
    );
}

#[test]
fn registry_every_unregistered_key_is_unknown_packet() {
    let states = [State::Login, State::Play];
    assert_eq!(states.len(), 2, "the closed state set is Login and Play");
    let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
    for direction in [Direction::ClientToServer, Direction::ServerToClient] {
        for state in states {
            for id in 0u32..=u8::MAX as u32 {
                let key = PacketKey {
                    direction,
                    state,
                    id,
                };
                let outcome = match direction {
                    Direction::ClientToServer => {
                        decode_client(state, id, &PLAYER_INPUT_WIRE).map(|packet| packet.key())
                    }
                    Direction::ServerToClient => codec
                        .decode_server(state, id, &PLAYER_INPUT_WIRE)
                        .map(|packet| packet.key()),
                };
                match outcome {
                    Ok(dispatched) => {
                        assert_eq!(
                            dispatched, key,
                            "{key:?} dispatched {dispatched:?}: the dispatcher must answer \
                             the requested key"
                        );
                        assert!(
                            is_registered(&key),
                            "{key:?} dispatched but is not one of the 56 registered keys"
                        );
                    }
                    Err(error) => {
                        if !is_registered(&key) {
                            assert_eq!(
                                error,
                                ProtocolError::UnknownPacket,
                                "{key:?} is not registered, so the refusal must name the key"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn registry_refuses_reserved_and_unassigned_play_ids() {
    for key in [
        PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 1,
        },
        PacketKey {
            direction: Direction::ClientToServer,
            state: State::Play,
            id: 22,
        },
        PacketKey {
            direction: Direction::ServerToClient,
            state: State::Play,
            id: 39,
        },
    ] {
        let error = match key.direction {
            Direction::ClientToServer => {
                decode_client(key.state, key.id, &PLAYER_INPUT_WIRE).expect_err("an unassigned ID")
            }
            Direction::ServerToClient => {
                let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
                codec
                    .decode_server(key.state, key.id, &PLAYER_INPUT_WIRE)
                    .expect_err("an unassigned ID")
            }
        };
        assert_eq!(
            error,
            ProtocolError::UnknownPacket,
            "{key:?} must be refused as an unknown key before any field is read"
        );
    }
}

#[test]
fn registry_a_login_payload_under_a_play_id_is_refused() {
    let error = decode_client(State::Play, 0, &LOGIN_START_WIRE)
        .expect_err("a login payload is not a player input");
    assert_eq!(
        error,
        ProtocolError::InvalidEnum,
        "the login payload's jump byte is not a 0/1 flag"
    );
}

#[test]
fn registry_the_complete_key_resolves_a_direction_collision() {
    let client = decode_client(State::Login, 0, &LOGIN_START_WIRE)
        .expect("the reviewed login start decodes");
    assert_eq!(
        client.key(),
        PacketKey {
            direction: Direction::ClientToServer,
            state: State::Login,
            id: 0,
        }
    );
    assert_eq!(client_variant(&client), "LoginStart");

    let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
    let server = codec
        .decode_server(State::Login, 0, &LOGIN_SUCCESS_WIRE)
        .expect("the reviewed login success decodes");
    assert_eq!(
        server.key(),
        PacketKey {
            direction: Direction::ServerToClient,
            state: State::Login,
            id: 0,
        }
    );
    assert_eq!(server_variant(&server), "LoginSuccess");
}

#[test]
fn registry_refuses_a_payload_above_the_small_payload_ceiling() {
    let oversized = vec![0u8; MAX_SMALL_PAYLOAD_BYTES + 1];
    let error = decode_client(State::Play, 0, &oversized)
        .expect_err("a payload above the ceiling is refused before any field is read");
    assert_eq!(error, ProtocolError::Allocation);

    let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
    let error = codec
        .decode_server(State::Play, 5, &oversized)
        .expect_err("a payload above the ceiling is refused before any field is read");
    assert_eq!(error, ProtocolError::Allocation);
}

#[test]
fn registry_the_snapshot_family_is_not_bounded_by_the_small_payload_ceiling() {
    let oversized = vec![0u8; MAX_SMALL_PAYLOAD_BYTES + 1];
    let mut codec = ProtocolCodec::new().expect("one owned snapshot context");
    let error = codec
        .decode_server(State::Play, 0, &oversized)
        .expect_err("an all-zero envelope is not a snapshot");
    assert_eq!(
        error,
        ProtocolError::Truncated,
        "the compressed family's own envelope boundary answers, not the small ceiling"
    );
}
