//! Executable `save.companion` legacy decode routes for `storage`.
//!
//! Node 4.6a seeds v1..v4 migration evidence. The shared dispatcher in
//! `storage_corpus.rs` delegates here once the controller registers the
//! reviewed routes against integrated manifest assets.

use super::value_digest::{Value, value_sha256};
use crate::runtime_corpus::{FrozenCase, InputFormat};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::path::PathBuf;
use storage::{
    COMPANION_PLAN_STEP_FOLLOW, COMPANION_PLAN_STEP_GO_TO, COMPANION_PLAN_STEP_MINE,
    COMPANION_PLAN_STEP_PLACE, CompanionBody, CompanionSave, Inventory, ItemStack, PlanStep,
    PlayerId, StorageError, StoredCompanionLifecycle, StoredCompanionQueue, StoredCompanionTask,
    StoredCompanions, companions_encoded_len, decode_companions, encode_companions_into,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CompanionRoute {
    pub family: &'static str,
    pub version: &'static str,
    pub operation: &'static str,
}

/// Routes the companion module executes once reviewed assets are integrated.
pub const COMPANION_REGISTERED_ROUTES: &[CompanionRoute] = &[
    CompanionRoute {
        family: "save.companion",
        version: "1",
        operation: "decode",
    },
    CompanionRoute {
        family: "save.companion",
        version: "2",
        operation: "decode",
    },
    CompanionRoute {
        family: "save.companion",
        version: "3",
        operation: "decode",
    },
    CompanionRoute {
        family: "save.companion",
        version: "4",
        operation: "decode",
    },
    CompanionRoute {
        family: "save.companion",
        version: "5",
        operation: "decode",
    },
    CompanionRoute {
        family: "save.companion",
        version: "5",
        operation: "encode",
    },
];

/// Current-schema v5 cases exported in node 4.6b (integrated separately).
pub fn companion_current_case(id: &str) -> bool {
    id == "save.companion/5/decode/v5-fixture"
        || id == "save.companion/5/decode/v5-roundtrip-alt"
        || id == "save.companion/5/decode/max-legal-size"
        || id == "save.companion/5/encode/v5-canonical"
        || id == "save.companion/5/encode/capacity-minus-one"
}

/// Adversarial v5 decode cases exported in node 4.6b (integrated separately).
pub fn companion_adversarial_case(id: &str) -> bool {
    id.starts_with("save.companion/5/decode/body-count-")
        || id == "save.companion/5/decode/active-count-five"
        || id == "save.companion/5/decode/duplicate-lifecycle"
        || id == "save.companion/5/decode/missing-lifecycle"
        || id == "save.companion/5/decode/orphan-queue"
        || id == "save.companion/5/decode/inactive-queue"
        || id == "save.companion/5/decode/command-over-limit"
        || id == "save.companion/5/decode/plan-steps-over-limit"
        || id == "save.companion/5/decode/fifo-over-limit"
        || id == "save.companion/5/decode/summary-over-limit"
        || id == "save.companion/5/decode/invalid-version-zero"
        || id == "save.companion/5/decode/invalid-version-future"
        || id == "save.companion/5/decode/truncated-header"
        || id == "save.companion/5/decode/trailing-byte"
        || id == "save.companion/5/decode/corrupt-crc"
        || id == "save.companion/5/decode/malformed-uuid"
}

pub fn companion_legacy_case(id: &str) -> bool {
    id.starts_with("save.companion/1/decode/")
        || id.starts_with("save.companion/2/decode/")
        || id.starts_with("save.companion/3/decode/")
        || id.starts_with("save.companion/4/decode/")
}

fn route_is_registered(case: &FrozenCase) -> bool {
    COMPANION_REGISTERED_ROUTES.iter().any(|route| {
        route.family == case.family
            && route.version == case.version
            && route.operation == case.operation
    })
}

fn companion_schema_version(input: &[u8]) -> Result<u32, String> {
    if input.len() < 12 {
        return Err("input shorter than schema header".to_string());
    }
    Ok(u32::from_le_bytes(
        input[8..12].try_into().expect("slice length"),
    ))
}

fn storage_error_category(err: &StorageError) -> Option<&'static str> {
    match err {
        StorageError::Corrupt(_) => Some("corrupt"),
        StorageError::FutureVersion(_) => Some("future_version"),
        StorageError::OutputTooSmall { .. } => Some("output_too_small"),
    }
}

fn vec3_value(values: [f32; 3]) -> Value {
    Value::Array(vec![
        Value::F32(values[0]),
        Value::F32(values[1]),
        Value::F32(values[2]),
    ])
}

