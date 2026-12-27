use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use domain::LookAngles;

const PLAYER_INPUT_WIRE_BYTES: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerInput {
    pub sequence: u64,
    pub move_x: i8,
    pub move_z: i8,
    pub jump: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub mining: bool,
    pub eating: bool,
    pub sprinting: bool,
    pub sneaking: bool,
}

impl PlayerInput {
    pub const PACKET_ID: u32 = 0;

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sequence: u64,
        move_x: i8,
        move_z: i8,
        jump: bool,
        yaw: f32,
        pitch: f32,
        mining: bool,
        eating: bool,
        sprinting: bool,
        sneaking: bool,
    ) -> Result<Self, ProtocolError> {
        let input = Self {
            sequence,
            move_x,
            move_z,
            jump,
            yaw,
            pitch,
            mining,
            eating,
            sprinting,
            sneaking,
        };
        input.valid()?;
        Ok(input)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        LookAngles::try_new(self.yaw, self.pitch).map_err(|_| ProtocolError::InvalidFloat)?;
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(PLAYER_INPUT_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
            writer.i8(self.move_x);
            writer.i8(self.move_z);
            writer.boolean(self.jump);
            writer.f32(self.yaw);
            writer.f32(self.pitch);
            writer.boolean(self.mining);
            writer.boolean(self.eating);
            writer.boolean(self.sprinting);
            writer.boolean(self.sneaking);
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
        let sequence = decoder.u64()?;
        let move_x = decoder.i8()?;
        let move_z = decoder.i8()?;
        let jump = decoder.boolean()?;
        let yaw = decoder.f32()?;
        let pitch = decoder.f32()?;
        let mining = decoder.boolean()?;
        let eating = decoder.boolean()?;
        let sprinting = decoder.boolean()?;
        let sneaking = decoder.boolean()?;
        decoder.done()?;
        Self::new(
            sequence, move_x, move_z, jump, yaw, pitch, mining, eating, sprinting, sneaking,
        )
    }
}
