//! The v45 packet registry. Direction and connection state scope each numeric ID.
//! Negotiation records stay raw until admission. Only snapshots use the session codec.

use crate::block_changes::BlockChanges;
use crate::bone_meal::BoneMeal;
use crate::chat_command::ChatCommand;
use crate::chat_event::ChatEvent;
use crate::chest_state::ChestState;
use crate::chunk_snapshot::ChunkSnapshot;
use crate::client_hello::{ClientHello, InboundHello};
use crate::close_container::CloseContainer;
use crate::codec::ProtocolCodec;
use crate::collect_water::CollectWater;
use crate::combat_hit::CombatHit;
use crate::command_rejected::CommandRejected;
use crate::companion_despawn::CompanionDespawn;
use crate::companion_spawn::CompanionSpawn;
use crate::companion_states::CompanionStates;
use crate::container_closed::ContainerClosed;
use crate::crafting_state::CraftingState;
use crate::disconnect::Disconnect;
use crate::drop_selected_item::DropSelectedItem;
use crate::equip_armor::EquipArmor;
use crate::error::ProtocolError;
use crate::forget_chunks::ForgetChunks;
use crate::furnace_state::FurnaceState;
use crate::handshake_reject::HandshakeReject;
use crate::hostile_despawn::HostileDespawn;
use crate::hostile_spawn::HostileSpawn;
use crate::hostile_state::HostileState;
use crate::inventory_state::InventoryState;
use crate::item_drop_removes::ItemDropRemoves;
use crate::item_drop_upserts::ItemDropUpserts;
use crate::keep_alive::KeepAlive;
use crate::keep_alive_reply::KeepAliveReply;
use crate::login_reject::LoginReject;
use crate::login_start::{InboundLoginStart, LoginStart, MAX_SMALL_PAYLOAD_BYTES};
use crate::login_success::LoginSuccess;
use crate::move_container_stack::MoveContainerStack;
use crate::move_crafting_stack::MoveCraftingStack;
use crate::move_inventory_stack::MoveInventoryStack;
use crate::move_stack_partial::{DropStack, MoveStackPartial, QuickMoveStack};
use crate::open_container::OpenContainer;
use crate::passive_despawn::PassiveDespawn;
use crate::passive_spawn::PassiveSpawn;
use crate::passive_state::PassiveState;
use crate::place_block::PlaceBlock;
use crate::place_block_succeeded::PlaceBlockSucceeded;
use crate::place_water::PlaceWater;
use crate::player_input::PlayerInput;
use crate::player_state::PlayerState;
use crate::projectile_despawn::ProjectileDespawn;
use crate::projectile_spawn::ProjectileSpawn;
use crate::projectile_state::ProjectileState;
use crate::remote_player_despawn::RemotePlayerDespawn;
use crate::remote_player_spawn::RemotePlayerSpawn;
use crate::remote_player_states::RemotePlayerStates;
use crate::request_chunk_resync::RequestChunkResync;
use crate::select_hotbar::SelectHotbar;
use crate::server_hello::ServerHello;
use crate::take_crafting_output::TakeCraftingOutput;
use crate::till_soil::TillSoil;

/// Which side of the connection publishes a packet.
///
/// The direction is part of the key rather than a property of the packet,
/// because the same numeric ID names different records in the two directions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// The client publishes the record to the server.
    ClientToServer,
    /// The server publishes the record to the client.
    ServerToClient,
}

/// The connection phase a packet belongs to.
///
/// The three states are the closed Go set. A peer cannot name a fourth phase,
/// so an unknown state byte is a Go-side refusal this crate makes
/// unrepresentable rather than a variant it has to reject.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// Version negotiation, before any identity is known.
    Handshake,
    /// Identity and view-distance admission.
    Login,
    /// Steady-state play traffic.
    Play,
}

/// The complete three-part key that identifies one packet family.
///
/// Direction, state and ID are all required: the ID alone is ambiguous across
/// the other two, which is why a per-struct packet ID cannot serve as the
/// registry key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PacketKey {
    /// The side that publishes the record.
    pub direction: Direction,
    /// The connection phase the record belongs to.
    pub state: State,
    /// The frozen numeric ID inside that direction and state.
    pub id: u32,
}

fn check_small_payload(payload: &[u8]) -> Result<(), ProtocolError> {
    if payload.len() > MAX_SMALL_PAYLOAD_BYTES {
        return Err(ProtocolError::Allocation);
    }
    Ok(())
}

macro_rules! packet_types {
    ($packet:ident, $direction:ident, $($state:ident => $variant:ident($body:ident),)+) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum $packet {
            $($variant($body),)+
        }

        impl $packet {
            pub fn key(&self) -> PacketKey {
                let (state, id) = match self {
                    $(Self::$variant(_) => (State::$state, $variant::PACKET_ID),)+
                };
                PacketKey { direction: Direction::$direction, state, id }
            }
        }
    };
}