fn item_stack_value(stack: &ItemStack) -> Value {
    let mut fields = BTreeMap::new();
    fields.insert("count".to_string(), Value::Unsigned(stack.count as u64));
    fields.insert(
        "durability".to_string(),
        Value::Unsigned(stack.durability as u64),
    );
    fields.insert("item".to_string(), Value::Unsigned(stack.item as u64));
    Value::Object(fields)
}

fn inventory_value(inventory: &Inventory) -> Value {
    let hotbar_slots = inventory
        .hotbar
        .slots
        .iter()
        .map(item_stack_value)
        .collect::<Vec<_>>();
    let mut hotbar = BTreeMap::new();
    hotbar.insert(
        "selected".to_string(),
        Value::Unsigned(inventory.hotbar.selected as u64),
    );
    hotbar.insert("slots".to_string(), Value::Array(hotbar_slots));
    let backpack = inventory
        .backpack
        .iter()
        .map(item_stack_value)
        .collect::<Vec<_>>();
    let mut fields = BTreeMap::new();
    fields.insert("backpack".to_string(), Value::Array(backpack));
    fields.insert("hotbar".to_string(), Value::Object(hotbar));
    Value::Object(fields)
}

fn companion_body_value(body: &CompanionBody) -> Value {
    let mut fields = BTreeMap::new();
    fields.insert(
        "dimension".to_string(),
        Value::Signed(body.dimension as i64),
    );
    fields.insert("id".to_string(), Value::Bytes(body.id.to_bytes().to_vec()));
    fields.insert("inventory".to_string(), inventory_value(&body.inventory));
    fields.insert("pitch".to_string(), Value::F32(body.pitch));
    fields.insert("position".to_string(), vec3_value(body.position));
    fields.insert("yaw".to_string(), Value::F32(body.yaw));
    Value::Object(fields)
}

fn plan_step_value(step: &PlanStep) -> Value {
    let (kind, target, block, player_id) = match step {
        PlanStep::GoTo(target) => (
            COMPANION_PLAN_STEP_GO_TO,
            Some(*target),
            0,
            PlayerId::default(),
        ),
        PlanStep::Mine(target) => (
            COMPANION_PLAN_STEP_MINE,
            Some(*target),
            0,
            PlayerId::default(),
        ),
        PlanStep::Place { target, block } => (
            COMPANION_PLAN_STEP_PLACE,
            Some(*target),
            *block,
            PlayerId::default(),
        ),
        PlanStep::Follow(player_id) => (COMPANION_PLAN_STEP_FOLLOW, None, 0, *player_id),
    };
    let (x, y, z) = target.map_or((0, 0, 0), |target| (target.x(), target.y(), target.z()));
    let mut fields = BTreeMap::new();
    fields.insert("block".to_string(), Value::Unsigned(block as u64));
    fields.insert("kind".to_string(), Value::Unsigned(kind as u64));
    fields.insert(
        "player_id".to_string(),
        Value::Bytes(player_id.to_bytes().to_vec()),
    );
    fields.insert("x".to_string(), Value::Signed(x as i64));
    fields.insert("y".to_string(), Value::Signed(y as i64));
    fields.insert("z".to_string(), Value::Signed(z as i64));
    Value::Object(fields)
}

fn companion_task_value(task: &StoredCompanionTask) -> Value {
    let steps: Vec<Value> = task.plan_steps.iter().map(plan_step_value).collect();
    let mut fields = BTreeMap::new();
    fields.insert("command".to_string(), Value::Utf8(task.command.clone()));
    fields.insert(
        "deadline_ticks".to_string(),
        Value::Unsigned(task.deadline_ticks),
    );
    fields.insert(
        "fail_reason".to_string(),
        Value::Unsigned(task.fail_reason as u64),
    );
    fields.insert("plan_steps".to_string(), Value::Array(steps));
    fields.insert("start_tick".to_string(), Value::Unsigned(task.start_tick));
    fields.insert("state".to_string(), Value::Unsigned(task.state as u64));
    fields.insert(
        "step_index".to_string(),
        Value::Signed(task.step_index as i64),
    );
    Value::Object(fields)
}

