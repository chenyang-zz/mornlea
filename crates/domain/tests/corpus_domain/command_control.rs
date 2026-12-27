use super::support::{
    DispatchError, ExecutedCase, JsonMap, assert_domain_normalized, execute_topic, input_object,
    invalid_case, normalize_f32, normalize_u64, normalized_error, normalized_ok, parse_f32_token,
    required_bool, required_i8, required_i32, required_string, required_u8, required_u64,
};
use crate::runtime_corpus::{CorpusConsumer, FrozenCase};
use domain::{
    ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, Dimension, DomainError, HeldActions,
    HotbarSlot, LookAngles, Movement, PlacementIntent, PlayerControl, PlayerControlParts,
    ResyncIntent,
};
use serde_json::Value;

pub const EXPECTED_COUNT: usize = 28;

const RULES: &[&str] = &[
    "player-input",
    "place-block",
    "select-hotbar",
    "chunk-resync",
    "till-soil",
    "bone-meal",
    "collect-water",
    "place-water",
    "open-container",
];

pub fn owns(case: &FrozenCase) -> bool {
    if case.consumer != CorpusConsumer::Domain || case.family != "domain.command_control" {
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
        "player-input" => execute_player_input(case, input),
        "place-block" => execute_place_block(case, input),
        "select-hotbar" => execute_select_hotbar(case, input),
        "chunk-resync" => execute_chunk_resync(case, input),
        "till-soil" => execute_ray(case, input, RayRule::TillSoil),
        "bone-meal" => execute_ray(case, input, RayRule::BoneMeal),
        "collect-water" => execute_ray(case, input, RayRule::CollectWater),
        "place-water" => execute_ray(case, input, RayRule::PlaceWater),
        "open-container" => execute_ray(case, input, RayRule::OpenContainer),
        unknown => Err(invalid_case(
            case,
            format!("unknown control rule '{unknown}'"),
        )),
    }
}

struct PlayerInputRequest {
    sequence: u64,
    movement: Movement,
    yaw: f32,
    pitch: f32,
    actions: HeldActions,
}

fn execute_player_input(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let move_x = required_i8(case, input, "move_x")?;
    let move_z = required_i8(case, input, "move_z")?;
    let jump = required_bool(case, input, "jump")?;
    let yaw = required_angle(case, input, "yaw")?;
    let pitch = required_angle(case, input, "pitch")?;
    let mining = required_bool(case, input, "mining")?;
    let eating = required_bool(case, input, "eating")?;
    let sprinting = required_bool(case, input, "sprinting")?;
    let sneaking = required_bool(case, input, "sneaking")?;
    let request = PlayerInputRequest {
        sequence,
        movement: Movement {
            move_x,
            move_z,
            jump,
        },
        yaw,
        pitch,
        actions: HeldActions {
            primary: mining,
            eating,
            sprinting,
            sneaking,
        },
    };

    let classified = player_input_rule(request.yaw, request.pitch);
    let look = LookAngles::try_new(request.yaw, request.pitch);

    match classified {
        Some(expected) => match look {
            Err(error) if error == expected.error => normalized_error(
                case,
                expected.category,
                expected.rule,
                player_input_projection(&request),
            ),
            _ => Err(classification_conflict(case, "player-input", expected.rule)),
        },
        None => match look {
            Ok(look) => {
                let control = PlayerControl::new(PlayerControlParts {
                    movement: request.movement,
                    look,
                    actions: request.actions,
                });
                let envelope = wrap(sequence, Command::PlayerInput(control))
                    .map_err(|_| classification_conflict(case, "player-input", ""))?;

                let movement = control.movement();
                let look = control.look();
                let actions = control.actions();
                let mut fields = JsonMap::new();
                fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
                fields.insert("move_x".to_string(), Value::from(movement.move_x));
                fields.insert("move_z".to_string(), Value::from(movement.move_z));
                fields.insert("jump".to_string(), Value::Bool(movement.jump));
                fields.insert("yaw".to_string(), normalize_f32(look.yaw()));
                fields.insert("pitch".to_string(), normalize_f32(look.pitch()));
                fields.insert("mining".to_string(), Value::Bool(actions.primary));
                fields.insert("eating".to_string(), Value::Bool(actions.eating));
                fields.insert("sprinting".to_string(), Value::Bool(actions.sprinting));
                fields.insert("sneaking".to_string(), Value::Bool(actions.sneaking));
                Ok(normalized_ok("player-input", fields))
            }
            Err(_) => Err(classification_conflict(case, "player-input", "")),
        },
    }
}

