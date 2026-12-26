use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::player::id::{self, PlayerId};

const DESPAWN_WIRE_BYTES: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemotePlayerDespawn {
    pub player: PlayerId,
}

impl RemotePlayerDespawn {
    pub const PACKET_ID: u32 = 8;

    pub fn new(player: PlayerId) -> Self {
        Self { player }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(DESPAWN_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.player.bytes());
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
        let player = id::read(&mut decoder)?;
        decoder.done()?;
        Ok(Self::new(player))
    }
}
