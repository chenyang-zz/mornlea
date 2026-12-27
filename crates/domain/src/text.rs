use crate::identity::DomainError;

const DISPLAY_NAME_MAX_SCALARS: usize = 32;

const DISPLAY_NAME_MAX_BYTES: usize = 128;

const COMMAND_TEXT_MAX_BYTES: usize = 1024;

const SPEECH_TEXT_MAX_BYTES: usize = 256;

fn is_pinned_whitespace(ch: char) -> bool {
    matches!(
        ch,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{0085}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

fn is_pinned_control(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}')
}

fn has_surrounding_whitespace(text: &str) -> bool {
    text.chars().next().is_some_and(is_pinned_whitespace)
        || text.chars().next_back().is_some_and(is_pinned_whitespace)
}

/// Trims the pinned Unicode whitespace set from both ends without delegating to stdlib tables.
pub fn trim_pinned_whitespace(text: &str) -> &str {
    text.trim_matches(is_pinned_whitespace)
}

fn is_canonical_display_name(text: &str) -> bool {
    is_canonical_display_name_with_visit(text, |_| {})
}

fn is_canonical_display_name_with_visit(text: &str, mut on_scalar: impl FnMut(char)) -> bool {
    if text.is_empty() || text.len() > DISPLAY_NAME_MAX_BYTES {
        return false;
    }
    let mut scalars = 0usize;
    let mut first_scalar = None;
    let mut last_scalar = None;
    let mut has_control = false;
    for ch in text.chars() {
        on_scalar(ch);
        if first_scalar.is_none() {
            first_scalar = Some(ch);
        }
        last_scalar = Some(ch);
        if is_pinned_control(ch) {
            has_control = true;
        }
        scalars += 1;
    }
    let surrounded = first_scalar.is_some_and(is_pinned_whitespace)
        || last_scalar.is_some_and(is_pinned_whitespace);
    (1..=DISPLAY_NAME_MAX_SCALARS).contains(&scalars) && !surrounded && !has_control
}

fn is_canonical_bounded_text(text: &str, max_bytes: usize) -> bool {
    !text.is_empty()
        && text.len() <= max_bytes
        && !has_surrounding_whitespace(text)
        && !text.chars().any(is_pinned_control)
}

/// Canonical player display name (1..=32 scalars, <= 128 bytes, no surrounding whitespace or controls).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayName(String);

impl DisplayName {
    pub fn try_from_canonical(canonical: String) -> Result<Self, DomainError> {
        if !is_canonical_display_name(&canonical) {
            return Err(DomainError::InvalidText);
        }
        Ok(Self(canonical))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Canonical companion name (display-name rules plus no embedded whitespace).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompanionName(String);

impl CompanionName {
    pub fn try_from_canonical(canonical: String) -> Result<Self, DomainError> {
        if !is_canonical_display_name(&canonical) || canonical.chars().any(is_pinned_whitespace) {
            return Err(DomainError::InvalidText);
        }
        Ok(Self(canonical))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Authoritative command text, bounded by `COMMAND_TEXT_MAX_BYTES`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandText(String);

impl CommandText {
    /// Restores persisted command text without trimming surrounding whitespace.
    pub fn try_from_persisted(persisted: String) -> Result<Self, DomainError> {
        if persisted.len() > COMMAND_TEXT_MAX_BYTES
            || trim_pinned_whitespace(&persisted).is_empty()
            || persisted.chars().any(is_pinned_control)
        {
            return Err(DomainError::InvalidText);
        }
        Ok(Self(persisted))
    }

    pub fn try_from_canonical(canonical: String) -> Result<Self, DomainError> {
        if !is_canonical_bounded_text(&canonical, COMMAND_TEXT_MAX_BYTES) {
            return Err(DomainError::InvalidText);
        }
        Ok(Self(canonical))
    }

    pub(crate) fn is_canonical(&self) -> bool {
        !has_surrounding_whitespace(&self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Canonical companion speech text, bounded by `SPEECH_TEXT_MAX_BYTES`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpeechText(String);

impl SpeechText {
    pub fn try_from_canonical(canonical: String) -> Result<Self, DomainError> {
        if !is_canonical_bounded_text(&canonical, SPEECH_TEXT_MAX_BYTES) {
            return Err(DomainError::InvalidText);
        }
        Ok(Self(canonical))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_display_name_skips_scalar_scan() {
        let oversized = format!("{}a\u{0001}", "a".repeat(128));
        assert!(oversized.len() > DISPLAY_NAME_MAX_BYTES);
        let visited = core::cell::Cell::new(0usize);
        let admitted = is_canonical_display_name_with_visit(&oversized, |ch| {
            visited.set(visited.get() + 1);
            let _ = ch;
        });
        assert!(
            !admitted,
            "an oversized name is not a canonical display name"
        );
        assert_eq!(
            visited.get(),
            0,
            "the byte bound must reject before any scalar is inspected"
        );
    }

    #[test]
    fn trim_pinned_whitespace_trims_only_the_pinned_set() {
        assert_eq!(trim_pinned_whitespace("\u{0009}n\u{000A}"), "n");
        assert_eq!(trim_pinned_whitespace("\u{00A0}n\u{3000}"), "n");
        assert_eq!(trim_pinned_whitespace("\u{200B}n"), "\u{200B}n");
        assert_eq!(trim_pinned_whitespace(""), "");
        assert_eq!(trim_pinned_whitespace("plain"), "plain");
    }
}

#[cfg(test)]
mod persisted_command_tests {
    use super::*;

    #[test]
    fn persisted_command_preserves_source_whitespace_without_relaxing_live_admission() {
        for text in [" work ", "\u{00a0}工作\u{3000}", "\u{200b}"] {
            let saved = CommandText::try_from_persisted(text.to_owned()).unwrap();
            assert_eq!(saved.as_str(), text);
            assert_eq!(
                CommandText::try_from_canonical(text.to_owned()).is_ok(),
                text == "\u{200b}"
            );
        }
    }

    #[test]
    fn persisted_command_keeps_byte_ceiling_and_control_refusals() {
        let text = "x".repeat(COMMAND_TEXT_MAX_BYTES);
        assert_eq!(
            CommandText::try_from_persisted(text.clone())
                .unwrap()
                .as_str(),
            text
        );
        for text in [
            String::new(),
            " \u{00a0}".into(),
            "a\nb".into(),
            "a\u{0085}b".into(),
            "x".repeat(COMMAND_TEXT_MAX_BYTES + 1),
        ] {
            assert!(CommandText::try_from_persisted(text).is_err());
        }
        assert!(CommandText::try_from_persisted("界".repeat(342)).is_err());
    }
}

#[cfg(test)]
mod restored_chat_event_tests {
    use super::*;
    use crate::{
        ChatBody, ChatEvent, ChatEventParts, CompanionId, CompanionSpeaker, PlayerId, TaskState,
    };

    fn parts(body: ChatBody) -> ChatEventParts {
        let mut raw = [0; 16];
        raw[6] = 0x40;
        raw[8] = 0x80;
        ChatEventParts {
            event_id: 1,
            player_id: PlayerId::try_from_bytes(raw).unwrap(),
            player_name: DisplayName::try_from_canonical("Ada".into()).unwrap(),
            body,
        }
    }
    fn companion() -> CompanionSpeaker {
        let mut raw = [0; 16];
        raw[6] = 0x40;
        raw[8] = 0x80;
        CompanionSpeaker::new(
            CompanionId::try_from_bytes(raw).unwrap(),
            CompanionName::try_from_canonical("Nova".into()).unwrap(),
        )
    }
    #[test]
    fn restored_padded_commands_cannot_escape_as_immutable_chat_events() {
        for text in [" work ", "\u{00a0}work\u{3000}"] {
            let command = CommandText::try_from_persisted(text.into()).unwrap();
            let companion = companion();
            for body in [
                ChatBody::Accepted {
                    companion: companion.clone(),
                    command: command.clone(),
                },
                ChatBody::QueueFull {
                    companion: companion.clone(),
                    command: command.clone(),
                },
                ChatBody::NotFollowing {
                    companion: companion.clone(),
                    command: command.clone(),
                },
                ChatBody::Task {
                    companion,
                    command: command.clone(),
                    state: TaskState::Completed,
                },
            ] {
                assert_eq!(
                    ChatEvent::try_new(parts(body)),
                    Err(DomainError::InvalidText)
                );
            }
        }
        let body = ChatBody::Task {
            companion: companion(),
            command: CommandText::try_from_persisted("work".into()).unwrap(),
            state: TaskState::Completed,
        };
        assert!(ChatEvent::try_new(parts(body)).is_ok());
    }
    #[test]
    fn zero_event_identity_precedes_restored_command_refusal() {
        let mut parts = parts(ChatBody::Task {
            companion: companion(),
            command: CommandText::try_from_persisted(" work ".into()).unwrap(),
            state: TaskState::Completed,
        });
        parts.event_id = 0;
        assert_eq!(ChatEvent::try_new(parts), Err(DomainError::InvalidIdentity));
    }
}
