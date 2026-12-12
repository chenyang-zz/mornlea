# Server Agent boundary

This directory owns bounded loopback requests to the independent Agent and read-only MCP planning capabilities. The server validates all returned candidates. The Python process has its own launcher and lifetime.

- `endpoint.rs` supplies the endpoint parser shared with runtime configuration. Preserve Go-compatible validation, dial address, Host header, and request target. `http.rs` owns closed request and response schemas and absolute deadlines. `lease.rs` checks namespace lease identity and release eligibility.
- `host.rs` owns task, dialogue, and control requests. `memory.rs` retains remote work through reconciliation and finalization. `memory_authority.rs` checks request, client, namespace, and companion identity against current authority. Apply compare-and-set before changing the working mirror. A refusal retains the proposal. Physical durability belongs to the later aggregate flush.
- `snapshot.rs` owns bounded immutable capabilities and cancellation. `json.rs` owns the Go-compatible JSON string encoding shared by snapshot digests and MCP output. Close settles retained cancellation flags under the registry lock. `mcp.rs` charges each connection before releasing its owner lock and stops admission before closing. Overflow closes the socket without running a tool.
- `McpService::close_until` shares one deadline across registry cancellation and connection and accept-thread retirement. Timeout retains live owners for same-service retry. Explicit close succeeds only after the relevant joins retire.
- Configured shutdown uses `AuthoritativeMemoryFinalizer` with the same authority ledger. Remote reply success alone cannot acknowledge authority state or disk durability.

From `packages/engine`, run `cargo test -p server --test server_contract --locked agent_mcp::` or filter by `agent_snapshot::`. The `agent_process` target uses `MORNLEA_AGENT_PYTHON` to run the real Python service. See the [HTTP spec](../../../../../../openspec/specs/companion-agent-http-contract/spec.md) and [MCP spec](../../../../../../openspec/specs/companion-agent-mcp-tools/spec.md).
