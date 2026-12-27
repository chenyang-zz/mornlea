use super::command::{CHAT_COMMAND_TEXT_MAX_BYTES, valid_bounded_text, valid_command_text};
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::entity_id::{CompanionId, valid_companion_name, valid_display_name};
use crate::error::ProtocolError;
use crate::player::id::{self, PlayerId};
use crate::varint::canonical_uvarint_length;
use domain::{
    ChatBody, ChatEvent as DomainChatEvent, ChatEventParts, CommandText, CompanionName,
    CompanionSpeaker, DisplayName, SpeechText, TaskFailure, TaskState,
};

mod validation;
use validation::{
    command_text, companion_speaker, prefix_len, prefix_value, speech_text, task_kind_and_reason,
    task_state,
};
mod conversion;

const COMPANION_NAME_MAX_BYTES: usize = 128;

const COMPANION_NAME_MAX_RUNES: usize = 32;

const PLAYER_NAME_MAX_BYTES: usize = 128;

const PLAYER_NAME_MAX_RUNES: usize = 32;

pub const CHAT_SPEECH_TEXT_MAX_BYTES: usize = 256;

pub const CHAT_EVENT_MAX_WIRE_BYTES: usize =
    8 + 16 + 130 + 16 + 130 + 1 + 1 + CHAT_COMMAND_TEXT_MAX_BYTES + 2;

pub const CHAT_EVENT_ACCEPTED: u8 = 1;
pub const CHAT_EVENT_REJECTED: u8 = 2;
pub const CHAT_EVENT_TASK_STARTED: u8 = 3;
pub const CHAT_EVENT_TASK_PROGRESS: u8 = 4;
pub const CHAT_EVENT_TASK_COMPLETED: u8 = 5;
pub const CHAT_EVENT_TASK_FAILED: u8 = 6;
pub const CHAT_EVENT_TASK_TIMED_OUT: u8 = 7;
pub const CHAT_EVENT_TASK_STOPPED: u8 = 8;
pub const CHAT_EVENT_COMPANION_SPEECH: u8 = 9;

pub const CHAT_REJECT_NONE: u8 = 0;
pub const CHAT_REJECT_INVALID_FORMAT: u8 = 1;
pub const CHAT_REJECT_UNKNOWN_COMPANION: u8 = 2;
pub const CHAT_REJECT_QUEUE_FULL: u8 = 4;
pub const CHAT_REJECT_NOT_FOLLOWING: u8 = 5;

pub const TASK_FAIL_PLANNER_UNAVAILABLE: u8 = 16;
pub const TASK_FAIL_INVALID_PLAN: u8 = 17;
pub const TASK_FAIL_PATH_UNREACHABLE: u8 = 18;
pub const TASK_FAIL_WORLD_CHANGED: u8 = 19;
pub const TASK_FAIL_INVENTORY_FULL: u8 = 20;

fn valid_task_fail_reason(reason: u8) -> bool {
    (TASK_FAIL_PLANNER_UNAVAILABLE..=TASK_FAIL_INVENTORY_FULL).contains(&reason)
}

fn names_companion(id: &[u8; 16]) -> bool {
    *id != [0; 16] && CompanionId::try_from_bytes(*id).is_ok()
}

/// Play `ChatEvent` payload; `companion_id` is `[0; 16]` when no companion was addressed.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatEvent {
    pub event_id: u64,
    pub player_id: PlayerId,
    pub player_name: String,
    pub companion_id: [u8; 16],
    pub companion_name: String,
    pub kind: u8,
    pub reject_reason: u8,
    pub command: String,
    pub speech: String,
}

impl ChatEvent {
    pub const PACKET_ID: u32 = 16;

