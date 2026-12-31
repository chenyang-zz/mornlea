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
use crate::falling_block::{FallingBlockDespawn, FallingBlockSpawn, FallingBlockState};
use crate::forget_chunks::ForgetChunks;
use crate::hostile::{HostileDespawn, HostileSpawn, HostileState};
use crate::inventory_state::InventoryState;
use crate::item_cooldown::ItemCooldown;
use crate::item_drop::{ItemDropRemoves, ItemDropUpserts};
use crate::keep_alive::{KeepAlive, KeepAliveReply};
use crate::login::{
    InboundLoginStart, LoginReject, LoginStart, LoginSuccess, MAX_SMALL_PAYLOAD_BYTES,
};
use crate::menu_click::MenuClick;
use crate::passive::{PassiveDespawn, PassiveSpawn, PassiveState};
use crate::place::{PlaceBlock, PlaceBlockSucceeded, PlaceWater};
use crate::player::{PlayerInput, PlayerState};
use crate::primed_tnt::{PrimedTntDespawn, PrimedTntSpawn, PrimedTntState};
use crate::projectile::{ProjectileDespawn, ProjectileSpawn, ProjectileState};
use crate::remote_player::{RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerStates};
use crate::request_chunk_resync::RequestChunkResync;
use crate::select_hotbar::SelectHotbar;
use crate::sleep_bed::SleepBed;
use crate::till_soil::TillSoil;
use crate::toggle_door::ToggleDoor;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ClientToServer,
    ServerToClient,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Login,
    Play,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PacketKey {
    pub direction: Direction,
    pub state: State,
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
    Play => MenuClick,
    Play => OpenContainer,
    Play => CloseContainer,
    Play => DropSelectedItem,
    Play => ChatCommand,
    Play => TillSoil,
    Play => BoneMeal,
    Play => CollectWater,
    Play => PlaceWater,
    Play => EquipArmor,
    Play => ToggleDoor,
    Play => SleepBed,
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
    Play => FallingBlockSpawn,
    Play => FallingBlockState,
    Play => FallingBlockDespawn,
    Play => PrimedTntSpawn,
    Play => PrimedTntState,
    Play => PrimedTntDespawn,
    Play => ItemCooldown,
}
