use super::*;

pub(super) fn identity_request_id(request: &AgentRequest) -> AgentRequestId {
    match request {
        AgentRequest::Acquire(base) => base.request_id,
        AgentRequest::Heartbeat(leased)
        | AgentRequest::Release(leased)
        | AgentRequest::Plan(PlanRequest { leased, .. })
        | AgentRequest::Cancel(CancelRequest { leased, .. })
        | AgentRequest::Dialogue(DialogueRequest { leased, .. })
        | AgentRequest::Reconcile(ReconcileRequest::Active { leased, .. })
        | AgentRequest::Reconcile(ReconcileRequest::Inactive { leased, .. })
        | AgentRequest::Commit(CommitRequest { leased, .. })
        | AgentRequest::Delete(DeleteRequest { leased, .. }) => leased.base.request_id,
    }
}

// ---------------------------------------------------------------------------
// Route table and request encoding
// ---------------------------------------------------------------------------

/// The POST route of each request kind, mirroring the manifest route table.
pub fn route_of(request: &AgentRequest) -> Result<&'static str, ServerError> {
    Ok(match request {
        AgentRequest::Acquire(_) => "/v1/namespaces/acquire",
        AgentRequest::Heartbeat(_) => "/v1/namespaces/heartbeat",
        AgentRequest::Release(_) => "/v1/namespaces/release",
        AgentRequest::Plan(_) => "/v1/plan",
        AgentRequest::Cancel(_) => "/v1/runs/cancel",
        AgentRequest::Dialogue(_) => "/v1/dialogue",
        AgentRequest::Reconcile(_) => "/v1/memory/reconcile",
        AgentRequest::Commit(_) => "/v1/memory/commit",
        AgentRequest::Delete(_) => "/v1/memory/delete",
    })
}

/// Inclusive request body budget check, mirroring the Go boundary helper.
pub fn request_body_within_limit(body: &[u8]) -> bool {
    body.len() <= MAX_REQUEST_BODY_BYTES
}

/// Inclusive response body budget check.
pub fn response_body_within_limit(body: &[u8]) -> bool {
    body.len() <= MAX_RESPONSE_BODY_BYTES
}

