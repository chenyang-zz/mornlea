use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;

pub const COMBAT_TARGET_PLAYER: u8 = 1;
pub const COMBAT_TARGET_HOSTILE: u8 = 2;
pub const COMBAT_TARGET_PASSIVE: u8 = 3;

pub const MAX_HEALTH: u8 = 20;

const COMBAT_HIT_WIRE_BYTES: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CombatHit {
    pub server_tick: u64,
    pub damage: u8,
    pub target_kind: u8,
}

impl CombatHit {
    pub const PACKET_ID: u32 = 25;

    pub fn new(server_tick: u64, damage: u8, target_kind: u8) -> Result<Self, ProtocolError> {
        let hit = Self {
            server_tick,
            damage,
            target_kind,
        };
        hit.valid()?;
        Ok(hit)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.server_tick == 0 || self.damage == 0 || self.damage > MAX_HEALTH {
            return Err(ProtocolError::InvalidRange);
        }
        if !(COMBAT_TARGET_PLAYER..=COMBAT_TARGET_PASSIVE).contains(&self.target_kind) {
            return Err(ProtocolError::InvalidEnum);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(COMBAT_HIT_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u8(self.damage);
            writer.u8(self.target_kind);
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
        let server_tick = decoder.u64()?;
        let damage = decoder.u8()?;
        let target_kind = decoder.u8()?;
        decoder.done()?;
        Self::new(server_tick, damage, target_kind)
    }
}
