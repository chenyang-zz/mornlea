use domain::{
    ChatBody, ChatEvent, ChatEventParts, CommandText, CompanionId, CompanionName, CompanionSpeaker,
    DisplayName, PlayerId, SpeechText, TaskFailure, TaskState,
};

use super::format::{
    CHAT_FADE_SECS, CHAT_HISTORY_LIMIT, ChatInputState, ChatLog, ChatTone, format_chat_body,
    line_alpha,
};

fn player_id() -> PlayerId {
    let mut raw = [0u8; 16];
    raw[6] = 0x40;
    raw[8] = 0x80;
    raw[15] = 1;
    PlayerId::try_from_bytes(raw).unwrap()
}

fn speaker(name: &str) -> CompanionSpeaker {
    let mut raw = [0u8; 16];
    raw[6] = 0x40;
    raw[8] = 0x80;
    raw[15] = 2;
    CompanionSpeaker::new(
        CompanionId::try_from_bytes(raw).unwrap(),
        CompanionName::try_from_canonical(name.to_string()).unwrap(),
    )
}

fn chat_event(id: u64, body: ChatBody) -> ChatEvent {
    ChatEvent::try_new(ChatEventParts {
        event_id: id,
        player_id: player_id(),
        player_name: DisplayName::try_from_canonical("Ada".to_string()).unwrap(),
        body,
    })
    .unwrap()
}

#[test]
fn format_covers_all_seven_chat_body_variants_and_task_states() {
    let nova = speaker("Nova");
    let cmd = CommandText::try_from_canonical("gather wood".to_string()).unwrap();

    let accepted = format_chat_body(&ChatBody::Accepted {
        companion: nova.clone(),
        command: cmd.clone(),
    });
    assert_eq!(accepted.text, "[Nova] Accepted: gather wood");
    assert_eq!(accepted.tone, ChatTone::Info);

    let invalid = format_chat_body(&ChatBody::InvalidFormat);
    assert_eq!(invalid.tone, ChatTone::Error);

    let unknown = format_chat_body(&ChatBody::UnknownCompanion {
        name: CompanionName::try_from_canonical("Ghost".to_string()).unwrap(),
    });
    assert_eq!(unknown.text, "Unknown companion: Ghost");
    assert_eq!(unknown.tone, ChatTone::Error);

    let queue_full = format_chat_body(&ChatBody::QueueFull {
        companion: nova.clone(),
        command: cmd.clone(),
    });
    assert_eq!(queue_full.text, "[Nova] Queue full: gather wood");
    assert_eq!(queue_full.tone, ChatTone::Warning);

    let not_following = format_chat_body(&ChatBody::NotFollowing {
        companion: nova.clone(),
        command: cmd.clone(),
    });
    assert_eq!(not_following.text, "[Nova] Not following: gather wood");
    assert_eq!(not_following.tone, ChatTone::Warning);

    let speech = format_chat_body(&ChatBody::Speech {
        companion: nova.clone(),
        text: SpeechText::try_from_canonical("Heading to the oak grove.".to_string()).unwrap(),
    });
    assert_eq!(speech.text, "<Nova> Heading to the oak grove.");
    assert_eq!(speech.tone, ChatTone::Speech);

    let task_cases = [
        (TaskState::Started, ChatTone::Task, "Started"),
        (TaskState::Progress, ChatTone::Task, "In progress"),
        (TaskState::Completed, ChatTone::Success, "Completed"),
        (TaskState::TimedOut, ChatTone::Warning, "Timed out"),
        (TaskState::Stopped, ChatTone::Warning, "Stopped"),
        (
            TaskState::Failed(TaskFailure::PlannerUnavailable),
            ChatTone::Error,
            "planner unavailable",
        ),
        (
            TaskState::Failed(TaskFailure::InvalidPlan),
            ChatTone::Error,
            "invalid plan",
        ),
        (
            TaskState::Failed(TaskFailure::PathUnreachable),
            ChatTone::Error,
            "path unreachable",
        ),
        (
            TaskState::Failed(TaskFailure::WorldChanged),
            ChatTone::Error,
            "world changed",
        ),
        (
            TaskState::Failed(TaskFailure::InventoryFull),
            ChatTone::Error,
            "inventory full",
        ),
    ];
    for (state, expected_tone, needle) in task_cases {
        let formatted = format_chat_body(&ChatBody::Task {
            companion: nova.clone(),
            command: cmd.clone(),
            state,
        });
        assert_eq!(formatted.tone, expected_tone);
        assert!(formatted.text.contains(needle), "{}", formatted.text);
    }
}