/// Encodes the request JSON document with the schema key order and the
/// pre-send text rules of the Go `validAgentRequest` gate.
pub fn request_json(request: &AgentRequest) -> Result<Json, ServerError> {
    fn base_json(base: &BaseIdentity) -> Json {
        Json::Object(vec![
            (
                "contract_version".to_owned(),
                Json::Str(AGENT_CONTRACT_VERSION.to_owned()),
            ),
            (
                "request_id".to_owned(),
                Json::Str(uuid_text(base.request_id.bytes())),
            ),
            (
                "client_instance_id".to_owned(),
                Json::Str(uuid_text(base.client_instance_id.bytes())),
            ),
            (
                "namespace_id".to_owned(),
                Json::Str(uuid_text(base.namespace_id.bytes())),
            ),
        ])
    }
    fn leased_json(leased: &LeasedIdentity) -> Result<Json, ServerError> {
        let mut value = base_json(&leased.base);
        value.extend_object(&[("lease_id", Json::Str(uuid_text(leased.lease_id.bytes())))]);
        Ok(value)
    }
    let value = match request {
        AgentRequest::Acquire(base) => base_json(base),
        AgentRequest::Heartbeat(leased) | AgentRequest::Release(leased) => leased_json(leased)?,
        AgentRequest::Plan(request) => {
            if !valid_mcp_endpoint(&request.mcp_endpoint)
                || !valid_text(&request.capability, 512, true)
                || !valid_non_blank_text(request.instruction.as_str(), 1024)
            {
                return Err(ServerError::InvalidInput {
                    field: "plan_request",
                });
            }
            let mut value = leased_json(&request.leased)?;
            value.extend_object(&[
                ("run_id", Json::Str(uuid_text(request.run_id.bytes()))),
                (
                    "companion_id",
                    Json::Str(uuid_text(request.companion_id.bytes())),
                ),
                ("generation", Json::U64(request.generation)),
                (
                    "snapshot_id",
                    Json::Str(uuid_text(request.snapshot_id.bytes())),
                ),
                (
                    "snapshot_digest",
                    Json::Str(hex_lower(&request.snapshot_digest)),
                ),
                ("deadline_unix_ms", Json::I64(request.deadline_unix_ms)),
                ("mcp_endpoint", Json::Str(request.mcp_endpoint.clone())),
                ("mcp_capability", Json::Str(request.capability.clone())),
                (
                    "instruction",
                    Json::Str(request.instruction.as_str().to_owned()),
                ),
            ]);
            value
        }
        AgentRequest::Cancel(request) => {
            let mut value = leased_json(&request.leased)?;
            value.extend_object(&[("run_id", Json::Str(uuid_text(request.run_id.bytes())))]);
            value
        }
        AgentRequest::Dialogue(request) => {
            if !valid_memory_text(&request.persona, 4096) {
                return Err(ServerError::InvalidInput {
                    field: "dialogue_request",
                });
            }
            let mut value = leased_json(&request.leased)?;
            value.extend_object(&[
                ("run_id", Json::Str(uuid_text(request.run_id.bytes()))),
                (
                    "companion_id",
                    Json::Str(uuid_text(request.companion_id.bytes())),
                ),
                ("generation", Json::U64(request.generation)),
                ("memory_epoch", Json::U64(request.memory_epoch)),
                ("deadline_unix_ms", Json::I64(request.deadline_unix_ms)),
                ("persona", Json::Str(request.persona.clone())),
                ("fact_node", fact_node_json(&request.fact_node)),
                ("environment", environment_json(&request.environment)),
                ("terminal", Json::Bool(request.terminal)),
            ]);
            value
        }
        AgentRequest::Reconcile(request) => {
            let (leased, companion_id, memory_epoch) = match request {
                ReconcileRequest::Active {
                    leased,
                    companion_id,
                    memory_epoch,
                    ..
                }
                | ReconcileRequest::Inactive {
                    leased,
                    companion_id,
                    memory_epoch,
                    ..
                } => (leased, companion_id, memory_epoch),
            };
            let mut value = leased_json(leased)?;
            let (active, tombstone, mirror) = match request {
                ReconcileRequest::Active { mirror, .. } => {
                    (Json::Bool(true), Json::Null, memory_state_json(mirror))
                }
                ReconcileRequest::Inactive {
                    tombstone_operation_id,
                    ..
                } => (
                    Json::Bool(false),
                    Json::Str(uuid_text(tombstone_operation_id.bytes())),
                    Json::Null,
                ),
            };
            value.extend_object(&[
                ("companion_id", Json::Str(uuid_text(companion_id.bytes()))),
                ("memory_epoch", Json::U64(*memory_epoch)),
                ("active", active),
                ("tombstone_operation_id", tombstone),
                ("mirror", mirror),
            ]);
            value
        }
        AgentRequest::Commit(request) => {
            if !valid_memory_text(&request.summary, 2048) {
                return Err(ServerError::InvalidInput {
                    field: "commit_request",
                });
            }
            let mut value = leased_json(&request.leased)?;
            value.extend_object(&[
                (
                    "companion_id",
                    Json::Str(uuid_text(request.companion_id.bytes())),
                ),
                ("memory_epoch", Json::U64(request.memory_epoch)),
                ("base_revision", Json::U64(request.base_revision)),
                (
                    "operation_id",
                    Json::Str(uuid_text(request.operation_id.bytes())),
                ),
                ("summary", Json::Str(request.summary.clone())),
            ]);
            value
        }
        AgentRequest::Delete(request) => {
            let mut value = leased_json(&request.leased)?;
            value.extend_object(&[
                (
                    "companion_id",
                    Json::Str(uuid_text(request.companion_id.bytes())),
                ),
                ("old_memory_epoch", Json::U64(request.old_memory_epoch)),
                ("new_memory_epoch", Json::U64(request.new_memory_epoch)),
                (
                    "tombstone_operation_id",
                    Json::Str(uuid_text(request.tombstone_operation_id.bytes())),
                ),
            ]);
            value
        }
    };
    Ok(value)
}

