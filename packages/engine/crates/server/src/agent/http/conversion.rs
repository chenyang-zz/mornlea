use super::*;

pub(super) fn typed_memory_state(value: &Json) -> Result<MemoryState, ServerError> {
    let revision = value.get("revision").and_then(Json::as_u64).unwrap_or(0);
    if revision == 0 {
        return Ok(MemoryState::Absent);
    }
    Ok(MemoryState::Present {
        revision: NonZeroU64::new(revision).ok_or_else(invalid_schema)?,
        operation_id: OperationId::try_from_bytes(
            parse_canonical_uuid(
                value
                    .get("operation_id")
                    .map(Json::as_str)
                    .unwrap_or_default(),
            )
            .ok_or_else(invalid_schema)?,
        )
        .map_err(|_| invalid_schema())?,
        summary: value
            .get("summary")
            .map(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

/// Builds the typed plan from a decoded plan object.
pub(super) fn typed_plan(value: &Json) -> Result<AgentPlan, ServerError> {
    let summary = value
        .get("summary")
        .map(Json::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut steps = Vec::new();
    for step in value.get("steps").map(Json::as_array).unwrap_or(&[]) {
        let kind = step.get("kind").map(Json::as_str).unwrap_or_default();
        let integer = |name: &str| -> Result<i32, ServerError> {
            Ok(position_integer(step.get(name).unwrap_or(&Json::Null))? as i32)
        };
        match kind {
            "go_to" => steps.push(PlanStep::GoTo {
                x: integer("x")?,
                y: integer("y")?,
                z: integer("z")?,
            }),
            "mine" => steps.push(PlanStep::Mine {
                x: integer("x")?,
                y: integer("y")?,
                z: integer("z")?,
            }),
            "place" => {
                let block = step.get("block").map(Json::as_str).unwrap_or_default();
                let found = PLAN_BLOCKS
                    .iter()
                    .find(|(name, _)| *name == block)
                    .map(|(_, kind)| *kind)
                    .ok_or_else(invalid_schema)?;
                steps.push(PlanStep::Place {
                    x: integer("x")?,
                    y: integer("y")?,
                    z: integer("z")?,
                    block: found,
                })
            }
            "follow" => steps.push(PlanStep::Follow {
                player_id: PlayerId::try_from_bytes(
                    parse_canonical_uuid(
                        step.get("player_id").map(Json::as_str).unwrap_or_default(),
                    )
                    .ok_or_else(invalid_schema)?,
                )
                .map_err(|_| invalid_schema())?,
            }),
            _ => return Err(invalid_schema()),
        }
    }
    AgentPlan::try_new(summary, steps).map_err(|_| unavailable())
}
