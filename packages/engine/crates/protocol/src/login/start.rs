use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::player::id::{self, PlayerId};
use crate::varint::canonical_uvarint_length;
use domain::{DisplayName, trim_pinned_whitespace};

const DISPLAY_NAME_MAX_BYTES: usize = 128;
const DISPLAY_NAME_MAX_RUNES: usize = 32;

pub const MAX_SMALL_PAYLOAD_BYTES: usize = 64 * 1024;

pub const LOGIN_VIEW_DISTANCE_MIN: u8 = 2;
pub const LOGIN_VIEW_DISTANCE_MAX: u8 = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoginStart {
    pub player_id: PlayerId,
    pub display_name: String,
    pub view_distance: u8,
}

impl LoginStart {
    pub const PACKET_ID: u32 = 0;

    pub fn new(
        player_id: PlayerId,
        display_name: impl Into<String>,
        view_distance: u8,
    ) -> Result<Self, ProtocolError> {
        let display_name = display_name.into();
        let start = Self {
            player_id,
            display_name,
            view_distance,
        };
        start.validate()?;
        Ok(start)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if !valid_display_name(&self.display_name) {
            return Err(ProtocolError::InvalidString);
        }
        if !(LOGIN_VIEW_DISTANCE_MIN..=LOGIN_VIEW_DISTANCE_MAX).contains(&self.view_distance) {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        let name_len = self.display_name.len();
        let prefix = canonical_uvarint_length(
            u32::try_from(name_len).map_err(|_| ProtocolError::Allocation)?,
        );
        self.player_id
            .bytes()
            .len()
            .checked_add(prefix)
            .and_then(|length| length.checked_add(name_len))
            .and_then(|length| length.checked_add(1))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.player_id.bytes());
            writer.uvarint(self.display_name.len() as u32);
            writer.bytes(self.display_name.as_bytes());
            writer.u8(self.view_distance);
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
        let display_name = decoder.string(DISPLAY_NAME_MAX_BYTES, DISPLAY_NAME_MAX_RUNES)?;
        let view_distance = decoder.u8()?;
        decoder.done()?;
        Self::new(player_id, display_name, view_distance)
    }

    /// Structurally decodes an inbound login start without running `admit_login` checks.
    pub fn decode_inbound(payload: &[u8]) -> Result<InboundLoginStart, ProtocolError> {
        if payload.len() > MAX_SMALL_PAYLOAD_BYTES {
            return Err(ProtocolError::Allocation);
        }
        let mut decoder = ByteDecoder::new(payload);
        let player_id = decoder.bytes::<16>()?;
        let display_name = decoder.string(MAX_SMALL_PAYLOAD_BYTES, MAX_SMALL_PAYLOAD_BYTES)?;
        let view_distance = decoder.u8()?;
        decoder.done()?;
        Ok(InboundLoginStart {
            player_id,
            display_name,
            view_distance,
        })
    }
}

/// Structurally decoded login start retaining raw peer fields prior to `admit_login`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InboundLoginStart {
    player_id: [u8; 16],
    display_name: String,
    view_distance: u8,
}

impl InboundLoginStart {
    pub fn player_id(&self) -> &[u8; 16] {
        &self.player_id
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn view_distance(&self) -> u8 {
        self.view_distance
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        let prefix = canonical_uvarint_length(
            u32::try_from(self.display_name.len()).map_err(|_| ProtocolError::Allocation)?,
        );
        self.player_id
            .len()
            .checked_add(prefix)
            .and_then(|length| length.checked_add(self.display_name.len()))
            .and_then(|length| length.checked_add(1))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.bytes(&self.player_id);
            let prefix = u32::try_from(self.display_name.len())
                .expect("the display name length already fitted the prefix");
            writer.uvarint(prefix);
            writer.bytes(self.display_name.as_bytes());
            writer.u8(self.view_distance);
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }
}

fn valid_display_name(name: &str) -> bool {
    if name.len() > DISPLAY_NAME_MAX_BYTES {
        return false;
    }
    DisplayName::try_from_canonical(trim_pinned_whitespace(name).to_owned()).is_ok()
}
