use crate::identity::DomainError;
use crate::text::CommandText;

/// Verbatim canonical command text; rejects non-canonical whitespace without trimming.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatIntent {
    text: CommandText,
}

impl ChatIntent {
    pub fn try_new(text: CommandText) -> Result<Self, DomainError> {
        if !text.is_canonical() {
            return Err(DomainError::InvalidText);
        }
        Ok(Self { text })
    }

    pub fn text(&self) -> &CommandText {
        &self.text
    }
}

#[cfg(test)]
mod restored_input_tests {
    use super::*;
    #[test]
    fn stored_task_text_does_not_bypass_canonical_human_chat_admission() {
        let stored = CommandText::try_from_persisted(" work ".into()).unwrap();
        assert_eq!(
            ChatIntent::try_new(stored),
            Err(crate::DomainError::InvalidText)
        );
        let canonical = CommandText::try_from_persisted("work".into()).unwrap();
        assert_eq!(
            ChatIntent::try_new(canonical).unwrap().text().as_str(),
            "work"
        );
    }
}