fn execute_place_block(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let yaw = required_angle(case, input, "yaw")?;
    let pitch = required_angle(case, input, "pitch")?;
    let slot = required_u8(case, input, "slot")?;

    let classified = place_block_rule(yaw, pitch, slot);

    match classified {
        Some(expected) => {
            let constructed = LookAngles::try_new(yaw, pitch)
                .and_then(|look| PlacementIntent::try_new(look, slot));
            match constructed {
                Err(error) if error == expected.error => normalized_error(
                    case,
                    expected.category,
                    expected.rule,
                    place_block_projection(sequence, yaw, pitch, slot),
                ),
                _ => Err(classification_conflict(case, "place-block", expected.rule)),
            }
        }
        None => match LookAngles::try_new(yaw, pitch)
            .and_then(|look| PlacementIntent::try_new(look, slot))
        {
            Ok(intent) => {
                let envelope = wrap(sequence, Command::PlaceBlock(intent))
                    .map_err(|_| classification_conflict(case, "place-block", ""))?;
                let look = intent.look();
                let mut fields = JsonMap::new();
                fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
                fields.insert("yaw".to_string(), normalize_f32(look.yaw()));
                fields.insert("pitch".to_string(), normalize_f32(look.pitch()));
                fields.insert("slot".to_string(), Value::from(intent.slot().get()));
                Ok(normalized_ok("place-block", fields))
            }
            Err(_) => Err(classification_conflict(case, "place-block", "")),
        },
    }
}

fn execute_select_hotbar(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let slot = required_u8(case, input, "slot")?;

    match select_hotbar_rule(slot) {
        Some(expected) => match HotbarSlot::new(slot) {
            Err(error) if error == expected.error => normalized_error(
                case,
                expected.category,
                expected.rule,
                select_hotbar_projection(sequence, slot),
            ),
            _ => Err(classification_conflict(
                case,
                "select-hotbar",
                expected.rule,
            )),
        },
        None => match HotbarSlot::new(slot) {
            Ok(hotbar) => {
                let envelope = wrap(sequence, Command::SelectHotbar(hotbar))
                    .map_err(|_| classification_conflict(case, "select-hotbar", ""))?;
                let mut fields = JsonMap::new();
                fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
                fields.insert("slot".to_string(), Value::from(hotbar.get()));
                Ok(normalized_ok("select-hotbar", fields))
            }
            Err(_) => Err(classification_conflict(case, "select-hotbar", "")),
        },
    }
}

fn execute_chunk_resync(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let dimension = required_i32(case, input, "dimension")?;
    let chunk_x = required_i32(case, input, "chunk_x")?;
    let chunk_z = required_i32(case, input, "chunk_z")?;
    let have_revision = required_u64(case, input, "have_revision")?;

    let chunk = ChunkPos::new(chunk_x, chunk_z);
    let classified = chunk_resync_rule(dimension);

    match classified {
        Some(expected) => {
            if let Ok(id) = u8::try_from(dimension) {
                match ResyncIntent::try_new(id, chunk, have_revision) {
                    Err(error) if error == expected.error => {}
                    _ => {
                        return Err(classification_conflict(case, "chunk-resync", expected.rule));
                    }
                }
            }
            normalized_error(
                case,
                expected.category,
                expected.rule,
                chunk_resync_projection(sequence, dimension, chunk_x, chunk_z, have_revision),
            )
        }
        None => {
            let id = u8::try_from(dimension)
                .map_err(|_| classification_conflict(case, "chunk-resync", ""))?;
            match ResyncIntent::try_new(id, chunk, have_revision) {
                Ok(intent) => {
                    let envelope = wrap(sequence, Command::Resync(intent))
                        .map_err(|_| classification_conflict(case, "chunk-resync", ""))?;
                    let intent_chunk = intent.chunk();
                    let mut fields = JsonMap::new();
                    fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
                    fields.insert(
                        "dimension".to_string(),
                        Value::from(intent.dimension().get()),
                    );
                    fields.insert("chunk_x".to_string(), Value::from(intent_chunk.x()));
                    fields.insert("chunk_z".to_string(), Value::from(intent_chunk.z()));
                    fields.insert(
                        "have_revision".to_string(),
                        normalize_u64(intent.have_revision()),
                    );
                    Ok(normalized_ok("chunk-resync", fields))
                }
                Err(_) => Err(classification_conflict(case, "chunk-resync", "")),
            }
        }
    }
}

