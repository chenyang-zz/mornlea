use super::*;

/// Refresh body shared by the convenience method and the spawned worker.
pub(super) fn refresh_shared(shared: &Arc<Shared>, cancellation: &RpcCancellation) {
    let controller = LeaseController {
        shared: shared.clone(),
    };
    if let Some(round) = controller.start_control_round() {
        let outcome =
            shared
                .wire
                .rpc_cancellable(round.request.clone(), round.deadline, cancellation);
        controller.settle_control(round, outcome);
    }
}

/// A control outcome may only install when the response variant matches the
/// round and every echoed identity field is the exact request value.
pub(super) fn control_echo_matches(request: &AgentRequest, response: &AgentResponse) -> bool {
    match (request, response) {
        (AgentRequest::Acquire(base), AgentResponse::Acquire(lease)) => {
            base_matches(&lease.leased.base, base)
        }
        (AgentRequest::Heartbeat(leased), AgentResponse::Heartbeat(echo)) => {
            leased_matches(&echo.leased, leased)
        }
        _ => false,
    }
}

fn base_matches(echo: &BaseIdentity, base: &BaseIdentity) -> bool {
    echo.request_id == base.request_id
        && echo.client_instance_id == base.client_instance_id
        && echo.namespace_id == base.namespace_id
}

fn leased_matches(echo: &LeasedIdentity, leased: &LeasedIdentity) -> bool {
    base_matches(&echo.base, &leased.base) && echo.lease_id == leased.lease_id
}

/// Mints a fresh canonical UUIDv4 request id. Only uniqueness and the v4
/// layout are contractual; the SplitMix64 stream is seeded per controller
/// from the wall clock and the wire identity so concurrent controllers never
/// share a sequence.
pub(super) fn mint_request_id(shared: &Arc<Shared>) -> AgentRequestId {
    loop {
        let counter = shared.next_id.fetch_add(1, Ordering::SeqCst);
        let mut state = shared
            .seed
            .wrapping_add(counter.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut bytes = [0u8; 16];
        for chunk in bytes.chunks_mut(8) {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            state = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            state = (state ^ (state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let mixed = state ^ (state >> 31);
            for (index, byte) in chunk.iter_mut().enumerate() {
                *byte = (mixed >> (index * 8)) as u8;
            }
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        if let Ok(id) = AgentRequestId::try_from_bytes(bytes) {
            return id;
        }
    }
}

pub(super) fn business_identity(
    request: &AgentRequest,
) -> Result<(&LeasedIdentity, AgentRequestId), ServerError> {
    match request {
        AgentRequest::Acquire(_) | AgentRequest::Heartbeat(_) | AgentRequest::Release(_) => {
            // Control-plane kinds belong to the lease machine, not to
            // business admission.
            Err(ServerError::InvalidInput {
                field: "agent_request_kind",
            })
        }
        AgentRequest::Plan(PlanRequest { leased, .. })
        | AgentRequest::Cancel(CancelRequest { leased, .. })
        | AgentRequest::Dialogue(DialogueRequest { leased, .. })
        | AgentRequest::Reconcile(ReconcileRequest::Active { leased, .. })
        | AgentRequest::Reconcile(ReconcileRequest::Inactive { leased, .. })
        | AgentRequest::Commit(CommitRequest { leased, .. })
        | AgentRequest::Delete(DeleteRequest { leased, .. }) => {
            Ok((leased, leased.base.request_id))
        }
    }
}

/// Finalization uses the retained release identity after planner admission
/// closes. New planning and late planning results cannot cross freeze.
pub(super) fn is_finalizer_request(request: &AgentRequest) -> bool {
    matches!(
        request,
        AgentRequest::Commit(_)
            | AgentRequest::Reconcile(_)
            | AgentRequest::Delete(_)
            | AgentRequest::Cancel(_)
    )
}

/// Admission and completion share one lease policy so release or expiry
/// fences a finalizer result just as freeze fences a planner result.
pub(super) fn eligible_business_lease(
    core: &Core,
    finalizer: bool,
    now: Instant,
) -> Option<(LeaseId, u64)> {
    if core.closed || core.released {
        return None;
    }
    if core.phase == ControlPhase::Frozen {
        return core
            .frozen
            .as_ref()
            .filter(|lease| finalizer && lease.expires_at > now)
            .map(|lease| (lease.lease, lease.lease_fence));
    }
    core.active
        .as_ref()
        .filter(|lease| lease.expires_at > now)
        .map(|lease| (lease.id, lease.fence))
}