    pub fn new(event: ChatEvent) -> Result<Self, ProtocolError> {
        event.validate()?;
        Ok(event)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.event_id == 0 {
            return Err(ProtocolError::InvalidIdentity);
        }
        if !valid_display_name(&self.player_name) {
            return Err(ProtocolError::InvalidString);
        }
        if self.kind != CHAT_EVENT_COMPANION_SPEECH && !self.speech.is_empty() {
            return Err(ProtocolError::InvalidString);
        }
        match self.kind {
            CHAT_EVENT_ACCEPTED => {
                if self.reject_reason != CHAT_REJECT_NONE
                    || !names_companion(&self.companion_id)
                    || !valid_companion_name(&self.companion_name)
                    || !valid_command_text(&self.command)
                {
                    return Err(ProtocolError::InvalidString);
                }
            }
            CHAT_EVENT_REJECTED => match self.reject_reason {
                CHAT_REJECT_INVALID_FORMAT => {
                    if self.companion_id != [0; 16]
                        || !self.command.is_empty()
                        || !self.companion_name.is_empty()
                    {
                        return Err(ProtocolError::InvalidString);
                    }
                }
                CHAT_REJECT_UNKNOWN_COMPANION => {
                    if self.companion_id != [0; 16]
                        || !self.command.is_empty()
                        || !valid_companion_name(&self.companion_name)
                    {
                        return Err(ProtocolError::InvalidString);
                    }
                }
                CHAT_REJECT_QUEUE_FULL | CHAT_REJECT_NOT_FOLLOWING => {
                    if !names_companion(&self.companion_id)
                        || !valid_companion_name(&self.companion_name)
                        || !valid_command_text(&self.command)
                    {
                        return Err(ProtocolError::InvalidString);
                    }
                }
                _ => return Err(ProtocolError::InvalidEnum),
            },
            CHAT_EVENT_TASK_STARTED
            | CHAT_EVENT_TASK_PROGRESS
            | CHAT_EVENT_TASK_COMPLETED
            | CHAT_EVENT_TASK_TIMED_OUT
            | CHAT_EVENT_TASK_STOPPED => {
                if self.reject_reason != CHAT_REJECT_NONE
                    || !names_companion(&self.companion_id)
                    || !valid_companion_name(&self.companion_name)
                    || !valid_command_text(&self.command)
                {
                    return Err(ProtocolError::InvalidString);
                }
            }
            CHAT_EVENT_TASK_FAILED => {
                if !valid_task_fail_reason(self.reject_reason) {
                    return Err(ProtocolError::InvalidEnum);
                }
                if !names_companion(&self.companion_id)
                    || !valid_companion_name(&self.companion_name)
                    || !valid_command_text(&self.command)
                {
                    return Err(ProtocolError::InvalidString);
                }
            }
            CHAT_EVENT_COMPANION_SPEECH => {
                if self.reject_reason != CHAT_REJECT_NONE
                    || !self.command.is_empty()
                    || !names_companion(&self.companion_id)
                    || !valid_companion_name(&self.companion_name)
                    || !valid_bounded_text(&self.speech, CHAT_SPEECH_TEXT_MAX_BYTES)
                {
                    return Err(ProtocolError::InvalidString);
                }
            }
            _ => return Err(ProtocolError::InvalidEnum),
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        let text = self.text_slot();
        let mut length: usize = 8 + 16 + 16 + 1 + 1;
        length = length
            .checked_add(prefix_len(self.player_name.len()))
            .and_then(|sum| sum.checked_add(self.player_name.len()))
            .and_then(|sum| sum.checked_add(prefix_len(self.companion_name.len())))
            .and_then(|sum| sum.checked_add(self.companion_name.len()))
            .and_then(|sum| sum.checked_add(prefix_len(text.len())))
            .and_then(|sum| sum.checked_add(text.len()))
            .ok_or(ProtocolError::Allocation)?;
        Ok(length)
    }
    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.event_id);
            writer.bytes(&self.player_id.bytes());
            writer.uvarint(prefix_value(self.player_name.len()));
            writer.bytes(self.player_name.as_bytes());
            writer.bytes(&self.companion_id);
            writer.uvarint(prefix_value(self.companion_name.len()));
            writer.bytes(self.companion_name.as_bytes());
            writer.u8(self.kind);
            writer.u8(self.reject_reason);
            writer.uvarint(prefix_value(self.text_slot().len()));
            writer.bytes(self.text_slot().as_bytes());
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
        if payload.len() > CHAT_EVENT_MAX_WIRE_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }
        let mut decoder = ByteDecoder::new(payload);
        let event_id = decoder.u64()?;
        let player_id = id::read(&mut decoder)?;
        let player_name = decoder.bounded_string(PLAYER_NAME_MAX_BYTES, PLAYER_NAME_MAX_RUNES)?;
        let companion_id = decoder.bytes::<16>()?;
        let companion_name =
            decoder.bounded_string(COMPANION_NAME_MAX_BYTES, COMPANION_NAME_MAX_RUNES)?;
        let kind = decoder.u8()?;
        let reject_reason = decoder.u8()?;
        let (command, speech) = if kind == CHAT_EVENT_COMPANION_SPEECH {
            (
                String::new(),
                decoder.bounded_string(CHAT_SPEECH_TEXT_MAX_BYTES, CHAT_SPEECH_TEXT_MAX_BYTES)?,
            )
        } else {
            (
                decoder.bounded_string(CHAT_COMMAND_TEXT_MAX_BYTES, CHAT_COMMAND_TEXT_MAX_BYTES)?,
                String::new(),
            )
        };
        decoder.done()?;
        Self::new(ChatEvent {
            event_id,
            player_id,
            player_name,
            companion_id,
            companion_name,
            kind,
            reject_reason,
            command,
            speech,
        })
    }

    fn text_slot(&self) -> &str {
        if self.kind == CHAT_EVENT_COMPANION_SPEECH {
            &self.speech
        } else {
            &self.command
        }
    }
}
