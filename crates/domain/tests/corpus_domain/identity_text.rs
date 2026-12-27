use super::support::{
    DispatchError, ExecutedCase, JsonMap, assert_domain_normalized, execute_topic, input_object,
    invalid_case, normalize_uuid, normalized_error, normalized_ok, optional_string, parse_uuid_hex,
    required_string,
};
use crate::runtime_corpus::{CorpusConsumer, FrozenCase};
use domain::{CommandText, CompanionName, DisplayName, DomainError, PlayerId, SpeechText};
use serde_json::Value;

pub const EXPECTED_COUNT: usize = 31;

const RULES: &[&str] = &[
    "player-id",
    "display-name",
    "companion-name",
    "command-text",
    "speech-text",
];

const DISPLAY_NAME_MAX_SCALARS: usize = 32;
const DISPLAY_NAME_MAX_BYTES: usize = 128;
const COMMAND_TEXT_MAX_BYTES: usize = 1024;
const SPEECH_TEXT_MAX_BYTES: usize = 256;

pub fn owns(case: &FrozenCase) -> bool {
    if case.consumer != CorpusConsumer::Domain || case.family != "domain.identity_values" {
        return false;
    }
    let rule = match case
        .input_json
        .as_ref()
        .and_then(|v| v.get("rule"))
        .and_then(|v| v.as_str())
    {
        Some(r) => r,
        None => return false,
    };
    RULES.contains(&rule)
}

pub fn execute(case: &FrozenCase) -> Result<serde_json::Value, DispatchError> {
    let input = input_object(case)?;
    let rule = required_string(case, input, "rule")?;
    match rule {
        "player-id" => execute_player_id(case, input),
        "display-name" => execute_name(case, input, NameSlot::Display),
        "companion-name" => execute_name(case, input, NameSlot::Companion),
        "command-text" => execute_bounded_text(case, input, TextSlot::Command),
        "speech-text" => execute_bounded_text(case, input, TextSlot::Speech),
        unknown => Err(invalid_case(
            case,
            format!("unknown identity/text rule '{unknown}'"),
        )),
    }
}

fn execute_player_id(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let text = optional_string(case, input, "uuid")?.unwrap_or("");
    let bytes = parse_uuid_hex(case, "uuid", text)?;
    let rule = player_id_rule(bytes);

    match PlayerId::try_from_bytes(bytes) {
        Ok(id) => {
            if !rule.is_empty() {
                return Err(classification_conflict(case, "player-id", rule));
            }
            let mut fields = JsonMap::new();
            fields.insert("uuid".to_string(), normalize_uuid(id.bytes()));
            Ok(normalized_ok("player-id", fields))
        }
        Err(error) => {
            if rule.is_empty() || error != DomainError::InvalidIdentity {
                return Err(classification_conflict(case, "player-id", rule));
            }
            let mut fields = JsonMap::new();
            fields.insert("uuid".to_string(), normalize_uuid(bytes));
            normalized_error(case, "invalid-identity", rule, fields)
        }
    }
}

fn execute_name(
    case: &FrozenCase,
    input: &JsonMap,
    slot: NameSlot,
) -> Result<serde_json::Value, DispatchError> {
    let name = required_string(case, input, "name")?;
    let rule = slot.classify(name);
    let constructed = slot.construct(name.to_string());

    if !rule.is_empty() {
        return match constructed {
            Err(DomainError::InvalidText) => {
                let mut fields = JsonMap::new();
                fields.insert("name".to_string(), Value::String(name.to_string()));
                normalized_error(case, "invalid-value", rule, fields)
            }
            _ => Err(classification_conflict(case, slot.category(), rule)),
        };
    }

    match constructed {
        Ok(value) => {
            let mut fields = JsonMap::new();
            fields.insert("name".to_string(), Value::String(value));
            Ok(normalized_ok(slot.category(), fields))
        }
        Err(_) => Err(classification_conflict(case, slot.category(), "")),
    }
}

fn execute_bounded_text(
    case: &FrozenCase,
    input: &JsonMap,
    slot: TextSlot,
) -> Result<serde_json::Value, DispatchError> {
    let text = required_string(case, input, "text")?;
    let suffix = bounded_text_rule(text, slot.max_bytes());
    let constructed = slot.construct(text.to_string());

    match suffix {
        Some(suffix) => {
            let rule = format!("{}.{suffix}", slot.subject());
            match constructed {
                Err(DomainError::InvalidText) => {
                    let mut fields = JsonMap::new();
                    fields.insert("text".to_string(), Value::String(text.to_string()));
                    normalized_error(case, "invalid-value", &rule, fields)
                }
                _ => Err(classification_conflict(case, slot.category(), &rule)),
            }
        }
        None => match constructed {
            Ok(value) => {
                let mut fields = JsonMap::new();
                fields.insert("text".to_string(), Value::String(value));
                Ok(normalized_ok(slot.category(), fields))
            }
            Err(_) => Err(classification_conflict(case, slot.category(), "")),
        },
    }
}

