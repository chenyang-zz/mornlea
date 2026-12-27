use crate::batch::{UvarintCountBatch, strictly_increasing_ids};
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::player::id::{self, PlayerId};
use crate::varint::canonical_uvarint_length;
use domain::Dimension;

pub const MAX_REMOTE_PLAYER_STATES: u32 = 7;

pub const REMOTE_PLAYER_STATE_WIRE_BYTES: usize = 16 + 4 + 12 + 4 + 4 + 1;

pub const REMOTE_PLAYER_STATES_MAX_WIRE_BYTES: usize =
    8 + 1 + MAX_REMOTE_PLAYER_STATES as usize * REMOTE_PLAYER_STATE_WIRE_BYTES;

const BATCH_TICK_WIRE_BYTES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemotePlayerState {
    pub player_id: PlayerId,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub reset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemotePlayerStates {
    pub server_tick: u64,
    pub players: Vec<RemotePlayerState>,
}

impl RemotePlayerStates {
    pub const PACKET_ID: u32 = 9;

    pub fn new(server_tick: u64, players: Vec<RemotePlayerState>) -> Result<Self, ProtocolError> {
        let states = Self {
            server_tick,
            players,
        };
        states.valid()?;
        Ok(states)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.players.is_empty() || self.players.len() > MAX_REMOTE_PLAYER_STATES as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut ids = Vec::with_capacity(self.players.len());
        for record in &self.players {
            Self::record_valid(record)?;
            ids.push(record.player_id.bytes());
        }
        if !strictly_increasing_ids(&ids) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    fn record_valid(record: &RemotePlayerState) -> Result<(), ProtocolError> {
        if !record.position.iter().all(|value| value.is_finite())
            || !record.yaw.is_finite()
            || !record.pitch.is_finite()
        {
            return Err(ProtocolError::InvalidFloat);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let count = self.players.len();
        let records = count
            .checked_mul(REMOTE_PLAYER_STATE_WIRE_BYTES)
            .ok_or(ProtocolError::Allocation)?;
        BATCH_TICK_WIRE_BYTES
            .checked_add(canonical_uvarint_length(count as u32))
            .and_then(|length| length.checked_add(records))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.uvarint(self.players.len() as u32);
            for player in &self.players {
                writer.bytes(&player.player_id.bytes());
                writer.i32(i32::from(player.dimension.get()));
                for value in player.position {
                    writer.f32(value);
                }
                writer.f32(player.yaw);
                writer.f32(player.pitch);
                writer.boolean(player.reset);
            }
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        if payload.len() > REMOTE_PLAYER_STATES_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let batch = UvarintCountBatch::read(&mut decoder, MAX_REMOTE_PLAYER_STATES)?;
        batch.require_minimum_records(&decoder, REMOTE_PLAYER_STATE_WIRE_BYTES)?;
        let mut players = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let player_id = id::read(&mut decoder)?;
            let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
                .map_err(|_| ProtocolError::InvalidEnum)?;
            let mut position = [0f32; 3];
            for value in &mut position {
                *value = decoder.f32()?;
            }
            let yaw = decoder.f32()?;
            let pitch = decoder.f32()?;
            let reset = decoder.boolean()?;
            players.push(RemotePlayerState {
                player_id,
                dimension,
                position,
                yaw,
                pitch,
                reset,
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, players)
    }
}
