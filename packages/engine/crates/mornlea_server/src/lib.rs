//! Authoritative server crate.
//!
//! The crate owns session admission, tick staging, save ownership, and the
//! agent host boundary. GPU rendering, Godot presentation, and the Python
//! Agent process stay outside it. Imports are the foundation crates plus the
//! numerical `PhysicsTuning` value stored on a rule snapshot.

#![deny(unsafe_code)]

#[path = "../../server/src/agent/mod.rs"]
pub mod agent;
pub mod core;
#[path = "../../server/src/rules/mod.rs"]
pub mod rules;
pub mod runtime;
#[path = "../../server/src/store/mod.rs"]
pub mod store;
#[path = "../../server/src/transport/mod.rs"]
pub mod transport;

pub use core::contracts;
pub use core::state;