/// Encodes and applies the inclusive outbound body ceiling.
pub fn request_body(request: &AgentRequest) -> Result<Vec<u8>, ServerError> {
    let bytes = request_json(request)?.write();
    if !request_body_within_limit(&bytes) {
        return Err(unavailable());
    }
    Ok(bytes)
}

pub(super) fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn object(entries: &[(&str, Json)]) -> Json {
    Json::Object(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    )
}

fn fact_node_json(fact: &DialogueFact) -> Json {
    match fact {
        DialogueFact::Start => object(&[("kind", Json::Str("start".to_owned()))]),
        DialogueFact::FirstArrival => object(&[("kind", Json::Str("first_arrival".to_owned()))]),
        DialogueFact::Idle => object(&[("kind", Json::Str("idle".to_owned()))]),
        DialogueFact::Progress(step) => object(&[
            ("kind", Json::Str("progress".to_owned())),
            (
                "step_kind",
                Json::Str(
                    match step {
                        DialogueProgress::GoTo => "go_to",
                        DialogueProgress::Mine => "mine",
                        DialogueProgress::Place => "place",
                    }
                    .to_owned(),
                ),
            ),
        ]),
        DialogueFact::Terminal { failed, reason } => {
            let state = if *failed { "failed" } else { "completed" };
            object(&[
                ("kind", Json::Str("terminal".to_owned())),
                ("state", Json::Str(state.to_owned())),
                ("reason", Json::Str(dialogue_failure_text(*reason))),
            ])
        }
    }
}

fn dialogue_failure_text(reason: DialogueFailure) -> String {
    match reason {
        DialogueFailure::None => "none".to_owned(),
        DialogueFailure::PlannerUnavailable => "planner_unavailable".to_owned(),
        DialogueFailure::InvalidPlan => "invalid_plan".to_owned(),
        DialogueFailure::PathUnreachable => "path_unreachable".to_owned(),
        DialogueFailure::WorldChanged => "world_changed".to_owned(),
        DialogueFailure::InventoryFull => "inventory_full".to_owned(),
    }
}

fn environment_json(environment: &DialogueEnvironment) -> Json {
    let blocks = Json::Array(
        environment
            .exposed_blocks
            .iter()
            .map(|(position, block_id)| {
                object(&[
                    (
                        "position",
                        object(&[
                            ("x", Json::I64(position.x() as i64)),
                            ("y", Json::I64(position.y() as i64)),
                            ("z", Json::I64(position.z() as i64)),
                        ]),
                    ),
                    ("block_id", Json::U64(*block_id as u64)),
                ])
            })
            .collect(),
    );
    let heights = Json::Array(
        environment
            .heights
            .iter()
            .map(|(x, z, height)| {
                object(&[
                    ("x", Json::I64(*x as i64)),
                    ("z", Json::I64(*z as i64)),
                    ("height", Json::I64(*height as i64)),
                ])
            })
            .collect(),
    );
    object(&[("exposed_blocks", blocks), ("heights", heights)])
}

fn memory_state_json(state: &MemoryState) -> Json {
    match state {
        MemoryState::Absent => object(&[
            ("revision", Json::U64(0)),
            ("operation_id", Json::Null),
            ("summary", Json::Str(String::new())),
        ]),
        MemoryState::Present {
            revision,
            operation_id,
            summary,
        } => object(&[
            ("revision", Json::U64(revision.get())),
            ("operation_id", Json::Str(uuid_text(operation_id.bytes()))),
            ("summary", Json::Str(summary.clone())),
        ]),
    }
}
