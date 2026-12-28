use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::player::id::{self, PlayerId};
use domain::WorldPreset;

const LOGIN_SUCCESS_WIRE_BYTES: usize = 25;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoginSuccess {
    pub player_id: PlayerId,
    pub world_seed: u64,
    pub world_preset: WorldPreset,
}

impl LoginSuccess {
    pub const PACKET_ID: u32 = 0;

    pub fn new(player_id: PlayerId, world_seed: u64) -> Self {
        Self {
            player_id,
            world_seed,
            world_preset: WorldPreset::Default,
        }
    }

    pub fn with_world_preset(mut self, world_preset: WorldPreset) -> Self {
        self.world_preset = world_preset;
        self
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        Ok(LOGIN_SUCCESS_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.player_id.bytes());
            writer.u64(self.world_seed);
            writer.u8(self.world_preset.id());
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
        let player_id = id::read(&mut decoder)?;
        let world_seed = decoder.u64()?;
        let preset_id = decoder.u8()?;
        let world_preset = WorldPreset::from_id(preset_id).ok_or(ProtocolError::InvalidEnum)?;
        decoder.done()?;
        Ok(Self::new(player_id, world_seed).with_world_preset(world_preset))
    }
}
