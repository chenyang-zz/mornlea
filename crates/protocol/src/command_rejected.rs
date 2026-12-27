use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use domain::RejectReason;

pub const REJECT_INVALID_RAY: u8 = 1;
pub const REJECT_NO_TARGET: u8 = 2;
pub const REJECT_CHUNK_NOT_READY: u8 = 3;
pub const REJECT_PROTECTED_BLOCK: u8 = 4;
pub const REJECT_INVALID_BLOCK: u8 = 5;
pub const REJECT_OCCUPIED: u8 = 6;
pub const REJECT_INVALID_INPUT: u8 = 7;
pub const REJECT_PLAYER_NOT_READY: u8 = 8;
pub const REJECT_INVALID_SLOT: u8 = 9;
pub const REJECT_HOTBAR_FULL: u8 = 10;
pub const REJECT_DROP_CAPACITY: u8 = 11;
pub const REJECT_CONTAINER_CAPACITY: u8 = 12;
pub const REJECT_NOT_FLUID_SOURCE: u8 = 13;
pub const REJECT_BUCKET_MISMATCH: u8 = 14;
pub const REJECT_NOT_ARMOR: u8 = 15;

fn valid_reject_reason(reason: u8) -> bool {
    (REJECT_INVALID_RAY..=REJECT_NOT_ARMOR).contains(&reason)
}

pub fn reject_reason_to_wire(reason: RejectReason) -> Result<u8, ProtocolError> {
    Ok(match reason {
        RejectReason::InvalidRay => REJECT_INVALID_RAY,
        RejectReason::NoTarget => REJECT_NO_TARGET,
        RejectReason::ChunkNotReady => REJECT_CHUNK_NOT_READY,
        RejectReason::ProtectedBlock => REJECT_PROTECTED_BLOCK,
        RejectReason::InvalidBlock => REJECT_INVALID_BLOCK,
        RejectReason::Occupied => REJECT_OCCUPIED,
        RejectReason::InvalidInput => REJECT_INVALID_INPUT,
        RejectReason::PlayerNotReady => REJECT_PLAYER_NOT_READY,
        RejectReason::InvalidSlot => REJECT_INVALID_SLOT,
        RejectReason::HotbarFull => REJECT_HOTBAR_FULL,
        RejectReason::DropCapacity => REJECT_DROP_CAPACITY,
        RejectReason::ContainerCapacity => REJECT_CONTAINER_CAPACITY,
        RejectReason::NotFluidSource => REJECT_NOT_FLUID_SOURCE,
        RejectReason::BucketMismatch => REJECT_BUCKET_MISMATCH,
        RejectReason::NotArmor => REJECT_NOT_ARMOR,
    })
}

pub fn reject_reason_from_wire(reason: u8) -> Result<RejectReason, ProtocolError> {
    match reason {
        REJECT_INVALID_RAY => Ok(RejectReason::InvalidRay),
        REJECT_NO_TARGET => Ok(RejectReason::NoTarget),
        REJECT_CHUNK_NOT_READY => Ok(RejectReason::ChunkNotReady),
        REJECT_PROTECTED_BLOCK => Ok(RejectReason::ProtectedBlock),
        REJECT_INVALID_BLOCK => Ok(RejectReason::InvalidBlock),
        REJECT_OCCUPIED => Ok(RejectReason::Occupied),
        REJECT_INVALID_INPUT => Ok(RejectReason::InvalidInput),
        REJECT_PLAYER_NOT_READY => Ok(RejectReason::PlayerNotReady),
        REJECT_INVALID_SLOT => Ok(RejectReason::InvalidSlot),
        REJECT_HOTBAR_FULL => Ok(RejectReason::HotbarFull),
        REJECT_DROP_CAPACITY => Ok(RejectReason::DropCapacity),
        REJECT_CONTAINER_CAPACITY => Ok(RejectReason::ContainerCapacity),
        REJECT_NOT_FLUID_SOURCE => Ok(RejectReason::NotFluidSource),
        REJECT_BUCKET_MISMATCH => Ok(RejectReason::BucketMismatch),
        REJECT_NOT_ARMOR => Ok(RejectReason::NotArmor),
        _ => Err(ProtocolError::InvalidEnum),
    }
}

const COMMAND_REJECTED_WIRE_BYTES: usize = 9;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandRejected {
    pub sequence: u64,
    pub reason: u8,
}

impl CommandRejected {
    pub const PACKET_ID: u32 = 4;

    pub fn new(sequence: u64, reason: u8) -> Result<Self, ProtocolError> {
        let rejection = Self { sequence, reason };
        rejection.valid()?;
        Ok(rejection)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if !valid_reject_reason(self.reason) {
            return Err(ProtocolError::InvalidEnum);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        Ok(COMMAND_REJECTED_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.sequence);
            writer.u8(self.reason);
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
        let reason = decoder.u8()?;
        decoder.done()?;
        Self::new(sequence, reason)
    }
}
