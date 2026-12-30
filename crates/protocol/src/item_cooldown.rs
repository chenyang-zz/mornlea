use crate::bytes::{ByteDecoder, publish_packet};
use crate::error::ProtocolError;
use domain::{CooldownGroup, MAX_COOLDOWN_TICKS, ResourceId, item_stack_limit};

pub const COOLDOWN_GROUP_ITEM: u8 = 0;
pub const COOLDOWN_GROUP_NAMED: u8 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemCooldown {
    pub group: CooldownGroup,
    pub duration_ticks: u32,
}

impl ItemCooldown {
    pub const PACKET_ID: u32 = 38;

    pub fn new(group: CooldownGroup, duration_ticks: u32) -> Result<Self, ProtocolError> {
        let packet = Self {
            group,
            duration_ticks,
        };
        packet.validate()?;
        Ok(packet)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.duration_ticks > MAX_COOLDOWN_TICKS {
            return Err(ProtocolError::InvalidRange);
        }
        if let CooldownGroup::Item(item) = self.group {
            if item_stack_limit(item).is_none() {
                return Err(ProtocolError::InvalidEnum);
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        let body = match &self.group {
            CooldownGroup::Item(_) => 2,
            CooldownGroup::Named(id) => 1 + id.as_str().len(),
        };
        Ok(1 + body + 4)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            match &self.group {
                CooldownGroup::Item(item) => {
                    writer.u8(COOLDOWN_GROUP_ITEM);
                    writer.u16(*item);
                }
                CooldownGroup::Named(id) => {
                    let raw = id.as_str().as_bytes();
                    writer.u8(COOLDOWN_GROUP_NAMED);
                    writer.u8(raw.len() as u8);
                    writer.bytes(raw);
                }
            }
            writer.u32(self.duration_ticks);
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
        let group = match decoder.u8()? {
            COOLDOWN_GROUP_ITEM => {
                let item = decoder.u16()?;
                CooldownGroup::try_item(item).map_err(|_| ProtocolError::InvalidEnum)?
            }
            COOLDOWN_GROUP_NAMED => {
                let len = usize::from(decoder.u8()?);
                let raw = decoder.take(len)?;
                let text = std::str::from_utf8(raw).map_err(|_| ProtocolError::InvalidString)?;
                let id = ResourceId::try_new(text).map_err(|_| ProtocolError::InvalidString)?;
                CooldownGroup::Named(id)
            }
            _ => return Err(ProtocolError::InvalidEnum),
        };
        let duration_ticks = decoder.u32()?;
        decoder.done()?;
        Self::new(group, duration_ticks)
    }
}
