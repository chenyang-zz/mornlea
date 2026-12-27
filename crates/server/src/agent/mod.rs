//! Loopback agent host and read-only MCP planning boundary.
//!
//! This crate does not own the independent Python agent process launcher or lifetime; all
//! returned candidates must pass core validation before any world effect.
//!
//! # Invariants
//! - [`endpoint`] shares strict loopback validation, dial address, Host header, and target
//!   parsing with runtime configuration; [`http`] enforces closed schemas and deadlines;
//!   [`lease`] checks namespace lease identity and release eligibility.
//! - [`host`] drives task, dialogue, and control calls; [`memory`] and `memory::authority` apply
//!   compare-and-set against current authority before updating the working mirror and retain
//!   refused proposals without equating remote replies to disk durability.
//! - [`snapshot`] owns bounded immutable capabilities and cancellation under the registry lock;
//!   `json` provides deterministic string encoding shared by digests and MCP output.
//! - [`mcp`] charges connections before releasing the owner lock, stops admission on close,
//!   closes overflow sockets without running tools, and retires connections/accept threads under
//!   a shared `McpService::close_until` deadline.

pub mod endpoint;
pub mod host;
pub mod http;
mod json;
pub mod lease;
pub mod mcp;
pub mod memory;
pub mod snapshot;
