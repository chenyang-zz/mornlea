//! Authoritative server: session admission, ordered simulation, routed publication, and
//! persistence/agent boundary ownership.
//!
//! Uses `domain`, `protocol`, `storage`, `world`, and `engine`; keep rendering, Godot, and
//! the independent Python agent process outside this runtime.
//!
//! # Ownership and invariants
//! - `bin/mornlea-server` routes `--serve` to `runtime::serve::run` and activation-manifest mode
//!   to the ownership control plane; both require an exclusive world lease.
//! - [`runtime`] resolves and freezes configuration, assembles providers, and paces ticks,
//!   passing checked values to [`core`], [`rules`], [`store`], [`transport`], and [`agent`],
//!   which stay independent of [`runtime`].
//! - `core::contracts` declares checked boundaries, `AuthorityState` owns resident world/actor
//!   state, `core::step` runs nonblocking bounded tick reduction, and [`rules`] settles gameplay
//!   through checked core transactions. Trusted invariant failures fence the authority while
//!   invalid client inputs return typed refusals.
//! - [`transport`] shares protocol decoding and login admission across Memory and TCP, updates
//!   session lifecycle between ticks, and isolates optional trusted observers from player rosters.
//! - `core::acquisition` keeps load and generation reservations separate; publication settles
//!   valid per-recipient prefixes (departures before arrivals and updates) and closes malformed
//!   or saturated recipients; `core::actor_save` clears only exact acknowledged flights.
//! - Shutdown stops admission, retires sessions, flushes players before the final reduction,
//!   then flushes companions, hostiles, passives, chunks, and metadata in order, holding the
//!   world lease until provider close succeeds.

#![deny(unsafe_code)]

pub mod agent;
pub mod core;
pub mod rules;
pub mod runtime;
pub mod store;
pub mod transport;

pub use core::contracts;
pub use core::state;
