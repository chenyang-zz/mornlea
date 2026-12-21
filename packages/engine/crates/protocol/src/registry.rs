//! The packet registry. Direction and connection state scope each numeric ID.
//! LoginStart stays raw until admission. Only snapshots use the session codec.

use crate::block::BlockChanges;
use crate::bone_meal::BoneMeal;
use crate::chat::{ChatCommand, ChatEvent};
use crate::chunk_snapshot::ChunkSnapshot;
use crate::codec::ProtocolCodec;
use crate::collect_water::CollectWater;
use crate::combat_hit::CombatHit;
use crate::command_rejected::CommandRejected;
use crate::companion::{CompanionDespawn, CompanionSpawn, CompanionStates};
use crate::container::{ChestState, CloseContainer, ContainerClosed, FurnaceState, OpenContainer};
use crate::crafting_state::CraftingState;
use crate::disconnect::Disconnect;
use crate::drop_selected_item::DropSelectedItem;
use crate::equip_armor::EquipArmor;
use crate::error::ProtocolError;
use crate::forget_chunks::ForgetChunks;
use crate::hostile::{HostileDespawn, HostileSpawn, HostileState};
use crate::inventory_state::InventoryState;
use crate::item_drop::{ItemDropRemoves, ItemDropUpserts};
use crate::keep_alive::{KeepAlive, KeepAliveReply};
use crate::login::{
    InboundLoginStart, LoginReject, LoginStart, LoginSuccess, MAX_SMALL_PAYLOAD_BYTES,
};
use crate::passive::{PassiveDespawn, PassiveSpawn, PassiveState};
use crate::place::{PlaceBlock, PlaceBlockSucceeded, PlaceWater};
use crate::player::{PlayerInput, PlayerState};
use crate::projectile::{ProjectileDespawn, ProjectileSpawn, ProjectileState};
use crate::remote_player::{RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerStates};
use crate::request_chunk_resync::RequestChunkResync;
use crate::select_hotbar::SelectHotbar;
use crate::stack_move::{
    DropStack, MoveContainerStack, MoveCraftingStack, MoveInventoryStack, MoveStackPartial,
    QuickMoveStack,
};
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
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
