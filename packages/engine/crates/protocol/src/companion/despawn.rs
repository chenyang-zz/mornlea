use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::entity_id::{self, CompanionId};
use crate::error::ProtocolError;

const COMPANION_DESPAWN_MAX_WIRE_BYTES: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompanionDespawn {
    pub companion: CompanionId,
}

impl CompanionDespawn {
    pub const PACKET_ID: u32 = 19;

    pub fn new(companion: CompanionId) -> Self {
        Self { companion }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(COMPANION_DESPAWN_MAX_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.companion.bytes());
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
        if payload.len() > COMPANION_DESPAWN_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let companion = entity_id::read(&mut decoder)?;
        decoder.done()?;
        Ok(Self::new(companion))
    }
}