fn execute_ray(
    case: &FrozenCase,
    input: &JsonMap,
    rule: RayRule,
) -> Result<serde_json::Value, DispatchError> {
    let sequence = required_u64(case, input, "sequence")?;
    let yaw = required_angle(case, input, "yaw")?;
    let pitch = required_angle(case, input, "pitch")?;

    let classified = ray_rule(yaw, pitch, rule.rule_name());
    let look = LookAngles::try_new(yaw, pitch);

    match classified {
        Some(expected) => match look {
            Err(error) if error == expected.error => normalized_error(
                case,
                expected.category,
                expected.rule,
                ray_projection(sequence, yaw, pitch),
            ),
            _ => Err(classification_conflict(
                case,
                rule.category(),
                expected.rule,
            )),
        },
        None => match look {
            Ok(look) => {
                let envelope = wrap(sequence, rule.command(look))
                    .map_err(|_| classification_conflict(case, rule.category(), ""))?;
                let mut fields = JsonMap::new();
                fields.insert("sequence".to_string(), normalize_u64(envelope.sequence()));
                fields.insert("yaw".to_string(), normalize_f32(look.yaw()));
                fields.insert("pitch".to_string(), normalize_f32(look.pitch()));
                Ok(normalized_ok(rule.category(), fields))
            }
            Err(_) => Err(classification_conflict(case, rule.category(), "")),
        },
    }
}

#[derive(Clone, Copy)]
enum RayRule {
    TillSoil,
    BoneMeal,
    CollectWater,
    PlaceWater,
    OpenContainer,
}

impl RayRule {
    fn category(self) -> &'static str {
        match self {
            RayRule::TillSoil => "till-soil",
            RayRule::BoneMeal => "bone-meal",
            RayRule::CollectWater => "collect-water",
            RayRule::PlaceWater => "place-water",
            RayRule::OpenContainer => "open-container",
        }
    }

    fn rule_name(self) -> &'static str {
        match self {
            RayRule::TillSoil => "till-soil.finite_rotation",
            RayRule::BoneMeal => "bone-meal.finite_rotation",
            RayRule::CollectWater => "collect-water.finite_rotation",
            RayRule::PlaceWater => "place-water.finite_rotation",
            RayRule::OpenContainer => "open-container.finite_rotation",
        }
    }

    fn command(self, look: LookAngles) -> Command {
        match self {
            RayRule::TillSoil => Command::TillSoil(look),
            RayRule::BoneMeal => Command::BoneMeal(look),
            RayRule::CollectWater => Command::CollectWater(look),
            RayRule::PlaceWater => Command::PlaceWater(look),
            RayRule::OpenContainer => Command::OpenContainer(look),
        }
    }
}

struct Rejection {
    category: &'static str,
    rule: &'static str,
    error: DomainError,
}

fn wrap(sequence: u64, command: Command) -> Result<CommandEnvelope, DomainError> {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: 0,
        sequence,
        arrival_index: 0,
        command,
    })
}

fn required_angle(case: &FrozenCase, input: &JsonMap, key: &str) -> Result<f32, DispatchError> {
    let text = required_string(case, input, key)?;
    parse_f32_token(case, key, text)
}

fn player_input_rule(yaw: f32, pitch: f32) -> Option<Rejection> {
    finite_rotation(yaw, pitch, "player_input.finite_rotation")
}

fn place_block_rule(yaw: f32, pitch: f32, slot: u8) -> Option<Rejection> {
    if let Some(rejection) = finite_rotation(yaw, pitch, "place_block.finite_rotation") {
        return Some(rejection);
    }
    if slot >= HotbarSlot::COUNT {
        return Some(Rejection {
            category: "invalid-value",
            rule: "place_block.slot_range",
            error: DomainError::InvalidHotbarSlot,
        });
    }
    None
}

