//! Process configuration, companion startup, tick loop, and shutdown assembly.
//!
//! Downstream crate modules receive frozen plain values and must not import `runtime`.

pub mod companion;
#[path = "companion/planning.rs"]
pub mod companion_planning;
#[path = "companion/runner.rs"]
pub mod companion_runner;
pub mod config;
pub mod host_tick;
pub mod serve;
pub mod shutdown;
#[cfg(test)]
mod source_check;
pub mod tick_loop;
pub mod trusted_observer;

pub use config::{
    AiConfig, ConfigError, ConfigPaths, ConfigWarning, LogLevel, LoggingConfig, RuntimeConfig,
};

pub use trusted_observer::{ObserverEndpoint, TrustedObserverHost};
