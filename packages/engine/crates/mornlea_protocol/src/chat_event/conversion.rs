use super::*;

/// Converts one admitted wire record into the closed domain chat event.
///
/// The value gate runs first, so every combination the Go validator rejects
/// is refused before any domain constructor runs and the checked domain
/// values cannot fail afterwards. The raw zero companion identity never
/// reaches this conversion as a present identity: the two branches that carry
/// it map to variant-shaped absence, and the gate refuses it everywhere else.
impl TryFrom<ChatEvent> for DomainChatEvent {
    type Error = ProtocolError;

    fn try_from(value: ChatEvent) -> Result<Self, Self::Error> {
        value.validate()?;
        let body = match value.kind {
            CHAT_EVENT_ACCEPTED => ChatBody::Accepted {
                companion: companion_speaker(&value.companion_id, value.companion_name)?,
                command: command_text(value.command)?,
            },
            CHAT_EVENT_REJECTED => match value.reject_reason {
                CHAT_REJECT_INVALID_FORMAT => ChatBody::InvalidFormat,
                CHAT_REJECT_UNKNOWN_COMPANION => ChatBody::UnknownCompanion {
                    name: CompanionName::try_from_canonical(value.companion_name)
                        .map_err(|_| ProtocolError::InvalidString)?,
                },
                CHAT_REJECT_QUEUE_FULL => ChatBody::QueueFull {
                    companion: companion_speaker(&value.companion_id, value.companion_name)?,
                    command: command_text(value.command)?,
                },
                CHAT_REJECT_NOT_FOLLOWING => ChatBody::NotFollowing {
                    companion: companion_speaker(&value.companion_id, value.companion_name)?,
                    command: command_text(value.command)?,
                },
                _ => return Err(ProtocolError::InvalidEnum),
            },
            CHAT_EVENT_TASK_STARTED
            | CHAT_EVENT_TASK_PROGRESS
            | CHAT_EVENT_TASK_COMPLETED
            | CHAT_EVENT_TASK_TIMED_OUT
            | CHAT_EVENT_TASK_STOPPED
            | CHAT_EVENT_TASK_FAILED => {
                let state = task_state(value.kind, value.reject_reason)
                    .ok_or(ProtocolError::InvalidEnum)?;
                ChatBody::Task {
                    companion: companion_speaker(&value.companion_id, value.companion_name)?,
                    command: command_text(value.command)?,
                    state,
                }
            }
            CHAT_EVENT_COMPANION_SPEECH => ChatBody::Speech {
                companion: companion_speaker(&value.companion_id, value.companion_name)?,
                text: speech_text(value.speech)?,
            },
            _ => return Err(ProtocolError::InvalidEnum),
        };
        let player_name = DisplayName::try_from_canonical(value.player_name)
            .map_err(|_| ProtocolError::InvalidString)?;
        DomainChatEvent::try_new(ChatEventParts {
            event_id: value.event_id,
            player_id: value.player_id,
            player_name,
            body,
        })
        .map_err(|_| ProtocolError::InvalidIdentity)
    }
}

/// Converts one closed domain chat event back into its wire record.
///
/// The conversion is total — every part is already a checked domain value, so
/// no combination the gate would refuse can be assembled — but it keeps the
/// fallible `TryFrom` shape and re-runs the gate, so the produced record is
/// admitted by the same validation an independently decoded one faces. The two
/// absent branches publish the exact zero companion identity, which is the one
/// wire form the domain cannot express as an identity.
impl TryFrom<DomainChatEvent> for ChatEvent {
    type Error = ProtocolError;

    fn try_from(event: DomainChatEvent) -> Result<Self, Self::Error> {
        let (kind, reject_reason, companion_id, companion_name, command, speech) =
            match event.body() {
                ChatBody::Accepted { companion, command } => (
                    CHAT_EVENT_ACCEPTED,
                    CHAT_REJECT_NONE,
                    companion.id().bytes(),
                    companion.name().as_str().to_owned(),
                    command.as_str().to_owned(),
                    String::new(),
                ),
                ChatBody::InvalidFormat => (
                    CHAT_EVENT_REJECTED,
                    CHAT_REJECT_INVALID_FORMAT,
                    [0u8; 16],
                    String::new(),
                    String::new(),
                    String::new(),
                ),
                ChatBody::UnknownCompanion { name } => (
                    CHAT_EVENT_REJECTED,
                    CHAT_REJECT_UNKNOWN_COMPANION,
                    [0u8; 16],
                    name.as_str().to_owned(),
                    String::new(),
                    String::new(),
                ),
                ChatBody::QueueFull { companion, command } => (
                    CHAT_EVENT_REJECTED,
                    CHAT_REJECT_QUEUE_FULL,
                    companion.id().bytes(),
                    companion.name().as_str().to_owned(),
                    command.as_str().to_owned(),
                    String::new(),
                ),
                ChatBody::NotFollowing { companion, command } => (
                    CHAT_EVENT_REJECTED,
                    CHAT_REJECT_NOT_FOLLOWING,
                    companion.id().bytes(),
                    companion.name().as_str().to_owned(),
                    command.as_str().to_owned(),
                    String::new(),
                ),
                ChatBody::Task {
                    companion,
                    command,
                    state,
                } => {
                    let (kind, reason) = task_kind_and_reason(state);
                    (
                        kind,
                        reason,
                        companion.id().bytes(),
                        companion.name().as_str().to_owned(),
                        command.as_str().to_owned(),
                        String::new(),
                    )
                }
                ChatBody::Speech { companion, text } => (
                    CHAT_EVENT_COMPANION_SPEECH,
                    CHAT_REJECT_NONE,
                    companion.id().bytes(),
                    companion.name().as_str().to_owned(),
                    String::new(),
                    text.as_str().to_owned(),
                ),
            };
        let record = ChatEvent {
            event_id: event.event_id(),
            player_id: event.player_id(),
            player_name: event.player_name().as_str().to_owned(),
            companion_id,
            companion_name,
            kind,
            reject_reason,
            command,
            speech,
        };
        record.validate()?;
        Ok(record)
    }
}
