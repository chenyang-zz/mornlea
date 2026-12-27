//! Loopback agent host and read-only MCP planning boundary.
//!
//! This crate does not own the independent Python agent process launcher or lifetime; all
//! returned candidates must pass core validation before any world effect.

pub mod endpoint;
pub mod host;
pub mod http;
mod json;
pub mod lease;
pub mod mcp;
pub mod memory;
pub mod snapshot;
