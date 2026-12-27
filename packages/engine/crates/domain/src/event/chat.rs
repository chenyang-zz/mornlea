use crate::identity::{CompanionId, DomainError, PlayerId};
use crate::text::{CommandText, CompanionName, DisplayName, SpeechText};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompanionSpeaker {
    id: CompanionId,
    name: CompanionName,
}

impl CompanionSpeaker {
    pub fn new(id: CompanionId, name: CompanionName) -> Self {
        Self { id, name }
    }

    pub fn id(&self) -> CompanionId {
        self.id
    }

    pub fn name(&self) -> &CompanionName {
        &self.name
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskFailure {
    PlannerUnavailable,
    InvalidPlan,
    PathUnreachable,
    WorldChanged,
    InventoryFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    Started,
    Progress,
    Completed,
    TimedOut,
    Stopped,
    Failed(TaskFailure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChatBody {
    Accepted {
        companion: CompanionSpeaker,
        command: CommandText,
    },
    InvalidFormat,
    UnknownCompanion {
        name: CompanionName,
    },
    QueueFull {
        companion: CompanionSpeaker,
        command: CommandText,
    },
    NotFollowing {
        companion: CompanionSpeaker,
        command: CommandText,
    },
    Task {
        companion: CompanionSpeaker,
        command: CommandText,
        state: TaskState,
    },
    Speech {
        companion: CompanionSpeaker,
        text: SpeechText,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatEventParts {
    pub event_id: u64,
    pub player_id: PlayerId,
    pub player_name: DisplayName,
    pub body: ChatBody,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatEvent {
    event_id: u64,
    player_id: PlayerId,
    player_name: DisplayName,
    body: ChatBody,
}

impl ChatEvent {
    /// Admits a nonzero event ID and canonical command restatements without trimming.
    pub fn try_new(parts: ChatEventParts) -> Result<Self, DomainError> {
        if parts.event_id == 0 {
            return Err(DomainError::InvalidIdentity);
        }
        let command = match &parts.body {
            ChatBody::Accepted { command, .. }
            | ChatBody::QueueFull { command, .. }
            | ChatBody::NotFollowing { command, .. }
            | ChatBody::Task { command, .. } => Some(command),
            _ => None,
        };
        if command.is_some_and(|command| !command.is_canonical()) {
            return Err(DomainError::InvalidText);
        }
        Ok(Self {
            event_id: parts.event_id,
            player_id: parts.player_id,
            player_name: parts.player_name,
            body: parts.body,
        })
    }

    pub fn event_id(&self) -> u64 {
        self.event_id
    }

    pub fn player_id(&self) -> PlayerId {
        self.player_id
    }

    pub fn player_name(&self) -> &DisplayName {
        &self.player_name
    }

    pub fn body(&self) -> &ChatBody {
        &self.body
    }
}