fn companion_queue_value(queue: &StoredCompanionQueue) -> Value {
    let pending: Vec<Value> = queue
        .pending
        .iter()
        .map(|entry| Value::Utf8(entry.clone()))
        .collect();
    let current = if queue.has_current {
        companion_task_value(&queue.current)
    } else {
        Value::Null
    };
    let mut fields = BTreeMap::new();
    fields.insert("current".to_string(), current);
    fields.insert("has_current".to_string(), Value::Bool(queue.has_current));
    fields.insert("id".to_string(), Value::Bytes(queue.id.to_bytes().to_vec()));
    fields.insert("pending".to_string(), Value::Array(pending));
    // The frozen Go digest includes an empty queue summary. Only the v5 lifecycle stores text.
    fields.insert("summary".to_string(), Value::Utf8(String::new()));
    Value::Object(fields)
}

fn companion_lifecycle_value(lifecycle: &StoredCompanionLifecycle) -> Value {
    let mut fields = BTreeMap::new();
    fields.insert("active".to_string(), Value::Bool(lifecycle.active));
    fields.insert(
        "id".to_string(),
        Value::Bytes(lifecycle.id.to_bytes().to_vec()),
    );
    fields.insert(
        "memory_epoch".to_string(),
        Value::Unsigned(lifecycle.memory_epoch),
    );
    fields.insert(
        "memory_operation_id".to_string(),
        Value::Bytes(lifecycle.memory_operation_id.to_bytes().to_vec()),
    );
    fields.insert(
        "memory_revision".to_string(),
        Value::Unsigned(lifecycle.memory_revision),
    );
    fields.insert(
        "summary".to_string(),
        Value::Utf8(lifecycle.summary.clone()),
    );
    fields.insert(
        "tombstone_operation_id".to_string(),
        Value::Bytes(lifecycle.tombstone_operation_id.to_bytes().to_vec()),
    );
    Value::Object(fields)
}

pub fn companions_value(stored: &StoredCompanions) -> Value {
    let records: Vec<Value> = stored.records.iter().map(companion_body_value).collect();
    let lifecycles: Vec<Value> = stored
        .lifecycles
        .iter()
        .map(companion_lifecycle_value)
        .collect();
    let queues: Vec<Value> = stored.queues.iter().map(companion_queue_value).collect();
    let mut fields = BTreeMap::new();
    fields.insert(
        "agent_namespace_id".to_string(),
        Value::Bytes(stored.agent_namespace_id.to_bytes().to_vec()),
    );
    fields.insert("lifecycles".to_string(), Value::Array(lifecycles));
    fields.insert("queues".to_string(), Value::Array(queues));
    fields.insert("records".to_string(), Value::Array(records));
    fields.insert("revision".to_string(), Value::Unsigned(stored.revision));
    fields.insert(
        "source_schema".to_string(),
        Value::Unsigned(stored.source_schema as u64),
    );
    Value::Object(fields)
}

fn expected_value_digest(case: &FrozenCase, value: &Value) -> Result<(), String> {
    let expected = case
        .normalized
        .get("value_sha256")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| format!("case {} missing value_sha256", case.id))?;
    let actual = value_sha256(value);
    if actual != expected {
        return Err(format!(
            "case {} value digest mismatch: got {actual}, want {expected}",
            case.id
        ));
    }
    Ok(())
}

fn assert_ok_outcome(case: &FrozenCase) -> Result<(), String> {
    match case.normalized.get("kind").and_then(JsonValue::as_str) {
        Some("ok") => Ok(()),
        _ => Err(format!("case {} expected kind ok", case.id)),
    }
}

fn assert_error_category(case: &FrozenCase, category: &str) -> Result<(), String> {
    if case.normalized.get("kind").and_then(JsonValue::as_str) != Some("error") {
        return Err(format!("case {} expected kind error", case.id));
    }
    match case.normalized.get("category").and_then(JsonValue::as_str) {
        Some(value) if value == category => Ok(()),
        other => Err(format!(
            "case {} category mismatch: got {:?}, want {category}",
            case.id, other
        )),
    }
}

#[allow(dead_code)]
pub fn execute_companion_cases(cases: &[FrozenCase]) {
    if cases.is_empty() {
        panic!("companion corpus selection executed zero cases");
    }
    for case in cases {
        assert_eq!(
            case.family, "save.companion",
            "case {} is not a save.companion row",
            case.id
        );
        assert_eq!(
            case.input_format,
            InputFormat::Binary,
            "case {} must use binary input",
            case.id
        );
        assert!(
            route_is_registered(case),
            "unregistered companion route {}/{}/{} for case {}",
            case.family,
            case.version,
            case.operation,
            case.id
        );
        execute_companion_case(case).unwrap_or_else(|err| {
            panic!("case {} failed: {err}", case.id);
        });
    }
}

