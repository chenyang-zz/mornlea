//! Topic module for domain.command_inventory corpus cases.

use super::support::{
    DispatchError, ExecutedCase, JsonMap, assert_domain_normalized, execute_topic, input_object,
    invalid_case, normalize_u64, normalized_error, normalized_ok, required_bool, required_i32,
    required_object, required_string, required_u8, required_u32, required_u64, value_i32,
};
use crate::runtime_corpus::{CorpusConsumer, FrozenCase};
use domain::{
    ChatIntent, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CommandText,
    ContainerKind, ContainerRef, DomainError, DragMode, HotbarSlot, MenuAction, MenuClick,
    MenuTarget,
};
use serde_json::Value;

pub const EXPECTED_COUNT: usize = 17;

const RULES: &[&str] = &[
    "close-container",
    "drop-selected-item",
    "equip-armor",
    "menu-click",
    "chat-intent",
];

pub fn owns(case: &FrozenCase) -> bool {
    if case.consumer != CorpusConsumer::Domain || case.family != "domain.command_inventory" {
        return false;
    }
    case.input_json
        .as_ref()
        .and_then(|v| v.get("rule"))
        .and_then(|v| v.as_str())
        .is_some_and(|r| RULES.contains(&r))
}

pub fn execute(case: &FrozenCase) -> Result<Value, DispatchError> {
    let input = input_object(case)?;
    match required_string(case, input, "rule")? {
        "close-container" => execute_sequence_only(case, input, "close-container"),
        "drop-selected-item" => execute_sequence_only(case, input, "drop-selected-item"),
        "equip-armor" => execute_sequence_only(case, input, "equip-armor"),
        "menu-click" => execute_menu_click(case, input),
        "chat-intent" => execute_chat_intent(case, input),
        unknown => Err(invalid_case(
            case,
            format!("unknown inventory rule '{unknown}'"),
        )),
    }
}

fn wrap(sequence: u64, command: Command) -> Result<CommandEnvelope, DomainError> {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 1,
        session: 1,
        sequence,
        arrival_index: 0,
        command,
    })
}

fn execute_sequence_only(
    case: &FrozenCase,
    input: &JsonMap,
    subject: &'static str,
) -> Result<Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let command = match subject {
        "close-container" => Command::CloseContainer,
        "drop-selected-item" => Command::DropSelectedItem,
        "equip-armor" => Command::EquipArmor,
        _ => return Err(invalid_case(case, format!("unexpected rule '{subject}'"))),
    };
    let envelope = wrap(sequence, command)
        .map_err(|err| invalid_case(case, format!("{subject} failed: {err:?}")))?;
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
    Ok(normalized_ok(subject, fields))
}

