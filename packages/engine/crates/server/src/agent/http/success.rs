use super::*;

// ---------------------------------------------------------------------------
// Typed response decode and echo binding
// ---------------------------------------------------------------------------

/// Decodes a success body into the typed response, binding every echoed
/// identity field to the exact request values before publication.
pub fn decode_success(request: &AgentRequest, body: &[u8]) -> Result<AgentResponse, ServerError> {
    let value = Json::parse(body)?;
    let uuid_of = |value: &Json| -> Result<[u8; 16], ServerError> {
        parse_canonical_uuid(value.as_str()).ok_or_else(unavailable)
    };
    let same_uuid = |value: &Json, expected: [u8; 16]| -> Result<(), ServerError> {
        if uuid_of(value)? == expected {
            Ok(())
        } else {
            Err(unavailable())
        }
    };
    let base_matches = |decoded: &Json, base: &BaseIdentity| -> Result<(), ServerError> {
        if decoded.get("contract_version").map(Json::as_str) != Some(AGENT_CONTRACT_VERSION) {
            return Err(unavailable());
        }
        same_uuid(
            decoded.get("request_id").unwrap_or(&Json::Null),
            base.request_id.bytes(),
        )?;
        same_uuid(
            decoded.get("client_instance_id").unwrap_or(&Json::Null),
            base.client_instance_id.bytes(),
        )?;
        same_uuid(
            decoded.get("namespace_id").unwrap_or(&Json::Null),
            base.namespace_id.bytes(),
        )
    };
    let leased_matches = |decoded: &Json, leased: &LeasedIdentity| -> Result<(), ServerError> {
        base_matches(decoded, &leased.base)?;
        same_uuid(
            decoded.get("lease_id").unwrap_or(&Json::Null),
            leased.lease_id.bytes(),
        )
    };
    let identity = |decoded: &Json| -> Result<LeasedIdentity, ServerError> {
        Ok(LeasedIdentity {
            base: BaseIdentity {
                request_id: AgentRequestId::try_from_bytes(uuid_of(
                    decoded.get("request_id").unwrap_or(&Json::Null),
                )?)
                .map_err(|_| unavailable())?,
                client_instance_id: ClientInstanceId::try_from_bytes(uuid_of(
                    decoded.get("client_instance_id").unwrap_or(&Json::Null),
                )?)
                .map_err(|_| unavailable())?,
                namespace_id: NamespaceId::try_from_bytes(uuid_of(
                    decoded.get("namespace_id").unwrap_or(&Json::Null),
                )?)
                .map_err(|_| unavailable())?,
            },
            lease_id: LeaseId::try_from_bytes(uuid_of(
                decoded.get("lease_id").unwrap_or(&Json::Null),
            )?)
            .map_err(|_| unavailable())?,
        })
    };
    match request {
        AgentRequest::Acquire(base) => {
            let decoded = schema_decode("acquire_response", &value).map_err(|_| unavailable())?;
            base_matches(&decoded, base)?;
            let lease_id = LeaseId::try_from_bytes(uuid_of(decoded.get("lease_id").unwrap())?)
                .map_err(|_| unavailable())?;
            Ok(AgentResponse::Acquire(LeaseResponse {
                leased: LeasedIdentity {
                    base: base.clone(),
                    lease_id,
                },
            }))
        }
        AgentRequest::Heartbeat(leased) => {
            let decoded = schema_decode("heartbeat_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, leased)?;
            Ok(AgentResponse::Heartbeat(LeaseResponse {
                leased: identity(&decoded)?,
            }))
        }
        AgentRequest::Release(leased) => {
            let decoded = schema_decode("release_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, leased)?;
            Ok(AgentResponse::Release(LeaseResponse {
                leased: identity(&decoded)?,
            }))
        }
        AgentRequest::Plan(plan) => {
            let decoded = schema_decode("plan_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, &plan.leased)?;
            same_uuid(
                decoded.get("run_id").unwrap_or(&Json::Null),
                plan.run_id.bytes(),
            )?;
            same_uuid(
                decoded.get("companion_id").unwrap_or(&Json::Null),
                plan.companion_id.bytes(),
            )?;
            if decoded.get("generation").and_then(Json::as_u64) != Some(plan.generation) {
                return Err(unavailable());
            }
            same_uuid(
                decoded.get("snapshot_id").unwrap_or(&Json::Null),
                plan.snapshot_id.bytes(),
            )?;
            if decoded.get("snapshot_digest").map(Json::as_str)
                != Some(hex_lower(&plan.snapshot_digest).as_str())
            {
                return Err(unavailable());
            }
            let typed_plan = typed_plan(decoded.get("plan").unwrap_or(&Json::Null))?;
            Ok(AgentResponse::Plan(PlanResponse {
                leased: identity(&decoded)?,
                run_id: plan.run_id,
                companion_id: plan.companion_id,
                generation: plan.generation,
                snapshot_id: plan.snapshot_id,
                snapshot_digest: plan.snapshot_digest,
                plan: typed_plan,
            }))
        }
        AgentRequest::Cancel(cancel) => {
            let decoded = schema_decode("cancel_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, &cancel.leased)?;
            same_uuid(
                decoded.get("run_id").unwrap_or(&Json::Null),
                cancel.run_id.bytes(),
            )?;
            let cancelled = match decoded.get("cancelled") {
                Some(Json::Bool(flag)) => *flag,
                _ => return Err(unavailable()),
            };
            Ok(AgentResponse::Cancel(CancelResponse {
                leased: identity(&decoded)?,
                run_id: cancel.run_id,
                cancelled,
            }))
        }
        AgentRequest::Dialogue(dialogue) => {
            let decoded = schema_decode("dialogue_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, &dialogue.leased)?;
            same_uuid(
                decoded.get("run_id").unwrap_or(&Json::Null),
                dialogue.run_id.bytes(),
            )?;
            same_uuid(
                decoded.get("companion_id").unwrap_or(&Json::Null),
                dialogue.companion_id.bytes(),
            )?;
            if decoded.get("generation").and_then(Json::as_u64) != Some(dialogue.generation)
                || decoded.get("memory_epoch").and_then(Json::as_u64) != Some(dialogue.memory_epoch)
            {
                return Err(unavailable());
            }
            let memory_proposal = match decoded.get("memory_proposal") {
                Some(proposal) => Some(MemoryProposal {
                    operation_id: OperationId::try_from_bytes(uuid_of(
                        proposal.get("operation_id").unwrap_or(&Json::Null),
                    )?)
                    .map_err(|_| unavailable())?,
                    base_revision: proposal
                        .get("base_revision")
                        .and_then(Json::as_u64)
                        .ok_or_else(unavailable)?,
                    summary: proposal
                        .get("summary")
                        .map(Json::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                }),
                None => None,
            };
            Ok(AgentResponse::Dialogue(DialogueResponse {
                leased: identity(&decoded)?,
                run_id: dialogue.run_id,
                companion_id: dialogue.companion_id,
                generation: dialogue.generation,
                memory_epoch: dialogue.memory_epoch,
                line: decoded
                    .get("line")
                    .map(Json::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                memory_proposal,
            }))
        }
        AgentRequest::Reconcile(reconcile) => {
            let decoded =
                schema_decode("memory_reconcile_response", &value).map_err(|_| unavailable())?;
            let (leased, companion_id, memory_epoch) = match reconcile {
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
            leased_matches(&decoded, leased)?;
            same_uuid(
                decoded.get("companion_id").unwrap_or(&Json::Null),
                companion_id.bytes(),
            )?;
            if decoded.get("memory_epoch").and_then(Json::as_u64) != Some(*memory_epoch) {
                return Err(unavailable());
            }
            let active = matches!(decoded.get("active"), Some(Json::Bool(true)));
            let memory = typed_memory_state(decoded.get("memory").unwrap_or(&Json::Null))?;
            let tombstone = match decoded.get("tombstone_operation_id") {
                Some(Json::Str(text)) => Some(
                    OperationId::try_from_bytes(
                        parse_canonical_uuid(text).ok_or_else(unavailable)?,
                    )
                    .map_err(|_| unavailable())?,
                ),
                _ => None,
            };
            let response = if active {
                ReconcileResponse::Active {
                    leased: identity(&decoded)?,
                    companion_id: *companion_id,
                    memory_epoch: *memory_epoch,
                    memory,
                }
            } else {
                ReconcileResponse::Inactive {
                    leased: identity(&decoded)?,
                    companion_id: *companion_id,
                    memory_epoch: *memory_epoch,
                    tombstone_operation_id: tombstone.ok_or_else(unavailable)?,
                }
            };
            Ok(AgentResponse::Reconcile(response))
        }
        AgentRequest::Commit(commit) => {
            let decoded =
                schema_decode("memory_commit_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, &commit.leased)?;
            same_uuid(
                decoded.get("companion_id").unwrap_or(&Json::Null),
                commit.companion_id.bytes(),
            )?;
            if decoded.get("memory_epoch").and_then(Json::as_u64) != Some(commit.memory_epoch) {
                return Err(unavailable());
            }
            Ok(AgentResponse::Commit(CommitResponse {
                leased: identity(&decoded)?,
                companion_id: commit.companion_id,
                memory_epoch: commit.memory_epoch,
                operation_id: OperationId::try_from_bytes(uuid_of(
                    decoded.get("operation_id").unwrap_or(&Json::Null),
                )?)
                .map_err(|_| unavailable())?,
                committed_revision: NonZeroU64::new(
                    decoded
                        .get("committed_revision")
                        .and_then(Json::as_u64)
                        .ok_or_else(unavailable)?,
                )
                .ok_or_else(unavailable)?,
            }))
        }
        AgentRequest::Delete(delete) => {
            let decoded =
                schema_decode("memory_delete_response", &value).map_err(|_| unavailable())?;
            leased_matches(&decoded, &delete.leased)?;
            same_uuid(
                decoded.get("companion_id").unwrap_or(&Json::Null),
                delete.companion_id.bytes(),
            )?;
            Ok(AgentResponse::Delete(DeleteResponse {
                leased: identity(&decoded)?,
                companion_id: delete.companion_id,
                memory_epoch: decoded
                    .get("memory_epoch")
                    .and_then(Json::as_u64)
                    .ok_or_else(unavailable)?,
                tombstone_operation_id: OperationId::try_from_bytes(uuid_of(
                    decoded.get("tombstone_operation_id").unwrap_or(&Json::Null),
                )?)
                .map_err(|_| unavailable())?,
            }))
        }
    }
}
