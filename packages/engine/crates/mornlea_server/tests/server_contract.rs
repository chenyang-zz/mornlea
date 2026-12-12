#[path = "server_contract/agent_host.rs"]
mod agent_host;
#[path = "server_contract/agent_http.rs"]
mod agent_http;
#[path = "server_contract/agent_lease.rs"]
mod agent_lease;
#[path = "server_contract/agent_mcp.rs"]
mod agent_mcp;
#[path = "server_contract/agent_memory.rs"]
mod agent_memory;
#[path = "server_contract/agent_snapshot.rs"]
mod agent_snapshot;
#[path = "server_contract/companion_ingress.rs"]
mod companion_ingress;
#[path = "server_contract/contract_double.rs"]
mod contract_double;
#[path = "server_contract/inventory.rs"]
mod inventory;
#[path = "server_contract/load_ports.rs"]
mod load_ports;
#[path = "server_contract/mailbox.rs"]
mod mailbox;
#[path = "server_contract/mutation.rs"]
mod mutation;
#[path = "server_contract/publication.rs"]
mod publication;
#[path = "server_contract/session.rs"]
mod session;
#[path = "server_contract/shutdown.rs"]
mod shutdown;
#[path = "server_contract/tick.rs"]
mod tick;
#[path = "server_contract/transport_session_ports.rs"]
mod transport_session_ports;
#[path = "server_contract/world_read.rs"]
mod world_read;

#[path = "server_contract/drop_store.rs"]
mod drop_store;

#[path = "server_contract/executable_mobs.rs"]
mod executable_mobs;

#[cfg(unix)]
#[path = "support/serve_tcp.rs"]
mod serve_tcp;

#[path = "server_contract/executable_serve.rs"]
mod executable_serve;

#[path = "server_contract/world_outputs.rs"]
mod world_outputs;

#[path = "server_contract/harvest.rs"]
mod harvest;

#[path = "server_contract/combat_input.rs"]
mod combat_input;

#[path = "server_contract/interaction.rs"]
mod interaction;

#[path = "server_contract/prepared_publication.rs"]
mod prepared_publication;

#[path = "server_contract/prepared_delivery.rs"]
mod prepared_delivery;

#[path = "server_contract/chunk_encoding.rs"]
mod chunk_encoding;

#[path = "server_contract/command_outcome.rs"]
mod command_outcome;

#[path = "server_contract/runtime_companion.rs"]
mod runtime_companion;

#[path = "server_contract/agent_endpoint.rs"]
mod agent_endpoint;