fn execute_menu_click(case: &FrozenCase, input: &JsonMap) -> Result<Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let target_obj = required_object(case, input, "target")?;
    let target_kind = required_string(case, target_obj, "kind")?;
    let target = match target_kind {
        "inventory" => MenuTarget::Inventory,
        "workbench" => MenuTarget::Workbench,
        "container" => {
            let c = required_object(case, target_obj, "container")?;
            let kind = match required_u8(case, c, "kind")? {
                0 => ContainerKind::Furnace,
                1 => ContainerKind::Chest,
                other => {
                    return Err(invalid_case(
                        case,
                        format!("unknown container kind {other}"),
                    ));
                }
            };
            let chunk = c
                .get("chunk")
                .and_then(|v| v.as_array())
                .filter(|a| a.len() == 2)
                .ok_or_else(|| invalid_case(case, "container.chunk must have 2 elements"))?;
            let cx = value_i32(case, "container.chunk[0]", &chunk[0])?;
            let cz = value_i32(case, "container.chunk[1]", &chunk[1])?;
            let slot = required_u8(case, c, "slot")?;
            let generation = required_u32(case, c, "generation")?;
            MenuTarget::Container(
                ContainerRef::try_new(ChunkPos::new(cx, cz), kind, slot, generation)
                    .map_err(|err| invalid_case(case, format!("invalid container ref: {err:?}")))?,
            )
        }
        other => return Err(invalid_case(case, format!("unknown menu target '{other}'"))),
    };

    let act_obj = required_object(case, input, "action")?;
    let act_kind = required_string(case, act_obj, "kind")?;
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(sequence));
    fields.insert("target".to_string(), Value::from(target_kind));
    fields.insert("action".to_string(), Value::from(act_kind));

    let action = match act_kind {
        "pickup" => {
            let slot = required_u8(case, act_obj, "slot")?;
            let primary = required_bool(case, act_obj, "primary")?;
            fields.insert("slot".to_string(), Value::from(slot));
            fields.insert("primary".to_string(), Value::Bool(primary));
            MenuAction::Pickup { slot, primary }
        }
        "quick-move" => {
            let slot = required_u8(case, act_obj, "slot")?;
            fields.insert("slot".to_string(), Value::from(slot));
            MenuAction::QuickMove { slot }
        }
        "swap" => {
            let slot = required_u8(case, act_obj, "slot")?;
            let hotbar = required_u8(case, act_obj, "hotbar")?;
            fields.insert("slot".to_string(), Value::from(slot));
            fields.insert("hotbar".to_string(), Value::from(hotbar));
            MenuAction::Swap {
                slot,
                hotbar: HotbarSlot::new(hotbar)
                    .map_err(|err| invalid_case(case, format!("invalid hotbar: {err:?}")))?,
            }
        }
        "throw-slot" => {
            let slot = required_u8(case, act_obj, "slot")?;
            let whole = required_bool(case, act_obj, "whole")?;
            fields.insert("slot".to_string(), Value::from(slot));
            fields.insert("whole".to_string(), Value::Bool(whole));
            MenuAction::ThrowSlot { slot, whole }
        }
        "quick-craft-start" => {
            let mode_text = required_string(case, act_obj, "mode")?;
            let mode = match mode_text {
                "even-split" => DragMode::EvenSplit,
                "single-each" => DragMode::SingleEach,
                other => return Err(invalid_case(case, format!("unknown drag mode '{other}'"))),
            };
            fields.insert("mode".to_string(), Value::from(mode_text));
            MenuAction::QuickCraftStart { mode }
        }
        "pickup-all" => {
            let slot = required_u8(case, act_obj, "slot")?;
            fields.insert("slot".to_string(), Value::from(slot));
            MenuAction::PickupAll { slot }
        }
        other => return Err(invalid_case(case, format!("unknown menu action '{other}'"))),
    };

    match MenuClick::try_new(target, action) {
        Ok(click) => {
            let _envelope = wrap(sequence, Command::MenuClick(click))
                .map_err(|err| invalid_case(case, format!("wrap failed: {err:?}")))?;
            Ok(normalized_ok("menu-click", fields))
        }
        Err(DomainError::InvalidSlot) => normalized_error(
            case,
            "invalid-value",
            "menu_click.slot_range",
            JsonMap::new(),
        ),
        Err(err) => Err(invalid_case(case, format!("unexpected error: {err:?}"))),
    }
}

fn execute_chat_intent(case: &FrozenCase, input: &JsonMap) -> Result<Value, DispatchError> {
    let text = required_string(case, input, "text")?;
    let mut fields = JsonMap::new();
    fields.insert("text".to_string(), Value::from(text));
    match CommandText::try_from_canonical(text.to_string()).and_then(ChatIntent::try_new) {
        Ok(intent) => {
            fields.insert("text".to_string(), Value::from(intent.text().as_str()));
            Ok(normalized_ok("chat-intent", fields))
        }
        Err(DomainError::InvalidText) => {
            let rule = if text.is_empty() || text.len() > 1024 || text != text.trim() {
                "chat_command.text_bounds"
            } else {
                "chat_command.control_character"
            };
            normalized_error(case, "invalid-value", rule, fields)
        }
        Err(err) => Err(invalid_case(
            case,
            format!("unexpected chat error: {err:?}"),
        )),
    }
}

#[test]
fn command_inventory_execute_cases() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    for case in &executed {
        assert_domain_normalized(case);
    }
}

#[test]
fn command_inventory_comparator_detects_semantic_mutation() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let accepted = executed
        .into_iter()
        .find(|case| {
            case.actual.get("kind").and_then(|kind| kind.as_str()) == Some("ok")
                && case
                    .actual
                    .get("category")
                    .and_then(|category| category.as_str())
                    == Some("menu-click")
        })
        .expect("one accepted menu-click case");
    assert_domain_normalized(&accepted);
    let mut mutated_case = accepted.case;
    let fields = mutated_case
        .normalized
        .get_mut("fields")
        .and_then(|fields| fields.as_object_mut())
        .expect("normalized fields object");
    fields.insert("slot".to_string(), Value::from(999));
    let mutated = ExecutedCase {
        case: mutated_case,
        actual: accepted.actual,
    };
    assert!(std::panic::catch_unwind(|| assert_domain_normalized(&mutated)).is_err());
}
