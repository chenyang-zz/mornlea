//! Authoritative server crate: session admission, tick staging, save ownership, and the agent host boundary.

#![deny(unsafe_code)]

pub mod agent;
pub mod core;
pub mod rules;
pub mod runtime;
pub mod store;
pub mod transport;

pub use core::contracts;
pub use core::state;