#[derive(Debug)]
struct CompanionArguments {
    capacity: Option<u32>,
}

fn parse_companion_arguments(case: &FrozenCase) -> Result<CompanionArguments, String> {
    let obj = case
        .arguments
        .as_object()
        .ok_or_else(|| format!("case {} arguments must be an object", case.id))?;
    let capacity = match obj.get("capacity") {
        None => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .ok_or_else(|| format!("case {} capacity must be u32", case.id))?,
        ),
    };
    Ok(CompanionArguments { capacity })
}

fn stored_to_save(stored: &StoredCompanions) -> CompanionSave {
    CompanionSave {
        revision: stored.revision,
        agent_namespace_id: stored.agent_namespace_id,
        records: stored.records.clone(),
        lifecycles: stored.lifecycles.clone(),
        queues: stored.queues.clone(),
    }
}

fn assert_output_too_small_fields(
    case: &FrozenCase,
    needed: usize,
    available: usize,
) -> Result<(), String> {
    let want_needed = case
        .normalized
        .get("needed")
        .and_then(JsonValue::as_u64)
        .ok_or_else(|| format!("case {} missing needed", case.id))?;
    let want_available = case
        .normalized
        .get("available")
        .and_then(JsonValue::as_u64)
        .ok_or_else(|| format!("case {} missing available", case.id))?;
    if needed as u64 != want_needed || available as u64 != want_available {
        return Err(format!(
            "case {} output_too_small fields mismatch: got needed {needed} available {available}, want needed {want_needed} available {want_available}",
            case.id
        ));
    }
    Ok(())
}

pub fn execute_companion_case(case: &FrozenCase) -> Result<(), String> {
    let args = parse_companion_arguments(case)?;
    if super::retired_input(case) && case.normalized["kind"] == "ok" {
        return super::reject_retired(case, decode_companions(&case.input));
    }
    match case.operation.as_str() {
        "decode" => execute_companion_decode(case),
        "encode" => execute_companion_encode(case, &args),
        other => Err(format!("unsupported companion operation {other}")),
    }
}

fn execute_companion_decode(case: &FrozenCase) -> Result<(), String> {
    let schema = companion_schema_version(&case.input)?;
    let want_version: u32 = case
        .version
        .parse()
        .map_err(|_| format!("case {} has invalid version", case.id))?;
    match decode_companions(&case.input) {
        Ok(stored) => {
            assert_ok_outcome(case)?;
            if schema != want_version {
                return Err(format!(
                    "case {} accepted input schema {schema}, want {want_version}",
                    case.id
                ));
            }
            expected_value_digest(case, &companions_value(&stored))
        }
        Err(err) => {
            let category = storage_error_category(&err)
                .ok_or_else(|| format!("unclassified rejection: {err}"))?;
            assert_error_category(case, category)
        }
    }
}

fn execute_companion_encode(case: &FrozenCase, args: &CompanionArguments) -> Result<(), String> {
    let stored = decode_companions(&case.input).map_err(|err| err.to_string())?;
    let digest_value = companions_value(&stored);
    let save = stored_to_save(&stored);
    let needed = companions_encoded_len(&save).map_err(|err| err.to_string())?;
    let buf_len = super::checked_output_capacity(case, args.capacity, needed)?;
    let mut encoded = vec![0u8; buf_len];
    let written = match encode_companions_into(&save, &mut encoded) {
        Err(StorageError::OutputTooSmall {
            needed: want_needed,
            available: want_available,
        }) => {
            assert_error_category(case, "output_too_small")?;
            assert_output_too_small_fields(case, want_needed, want_available)?;
            return Ok(());
        }
        Err(err) => return Err(err.to_string()),
        Ok(len) => len,
    };
    encoded.truncate(written);
    assert_ok_outcome(case)?;
    expected_value_digest(case, &digest_value)?;
    if let Some(length) = case.normalized.get("length").and_then(JsonValue::as_u64)
        && length as usize != encoded.len()
    {
        return Err(format!(
            "case {} encoded length {}, want {}",
            case.id,
            encoded.len(),
            length
        ));
    }
    if let Some(expected) = &case.encoded
        && expected.as_slice() != encoded.as_slice()
    {
        return Err(format!("case {} encoded bytes mismatch", case.id));
    }
    let round = decode_companions(&encoded).map_err(|err| err.to_string())?;
    if round.source_schema != 5 {
        return Err(format!(
            "case {} encoded output schema {}",
            case.id, round.source_schema
        ));
    }
    Ok(())
}