fn select_hotbar_rule(slot: u8) -> Option<Rejection> {
    if slot >= HotbarSlot::COUNT {
        return Some(Rejection {
            category: "invalid-value",
            rule: "select_hotbar.slot_range",
            error: DomainError::InvalidHotbarSlot,
        });
    }
    None
}

fn chunk_resync_rule(dimension: i32) -> Option<Rejection> {
    if dimension == i32::from(Dimension::OVERWORLD.get())
        || dimension == i32::from(Dimension::DEPTHS.get())
    {
        return None;
    }
    Some(Rejection {
        category: "invalid-enum",
        rule: "chunk_resync.dimension",
        error: DomainError::InvalidDimension,
    })
}

fn ray_rule(yaw: f32, pitch: f32, rule: &'static str) -> Option<Rejection> {
    finite_rotation(yaw, pitch, rule)
}

fn finite_rotation(yaw: f32, pitch: f32, rule: &'static str) -> Option<Rejection> {
    if yaw.is_finite() && pitch.is_finite() {
        return None;
    }
    Some(Rejection {
        category: "invalid-value",
        rule,
        error: DomainError::NonFiniteRotation,
    })
}

fn player_input_projection(request: &PlayerInputRequest) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(request.sequence));
    fields.insert("move_x".to_string(), Value::from(request.movement.move_x));
    fields.insert("move_z".to_string(), Value::from(request.movement.move_z));
    fields.insert("jump".to_string(), Value::Bool(request.movement.jump));
    fields.insert("yaw".to_string(), normalize_f32(request.yaw));
    fields.insert("pitch".to_string(), normalize_f32(request.pitch));
    fields.insert("mining".to_string(), Value::Bool(request.actions.primary));
    fields.insert("eating".to_string(), Value::Bool(request.actions.eating));
    fields.insert(
        "sprinting".to_string(),
        Value::Bool(request.actions.sprinting),
    );
    fields.insert(
        "sneaking".to_string(),
        Value::Bool(request.actions.sneaking),
    );
    fields
}

fn place_block_projection(sequence: u64, yaw: f32, pitch: f32, slot: u8) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(sequence));
    fields.insert("yaw".to_string(), normalize_f32(yaw));
    fields.insert("pitch".to_string(), normalize_f32(pitch));
    fields.insert("slot".to_string(), Value::from(slot));
    fields
}

fn select_hotbar_projection(sequence: u64, slot: u8) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(sequence));
    fields.insert("slot".to_string(), Value::from(slot));
    fields
}

fn chunk_resync_projection(
    sequence: u64,
    dimension: i32,
    chunk_x: i32,
    chunk_z: i32,
    have_revision: u64,
) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(sequence));
    fields.insert("dimension".to_string(), Value::from(dimension));
    fields.insert("chunk_x".to_string(), Value::from(chunk_x));
    fields.insert("chunk_z".to_string(), Value::from(chunk_z));
    fields.insert("have_revision".to_string(), normalize_u64(have_revision));
    fields
}

fn ray_projection(sequence: u64, yaw: f32, pitch: f32) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("sequence".to_string(), normalize_u64(sequence));
    fields.insert("yaw".to_string(), normalize_f32(yaw));
    fields.insert("pitch".to_string(), normalize_f32(pitch));
    fields
}

fn classification_conflict(case: &FrozenCase, subject: &str, rule: &str) -> DispatchError {
    let classified = if rule.is_empty() { "accept" } else { rule };
    invalid_case(
        case,
        format!("{subject} classification '{classified}' disagrees with the Rust constructor"),
    )
}

#[test]
fn command_control_execute_28_cases() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    for case in &executed {
        assert_domain_normalized(case);
    }
}

#[test]
fn command_control_comparator_detects_semantic_mutation() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let accepted = executed
        .into_iter()
        .find(|case| {
            case.actual.get("kind").and_then(|kind| kind.as_str()) == Some("ok")
                && case
                    .actual
                    .get("category")
                    .and_then(|category| category.as_str())
                    == Some("player-input")
        })
        .expect("one accepted player-input case");

    assert_domain_normalized(&accepted);

    let mut mutated_case = accepted.case;
    let fields = mutated_case
        .normalized
        .get_mut("fields")
        .and_then(|fields| fields.as_object_mut())
        .expect("normalized fields object");
    fields.insert("sequence".to_string(), Value::String("9999".to_string()));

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
