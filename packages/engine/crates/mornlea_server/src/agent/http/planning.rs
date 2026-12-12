use super::*;

/// Decodes the MCP plan object: bounded summary, 1..=5000 steps, the step
/// oneOf, and a follow that may only close the plan.
pub(super) fn decode_plan(value: &Json) -> Result<Json, ServerError> {
    let fields = object_keys(value, &["summary", "steps"])?;
    if !valid_non_blank_text(field(&fields, "summary")?.as_str(), 512) {
        return Err(invalid_schema());
    }
    if !matches!(field(&fields, "steps")?, Json::Array(_)) {
        return Err(invalid_schema());
    }
    let steps = field(&fields, "steps")?.as_array();
    if steps.is_empty() || steps.len() > 5000 {
        return Err(invalid_schema());
    }
    for (index, step) in steps.iter().enumerate() {
        let Json::Object(entries) = step else {
            return Err(invalid_schema());
        };
        let keys: Vec<&str> = entries.iter().map(|(key, _)| key.as_str()).collect();
        let kind = step.get("kind").map(Json::as_str).unwrap_or_default();
        match kind {
            "go_to" | "mine" => {
                if keys.len() != 4
                    || !keys.contains(&"x")
                    || !keys.contains(&"y")
                    || !keys.contains(&"z")
                {
                    return Err(invalid_schema());
                }
                let y = position_integer(step.get("y").unwrap_or(&Json::Null))?;
                if !(-64..=319).contains(&y) {
                    return Err(invalid_schema());
                }
                position_integer(step.get("x").unwrap_or(&Json::Null))?;
                position_integer(step.get("z").unwrap_or(&Json::Null))?;
            }
            "place" => {
                if keys.len() != 5 || !keys.contains(&"block") {
                    return Err(invalid_schema());
                }
                let y = position_integer(step.get("y").unwrap_or(&Json::Null))?;
                if !(-64..=319).contains(&y) {
                    return Err(invalid_schema());
                }
                position_integer(step.get("x").unwrap_or(&Json::Null))?;
                position_integer(step.get("z").unwrap_or(&Json::Null))?;
                let block = step.get("block").map(Json::as_str).unwrap_or_default();
                if !PLAN_BLOCKS.iter().any(|(name, _)| *name == block) {
                    return Err(invalid_schema());
                }
            }
            "follow" => {
                if keys.len() != 2 || index + 1 != steps.len() {
                    return Err(invalid_schema());
                }
                parse_canonical_uuid(step.get("player_id").map(Json::as_str).unwrap_or_default())
                    .ok_or_else(invalid_schema)?;
            }
            _ => return Err(invalid_schema()),
        }
    }
    Ok(value.clone())
}