fn read_go_fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../../../packages/server/storage/companion/testdata/{name}"
    ));
    std::fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn companion_arguments_json() -> JsonValue {
        JsonValue::Object(serde_json::Map::new())
    }

    fn companion_corrupt_crc_wire(wire: &[u8]) -> Vec<u8> {
        let mut out = wire.to_vec();
        if out.len() >= 32 {
            out[28] ^= 0xff;
        }
        out
    }

    fn decode_ok_case(id: &str, version: &str, input: Vec<u8>) -> FrozenCase {
        let stored = decode_companions(&input)
            .unwrap_or_else(|err| panic!("case {id} decode fixture: {err}"));
        FrozenCase {
            id: id.to_string(),
            family: "save.companion".to_string(),
            version: version.to_string(),
            consumer: crate::runtime_corpus::CorpusConsumer::Storage,
            packet_key: None,
            operation: "decode".to_string(),
            arguments: companion_arguments_json(),
            input_format: InputFormat::Binary,
            input: input.clone(),
            input_json: None,
            normalized: serde_json::json!({
                "kind": "ok",
                "category": "save",
                "value_sha256": value_sha256(&companions_value(&stored))
            }),
            encoded: None,
            category: "save".to_string(),
        }
    }

    fn decode_error_case(id: &str, version: &str, input: Vec<u8>, category: &str) -> FrozenCase {
        FrozenCase {
            id: id.to_string(),
            family: "save.companion".to_string(),
            version: version.to_string(),
            consumer: crate::runtime_corpus::CorpusConsumer::Storage,
            packet_key: None,
            operation: "decode".to_string(),
            arguments: companion_arguments_json(),
            input_format: InputFormat::Binary,
            input,
            input_json: None,
            normalized: serde_json::json!({
                "kind": "error",
                "category": category
            }),
            encoded: None,
            category: category.to_string(),
        }
    }

    #[test]
    fn companion_current_case_ids_recognized() {
        assert!(companion_current_case("save.companion/5/decode/v5-fixture"));
        assert!(!companion_current_case(
            "save.companion/4/decode/v4-fixture"
        ));
    }

    #[test]
    fn companion_adversarial_case_ids_recognized() {
        assert!(companion_adversarial_case(
            "save.companion/5/decode/corrupt-crc"
        ));
        assert!(!companion_adversarial_case(
            "save.companion/5/decode/v5-fixture"
        ));
    }

    #[test]
    fn companion_current_executes_fixture_cases() {
        let golden = read_go_fixture("companions-v5.bin");
        let case = decode_ok_case("save.companion/5/decode/v5-fixture", "5", golden);
        execute_companion_case(&case).expect("v5 golden fixture");
    }

    #[test]
    fn companion_adversarial_executes_fixture_cases() {
        let golden = read_go_fixture("companions-v5.bin");
        let case = decode_error_case(
            "save.companion/5/decode/corrupt-crc",
            "5",
            companion_corrupt_crc_wire(&golden),
            "corrupt",
        );
        execute_companion_case(&case).expect("corrupt crc adversarial fixture");
    }

    #[test]
    fn companion_current_queue_owner_digest_mutation_fails_comparison() {
        let golden = read_go_fixture("companions-v5.bin");
        let mut stale = decode_companions(&golden).expect("decode v5");
        if let Some(queue) = stale.queues.first_mut() {
            queue.id = storage::PlayerId::from_bytes([0; 16]);
        }
        let mut case = decode_ok_case("save.companion/5/decode/v5-fixture", "5", golden);
        case.normalized = serde_json::json!({
            "kind": "ok",
            "category": "save",
            "value_sha256": value_sha256(&companions_value(&stale))
        });
        let err = execute_companion_case(&case).expect_err("stale queue owner digest must fail");
        assert!(
            err.contains("value digest mismatch"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn companion_current_fifo_digest_mutation_fails_comparison() {
        let golden = read_go_fixture("companions-v5.bin");
        let mut stale = decode_companions(&golden).expect("decode v5");
        if let Some(queue) = stale.queues.first_mut()
            && let Some(entry) = queue.pending.first_mut()
        {
            entry.push('x');
        }
        let mut case = decode_ok_case("save.companion/5/decode/v5-fixture", "5", golden);
        case.normalized = serde_json::json!({
            "kind": "ok",
            "category": "save",
            "value_sha256": value_sha256(&companions_value(&stale))
        });
        let err = execute_companion_case(&case).expect_err("stale fifo digest must fail");
        assert!(
            err.contains("value digest mismatch"),
            "unexpected error: {err}"
        );
    }
}
