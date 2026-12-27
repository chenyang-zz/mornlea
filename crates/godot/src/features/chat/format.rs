use std::collections::VecDeque;

use domain::{
    ChatBody, ChatEvent, ChatIntent, CommandText, TaskFailure, TaskState, trim_pinned_whitespace,
};

pub(crate) const CHAT_HISTORY_LIMIT: usize = 32;
pub(crate) const SENT_HISTORY_LIMIT: usize = 32;
pub(crate) const CHAT_FADE_SECS: f32 = 10.0;
const COMMAND_TEXT_MAX_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatTone {
    Speech,
    Info,
    Success,
    Task,
    Warning,
    Error,
}

impl ChatTone {
    pub(crate) fn text_rgba(self) -> u32 {
        match self {
            Self::Speech => 0xf4f6faff,
            Self::Info => 0xd8ebffff,
            Self::Success => 0xb6f2c4ff,
            Self::Task => 0xdce4f8ff,
            Self::Warning => 0xf8d488ff,
            Self::Error => 0xf59d9dff,
        }
    }

    pub(crate) fn accent_rgba(self) -> u32 {
        match self {
            Self::Speech => 0xd8dce6ff,
            Self::Info => 0x6ea8f5ff,
            Self::Success => 0x5ed47eff,
            Self::Task => 0x7cb7f0ff,
            Self::Warning => 0xebb042ff,
            Self::Error => 0xe86464ff,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FormattedChat {
    pub text: String,
    pub tone: ChatTone,
}

pub(crate) fn task_failure_label(failure: TaskFailure) -> &'static str {
    match failure {
        TaskFailure::PlannerUnavailable => "planner unavailable",
        TaskFailure::InvalidPlan => "invalid plan",
        TaskFailure::PathUnreachable => "path unreachable",
        TaskFailure::WorldChanged => "world changed",
        TaskFailure::InventoryFull => "inventory full",
    }
}

pub(crate) fn format_chat_body(body: &ChatBody) -> FormattedChat {
    match body {
        ChatBody::Accepted { companion, command } => FormattedChat {
            text: format!(
                "[{}] Accepted: {}",
                companion.name().as_str(),
                command.as_str()
            ),
            tone: ChatTone::Info,
        },
        ChatBody::InvalidFormat => FormattedChat {
            text: "Invalid chat format".to_string(),
            tone: ChatTone::Error,
        },
        ChatBody::UnknownCompanion { name } => FormattedChat {
            text: format!("Unknown companion: {}", name.as_str()),
            tone: ChatTone::Error,
        },
        ChatBody::QueueFull { companion, command } => FormattedChat {
            text: format!(
                "[{}] Queue full: {}",
                companion.name().as_str(),
                command.as_str()
            ),
            tone: ChatTone::Warning,
        },
        ChatBody::NotFollowing { companion, command } => FormattedChat {
            text: format!(
                "[{}] Not following: {}",
                companion.name().as_str(),
                command.as_str()
            ),
            tone: ChatTone::Warning,
        },
        ChatBody::Task {
            companion,
            command,
            state,
        } => {
            let name = companion.name().as_str();
            let cmd = command.as_str();
            match *state {
                TaskState::Started => FormattedChat {
                    text: format!("[{name}] Started: {cmd}"),
                    tone: ChatTone::Task,
                },
                TaskState::Progress => FormattedChat {
                    text: format!("[{name}] In progress: {cmd}"),
                    tone: ChatTone::Task,
                },
                TaskState::Completed => FormattedChat {
                    text: format!("[{name}] Completed: {cmd}"),
                    tone: ChatTone::Success,
                },
                TaskState::TimedOut => FormattedChat {
                    text: format!("[{name}] Timed out: {cmd}"),
                    tone: ChatTone::Warning,
                },
                TaskState::Stopped => FormattedChat {
                    text: format!("[{name}] Stopped: {cmd}"),
                    tone: ChatTone::Warning,
                },
                TaskState::Failed(reason) => FormattedChat {
                    text: format!("[{name}] Failed ({}): {cmd}", task_failure_label(reason)),
                    tone: ChatTone::Error,
                },
            }
        }
        ChatBody::Speech { companion, text } => FormattedChat {
            text: format!("<{}> {}", companion.name().as_str(), text.as_str()),
            tone: ChatTone::Speech,
        },
    }
}

/// Horizon-matching 10-second fade: opaque for 9s, quadratic fade over the final 1s.
pub(crate) fn line_alpha(age_secs: f32, chat_open: bool) -> f32 {
    if chat_open {
        return 1.0;
    }
    if !age_secs.is_finite() || age_secs >= CHAT_FADE_SECS {
        return 0.0;
    }
    let t = ((1.0 - age_secs.max(0.0) / CHAT_FADE_SECS) * 10.0).clamp(0.0, 1.0);
    t * t
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChatLine {
    pub event_id: u64,
    pub text: String,
    pub tone: ChatTone,
    pub age_secs: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ChatLog {
    lines: VecDeque<ChatLine>,
    last_event_id: u64,
    scroll: usize,
}

impl ChatLog {
    pub(crate) fn clear(&mut self) {
        self.lines.clear();
        self.last_event_id = 0;
        self.scroll = 0;
    }

    pub(crate) fn push_event(&mut self, event: &ChatEvent) -> bool {
        if event.event_id() <= self.last_event_id {
            return false;
        }
        self.last_event_id = event.event_id();
        let formatted = format_chat_body(event.body());
        if self.lines.len() >= CHAT_HISTORY_LIMIT {
            self.lines.pop_front();
        }
        self.lines.push_back(ChatLine {
            event_id: event.event_id(),
            text: formatted.text,
            tone: formatted.tone,
            age_secs: 0.0,
        });
        true
    }

    pub(crate) fn tick(&mut self, delta_secs: f32) -> bool {
        if !delta_secs.is_finite() || delta_secs <= 0.0 {
            return false;
        }
        let mut fading_visible = false;
        for line in &mut self.lines {
            let before = line_alpha(line.age_secs, false);
            line.age_secs = (line.age_secs + delta_secs).min(CHAT_FADE_SECS + 1.0);
            let after = line_alpha(line.age_secs, false);
            if before > 0.0 || after > 0.0 {
                fading_visible = true;
            }
        }
        fading_visible
    }

    pub(crate) fn reset_scroll(&mut self) {
        self.scroll = 0;
    }

    pub(crate) fn scroll_by(&mut self, delta: isize, max_visible: usize) {
        let max_scroll = self.lines.len().saturating_sub(max_visible);
        let next = self.scroll.saturating_add_signed(delta).min(max_scroll);
        self.scroll = next;
    }

    #[cfg(test)]
    pub(crate) fn scroll(&self) -> usize {
        self.scroll
    }

    #[cfg(test)]
    pub(crate) fn lines(&self) -> &VecDeque<ChatLine> {
        &self.lines
    }

    /// Returns visible lines ordered from bottom-most (newest shown) to top-most.
    pub(crate) fn visible_bottom_up(
        &self,
        chat_open: bool,
        max_visible: usize,
    ) -> Vec<(&ChatLine, f32)> {
        let skip = if chat_open { self.scroll } else { 0 };
        let mut out = Vec::with_capacity(max_visible);
        for line in self.lines.iter().rev().skip(skip) {
            let alpha = line_alpha(line.age_secs, chat_open);
            if alpha <= 0.0 {
                continue;
            }
            out.push((line, alpha));
            if out.len() >= max_visible {
                break;
            }
        }
        out
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ChatInputState {
    text: String,
    cursor_byte: usize,
    sent_history: VecDeque<String>,
    history_cursor: Option<usize>,
    saved_draft: String,
}

impl ChatInputState {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn cursor_byte(&self) -> usize {
        self.cursor_byte
    }

    #[cfg(test)]
    pub(crate) fn sent_history(&self) -> &VecDeque<String> {
        &self.sent_history
    }

    pub(crate) fn clear_all(&mut self) {
        self.text.clear();
        self.cursor_byte = 0;
        self.sent_history.clear();
        self.history_cursor = None;
        self.saved_draft.clear();
    }

    pub(crate) fn cancel(&mut self) {
        self.text.clear();
        self.cursor_byte = 0;
        self.history_cursor = None;
        self.saved_draft.clear();
    }

    pub(crate) fn insert_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        if self.text.len() + encoded.len() > COMMAND_TEXT_MAX_BYTES {
            return false;
        }
        self.text.insert_str(self.cursor_byte, encoded);
        self.cursor_byte += encoded.len();
        self.history_cursor = None;
        true
    }

    pub(crate) fn backspace(&mut self) -> bool {
        if self.cursor_byte == 0 {
            return false;
        }
        let Some((prev_idx, _)) = self.text[..self.cursor_byte].char_indices().next_back() else {
            return false;
        };
        self.text.drain(prev_idx..self.cursor_byte);
        self.cursor_byte = prev_idx;
        self.history_cursor = None;
        true
    }

    pub(crate) fn delete(&mut self) -> bool {
        if self.cursor_byte >= self.text.len() {
            return false;
        }
        let Some(ch) = self.text[self.cursor_byte..].chars().next() else {
            return false;
        };
        let next_idx = self.cursor_byte + ch.len_utf8();
        self.text.drain(self.cursor_byte..next_idx);
        self.history_cursor = None;
        true
    }

    pub(crate) fn move_left(&mut self) {
        if let Some((prev_idx, _)) = self.text[..self.cursor_byte].char_indices().next_back() {
            self.cursor_byte = prev_idx;
        }
    }

    pub(crate) fn move_right(&mut self) {
        if let Some(ch) = self.text[self.cursor_byte..].chars().next() {
            self.cursor_byte += ch.len_utf8();
        }
    }

    pub(crate) fn move_home(&mut self) {
        self.cursor_byte = 0;
    }

    pub(crate) fn move_end(&mut self) {
        self.cursor_byte = self.text.len();
    }

    pub(crate) fn recall_older(&mut self) -> bool {
        if self.sent_history.is_empty() {
            return false;
        }
        let next = match self.history_cursor {
            None => {
                self.saved_draft = self.text.clone();
                self.sent_history.len() - 1
            }
            Some(0) => return false,
            Some(idx) => idx - 1,
        };
        self.history_cursor = Some(next);
        self.text = self.sent_history[next].clone();
        self.cursor_byte = self.text.len();
        true
    }

    pub(crate) fn recall_newer(&mut self) -> bool {
        let Some(current) = self.history_cursor else {
            return false;
        };
        if current + 1 < self.sent_history.len() {
            let next = current + 1;
            self.history_cursor = Some(next);
            self.text = self.sent_history[next].clone();
            self.cursor_byte = self.text.len();
        } else {
            self.history_cursor = None;
            self.text = std::mem::take(&mut self.saved_draft);
            self.cursor_byte = self.text.len();
        }
        true
    }

    pub(crate) fn submit(&mut self) -> Option<ChatIntent> {
        let trimmed = trim_pinned_whitespace(&self.text).to_string();
        self.cancel();
        if trimmed.is_empty() {
            return None;
        }
        let command = CommandText::try_from_canonical(trimmed.clone()).ok()?;
        let intent = ChatIntent::try_new(command).ok()?;
        if self.sent_history.back().map(String::as_str) != Some(trimmed.as_str()) {
            if self.sent_history.len() >= SENT_HISTORY_LIMIT {
                self.sent_history.pop_front();
            }
            self.sent_history.push_back(trimmed);
        }
        Some(intent)
    }
}
