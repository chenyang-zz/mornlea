use super::*;

/// Go `NewHost` Agent wiring: the namespace lease controller starts its
/// control worker immediately, then the snapshot registry and the loopback
/// MCP service. A refused acquire stays on the worker and never surfaces
/// here; only constructor failures stop startup, after retiring what
/// already started.
pub(super) fn start_agent(
    wire: AgentHttpWire,
    client: ClientInstanceId,
    namespace: NamespaceId,
    clock: Arc<dyn Clock + Send + Sync>,
) -> Result<AgentServices, CompanionStartError> {
    let mut lease = LeaseController::try_new(
        LeaseConfig {
            client_instance_id: client,
            namespace_id: namespace,
        },
        Arc::new(wire),
        clock.clone(),
    )
    .map_err(CompanionStartError::Agent)?;
    let close_lease = |lease: &mut LeaseController, error: ServerError| {
        let _ = lease.close(close_deadline());
        CompanionStartError::Agent(error)
    };
    if let Err(error) = lease.spawn_control_worker() {
        return Err(close_lease(&mut lease, error));
    }
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(_) => {
            return Err(close_lease(
                &mut lease,
                ServerError::InvalidInput {
                    field: "mcp_listen",
                },
            ));
        }
    };
    let endpoint = match listener.local_addr() {
        Ok(address) => format!("http://{address}{MCP_ENDPOINT_PATH}"),
        Err(_) => {
            return Err(close_lease(
                &mut lease,
                ServerError::InvalidInput {
                    field: "mcp_listen",
                },
            ));
        }
    };
    let snapshots = match SnapshotRegistry::try_new(clock, Arc::new(SystemEntropy::new()), endpoint)
    {
        Ok(snapshots) => snapshots,
        Err(error) => return Err(close_lease(&mut lease, error)),
    };
    let mcp = match McpService::try_new_with(snapshots.clone(), Arc::new(FrozenTools), listener) {
        Ok(mcp) => mcp,
        Err(error) => {
            snapshots.close_shared();
            return Err(close_lease(&mut lease, error));
        }
    };
    Ok(AgentServices {
        client,
        namespace,
        lease,
        snapshots,
        mcp,
        closed: false,
    })
}
pub(super) fn close_deadline() -> Deadline {
    let now = Instant::now();
    Deadline::after(now, AGENT_CLOSE_TIMEOUT).unwrap_or_else(|_| Deadline::at(now))
}