#[test]
fn chat_log_enforces_32_line_bound_dedup_fade_and_scroll() {
    let mut log = ChatLog::default();
    let nova = speaker("Nova");
    for id in 1..=(CHAT_HISTORY_LIMIT as u64 + 5) {
        let ev = chat_event(
            id,
            ChatBody::Speech {
                companion: nova.clone(),
                text: SpeechText::try_from_canonical(format!("msg {id}")).unwrap(),
            },
        );
        assert!(log.push_event(&ev));
        assert!(!log.push_event(&ev));
    }
    assert_eq!(log.lines().len(), CHAT_HISTORY_LIMIT);
    assert_eq!(log.lines().front().unwrap().event_id, 6);
    assert_eq!(log.lines().back().unwrap().event_id, 37);

    // Fade curve: opaque through 9s, fading between 9..10s, zero at 10s when closed.
    assert_eq!(line_alpha(0.0, false), 1.0);
    assert_eq!(line_alpha(8.9, false), 1.0);
    let mid = line_alpha(9.5, false);
    assert!(mid > 0.0 && mid < 1.0);
    assert_eq!(line_alpha(CHAT_FADE_SECS, false), 0.0);
    assert_eq!(line_alpha(CHAT_FADE_SECS + 5.0, true), 1.0);

    // Aging hides lines when closed, keeps them visible when open.
    log.tick(CHAT_FADE_SECS + 1.0);
    assert!(log.visible_bottom_up(false, 10).is_empty());
    assert_eq!(log.visible_bottom_up(true, 10).len(), 10);

    // Scroll shifts the visible window up and clamps at bounds.
    log.scroll_by(2, 10);
    assert_eq!(log.scroll(), 2);
    let scrolled = log.visible_bottom_up(true, 10);
    assert_eq!(scrolled[0].0.event_id, 35);
    log.scroll_by(-10, 10);
    assert_eq!(log.scroll(), 0);
}

#[test]
fn chat_input_supports_utf8_editing_sent_history_recall_and_canonical_submit() {
    let mut input = ChatInputState::default();
    assert!(input.submit().is_none());

    for ch in "@Nova 砍树".chars() {
        assert!(input.insert_char(ch));
    }
    input.move_left();
    assert!(input.backspace());
    assert!(input.insert_char('木'));
    input.move_end();
    assert_eq!(input.text(), "@Nova 木树");

    let first = input.submit().unwrap();
    assert_eq!(first.text().as_str(), "@Nova 木树");
    assert_eq!(input.text(), "");
    assert_eq!(input.sent_history().len(), 1);

    for ch in "  @Nova follow  ".chars() {
        input.insert_char(ch);
    }
    let second = input.submit().unwrap();
    assert_eq!(second.text().as_str(), "@Nova follow");

    // Draft preservation across Up/Down history recall.
    for ch in "draft".chars() {
        input.insert_char(ch);
    }
    assert!(input.recall_older());
    assert_eq!(input.text(), "@Nova follow");
    assert!(input.recall_older());
    assert_eq!(input.text(), "@Nova 木树");
    assert!(!input.recall_older());
    assert!(input.recall_newer());
    assert_eq!(input.text(), "@Nova follow");
    assert!(input.recall_newer());
    assert_eq!(input.text(), "draft");
    assert!(!input.recall_newer());

    // Cancel clears draft without wiping sent history.
    input.cancel();
    assert_eq!(input.text(), "");
    assert_eq!(input.sent_history().len(), 2);
}