fn classification_conflict(case: &FrozenCase, subject: &str, rule: &str) -> DispatchError {
    let classified = if rule.is_empty() { "accept" } else { rule };
    invalid_case(
        case,
        format!("{subject} classification '{classified}' disagrees with the Rust constructor"),
    )
}

#[derive(Clone, Copy)]
enum NameSlot {
    Display,
    Companion,
}

impl NameSlot {
    fn category(self) -> &'static str {
        match self {
            NameSlot::Display => "display-name",
            NameSlot::Companion => "companion-name",
        }
    }

    fn classify(self, name: &str) -> &'static str {
        match self {
            NameSlot::Display => display_name_rule(name),
            NameSlot::Companion => companion_name_rule(name),
        }
    }

    fn construct(self, name: String) -> Result<String, DomainError> {
        match self {
            NameSlot::Display => {
                DisplayName::try_from_canonical(name).map(|value| value.as_str().to_owned())
            }
            NameSlot::Companion => {
                CompanionName::try_from_canonical(name).map(|value| value.as_str().to_owned())
            }
        }
    }
}

#[derive(Clone, Copy)]
enum TextSlot {
    Command,
    Speech,
}

impl TextSlot {
    fn max_bytes(self) -> usize {
        match self {
            TextSlot::Command => COMMAND_TEXT_MAX_BYTES,
            TextSlot::Speech => SPEECH_TEXT_MAX_BYTES,
        }
    }

    fn subject(self) -> &'static str {
        match self {
            TextSlot::Command => "command_text",
            TextSlot::Speech => "speech_text",
        }
    }

    fn category(self) -> &'static str {
        match self {
            TextSlot::Command => "command-text",
            TextSlot::Speech => "speech-text",
        }
    }

    fn construct(self, text: String) -> Result<String, DomainError> {
        match self {
            TextSlot::Command => {
                CommandText::try_from_canonical(text).map(|value| value.as_str().to_owned())
            }
            TextSlot::Speech => {
                SpeechText::try_from_canonical(text).map(|value| value.as_str().to_owned())
            }
        }
    }
}

fn player_id_rule(bytes: [u8; 16]) -> &'static str {
    if bytes == [0; 16] {
        return "player_id.nonzero";
    }
    if bytes[6] >> 4 != 4 {
        return "player_id.version_v4";
    }
    if bytes[8] & 0xc0 != 0x80 {
        return "player_id.variant_rfc4122";
    }
    ""
}

fn display_name_rule(name: &str) -> &'static str {
    let trimmed = name.trim_matches(is_go_whitespace);
    if trimmed.is_empty()
        || trimmed.chars().count() > DISPLAY_NAME_MAX_SCALARS
        || trimmed.len() > DISPLAY_NAME_MAX_BYTES
    {
        return "display_name.length_range";
    }
    if trimmed.chars().any(is_go_control) {
        return "display_name.control";
    }
    if trimmed != name {
        return "display_name.canonical_trim";
    }
    ""
}

fn companion_name_rule(name: &str) -> &'static str {
    let display = display_name_rule(name);
    if !display.is_empty() {
        return display;
    }
    if name.chars().any(is_go_whitespace) {
        return "companion_name.embedded_whitespace";
    }
    ""
}

fn bounded_text_rule(text: &str, limit: usize) -> Option<&'static str> {
    if text.is_empty() || text.len() > limit {
        return Some("byte_range");
    }
    if text.trim_matches(is_go_whitespace) != text {
        return Some("untrimmed");
    }
    if text.chars().any(is_go_control) {
        return Some("control");
    }
    None
}

fn is_go_whitespace(ch: char) -> bool {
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

fn is_go_control(ch: char) -> bool {
    matches!(ch, '\u{0000}'..='\u{001F}' | '\u{007F}'..='\u{009F}')
}

#[test]
fn identity_text_execute_31_cases() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    for case in &executed {
        assert_domain_normalized(case);
    }
}

#[test]
fn identity_text_comparator_detects_semantic_mutation() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let accepted = executed
        .into_iter()
        .find(|case| {
            case.actual.get("category").and_then(|value| value.as_str()) == Some("display-name")
        })
        .expect("one accepted display-name case");

    assert_domain_normalized(&accepted);

    let mut mutated_case = accepted.case;
    let fields = mutated_case
        .normalized
        .get_mut("fields")
        .and_then(|fields| fields.as_object_mut())
        .expect("normalized fields object");
    fields.insert("name".to_string(), Value::String("MUTATED".to_string()));

    let mutated = ExecutedCase {
        case: mutated_case,
        actual: accepted.actual,
    };
    let outcome = std::panic::catch_unwind(|| assert_domain_normalized(&mutated));
    assert!(
        outcome.is_err(),
        "a semantic mutation must fail the normalized comparison"
    );
}