macro_rules! client_packets {
    (
        inbound { $($phase:ident => $request:ident($raw:ident),)+ }
        $($state:ident => $packet:ident,)+
    ) => {
        packet_types!(ClientPacket, ClientToServer,
            $($phase => $request($raw),)+
            $($state => $packet($packet),)+
        );

        #[deny(unreachable_patterns)]
        pub fn decode_client(state: State, id: u32, payload: &[u8]) -> Result<ClientPacket, ProtocolError> {
            check_small_payload(payload)?;
            match (state, id) {
                $((State::$phase, $request::PACKET_ID) => $request::decode_inbound(payload).map(ClientPacket::$request),)+
                $((State::$state, $packet::PACKET_ID) => $packet::decode(payload).map(ClientPacket::$packet),)+
                _ => Err(ProtocolError::UnknownPacket),
            }
        }

        pub fn encode_client_into(packet: &ClientPacket, dst: &mut [u8]) -> Result<usize, ProtocolError> {
            match packet {
                $(ClientPacket::$request(body) => body.encode_into(dst),)+
                $(ClientPacket::$packet(body) => body.encode_into(dst),)+
            }
        }
    };
}

macro_rules! server_packets {
    (
        snapshot { $phase:ident => $snapshot:ident }
        $($state:ident => $packet:ident,)+
    ) => {
        packet_types!(ServerPacket, ServerToClient,
            $phase => $snapshot($snapshot),
            $($state => $packet($packet),)+
        );

        impl ProtocolCodec {
            #[deny(unreachable_patterns)]
            pub fn decode_server(
                &mut self, state: State, id: u32, payload: &[u8],
            ) -> Result<ServerPacket, ProtocolError> {
                if (state, id) != (State::$phase, $snapshot::PACKET_ID) {
                    check_small_payload(payload)?;
                }
                match (state, id) {
                    (State::$phase, $snapshot::PACKET_ID) => self.decode_snapshot(payload).map(ServerPacket::$snapshot),
                    $((State::$state, $packet::PACKET_ID) => $packet::decode(payload).map(ServerPacket::$packet),)+
                    _ => Err(ProtocolError::UnknownPacket),
                }
            }

            pub fn encode_server_into(
                &mut self, packet: &ServerPacket, dst: &mut [u8],
            ) -> Result<usize, ProtocolError> {
                match packet {
                    ServerPacket::$snapshot(body) => self.encode_snapshot_into(body, dst),
                    $(ServerPacket::$packet(body) => body.encode_into(dst),)+
                }
            }
        }
    };
}

client_packets! {
    inbound {
        Handshake => ClientHello(InboundHello),
        Login => LoginStart(InboundLoginStart),
    }
    Play => PlayerInput,
    Play => PlaceBlock,
    Play => RequestChunkResync,
    Play => KeepAliveReply,
    Play => SelectHotbar,
    Play => MoveInventoryStack,
    Play => MoveCraftingStack,
    Play => OpenContainer,
    Play => MoveContainerStack,
    Play => CloseContainer,
    Play => DropSelectedItem,
    Play => ChatCommand,
    Play => TillSoil,
    Play => BoneMeal,
    Play => TakeCraftingOutput,
    Play => CollectWater,
    Play => PlaceWater,
    Play => EquipArmor,
    Play => MoveStackPartial,
    Play => QuickMoveStack,
    Play => DropStack,
}

server_packets! {
    snapshot { Play => ChunkSnapshot }
    Handshake => ServerHello,
    Handshake => HandshakeReject,
    Login => LoginSuccess,
    Login => LoginReject,
    Play => BlockChanges,
    Play => ForgetChunks,
    Play => PlayerState,
    Play => CommandRejected,
    Play => KeepAlive,
    Play => Disconnect,
    Play => RemotePlayerSpawn,
    Play => RemotePlayerDespawn,
    Play => RemotePlayerStates,
    Play => InventoryState,
    Play => ItemDropUpserts,
    Play => ItemDropRemoves,
    Play => FurnaceState,
    Play => ContainerClosed,
    Play => ChestState,
    Play => ChatEvent,
    Play => CompanionSpawn,
    Play => CompanionStates,
    Play => CompanionDespawn,
    Play => PlaceBlockSucceeded,
    Play => CraftingState,
    Play => HostileSpawn,
    Play => HostileState,
    Play => HostileDespawn,
    Play => CombatHit,
    Play => PassiveSpawn,
    Play => PassiveState,
    Play => PassiveDespawn,
    Play => ProjectileSpawn,
    Play => ProjectileState,
    Play => ProjectileDespawn,
}
