//! Read-only config loading mirrored from Go `packages/shared/config`.
//!
//! A config file must roll back and forth between the Go and Rust servers, so
//! [`RuntimeConfig::decode`] accepts and rejects exactly what Go
//! `decodeConfig` does, apart from the known differences listed in the
//! rust-authoritative-server design (serde_json input strictness and
//! case-only duplicate keys). The shared fixtures under
//! `packages/shared/config/testdata/parity` pin that on both sides.
//!
//! - missing file => built-in defaults (never creates or writes a file)
//! - JSON syntax, wrong version, or a wrong type in any group Go type-checks
//!   => typed [`ConfigError`]
//! - JSON `null` behaves like Go: absent for objects, booleans and integers,
//!   zero (then clamped) for tunable numbers, refused for pointer fields
//! - keys match exactly first, then case-insensitively like Go
//!   `lookupCaseInsensitive`; two case-only variants with no exact match are
//!   an [`ConfigError::AmbiguousKey`] because Go picks one at random
//! - unknown keys, clamped values and unknown log levels are accepted with a
//!   [`ConfigWarning`], like Go's `slog.Warn`; [`RuntimeConfig::load`] and
//!   [`RuntimeConfig::resolve`] print them to stderr
//!
//! Server-owned values (`physics`, `sim`, `fluidEnabled`), `logging` and the
//! configured `ai` group are frozen; client-only groups are validated and
//! dropped.

mod client;
mod json;
#[cfg(test)]
mod parity_tests;
mod resolve;

use crate::core::companion_runner::TaskTimeoutMinutes;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use domain::{CompanionId, CompanionName};
use engine::native::contracts::PhysicsTuning;

use crate::core::contracts::{RuleTunables, ServerError};

pub use client::{LogLevel, LoggingConfig};
use json::{JsonObject, JsonValue, go_equal_fold, go_to_lower};
pub use resolve::{ConfigPaths, user_config_dir};

/// Current config file version; mirrors `config.CurrentVersion`.
pub const CURRENT_VERSION: i64 = 1;

/// Top-level keys Go `warnUnknownTopLevel` knows (lowercase).
const KNOWN_TOP_LEVEL: [&str; 11] = [
    "version",
    "logging",
    "physics",
    "sim",
    "render",
    "ai",
    "texturepackpath",
    "audiovolume",
    "windowsize",
    "fluidenabled",
    "cameramode",
];

/// Frozen `ai` group, present only when at least one companion is configured.
///
/// Holds the credential environment variable name, never its value; the
/// companion runtime reads the value at startup and keeps it out of logs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiConfig {
    companions: Vec<(CompanionId, CompanionName)>,
    endpoint: String,
    api_key_env: String,
    task_timeout_minutes: TaskTimeoutMinutes,
}

impl AiConfig {
    /// Configured companions in file order, at most four, ids and names unique.
    pub fn companions(&self) -> &[(CompanionId, CompanionName)] {
        &self.companions
    }

    /// Loopback Agent endpoint exactly as configured.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Name of the environment variable holding the Agent credential.
    pub fn api_key_env(&self) -> &str {
        &self.api_key_env
    }

    /// Effective task timeout (Go `AI.TaskTimeout`), 1..=60 minutes by type.
    pub fn task_timeout_minutes(&self) -> TaskTimeoutMinutes {
        self.task_timeout_minutes
    }
}

/// Frozen process configuration after load.
///
/// Plain accessors feed `core` (`RuleTunables`, raw fluid budgets, flags).
/// The config type itself never crosses into `core`, and fluid budgets stay
/// raw numbers here; the fluid host builds its own checked budget from them.
#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    version: i64,
    rule_tunables: RuleTunables,
    fluid_updates_per_tick: u32,
    fluid_rescan_cells_per_tick: u32,
    spawn_radius: i32,
    fluid_enabled: bool,
    logging: LoggingConfig,
    ai: Option<AiConfig>,
    warnings: Vec<ConfigWarning>,
}

impl RuntimeConfig {
    /// Compile-time defaults matching Go `config.Defaults` for server fields.
    pub fn defaults() -> Self {
        Self::from_parts(
            CURRENT_VERSION,
            default_physics_parts(),
            default_sim_parts(),
            true,
            LoggingConfig::default(),
            None,
            Vec::new(),
        )
        .expect("Go-pinned defaults must construct")
    }

    /// Go `config.Load`: read `path`; a missing file yields [`Self::defaults`].
    /// Never writes. Warnings are printed to stderr.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let config = match fs::read(path) {
            Ok(bytes) => Self::decode(&bytes)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Self::defaults(),
            Err(err) => return Err(ConfigError::Io(err)),
        };
        config.emit_warnings();
        Ok(config)
    }

    /// Decode JSON bytes with Go `decodeConfig` acceptance. Pure: warnings are
    /// returned through [`Self::warnings`], not printed.
    pub fn decode(bytes: &[u8]) -> Result<Self, ConfigError> {
        Self::decode_with_env(bytes, &env_var_is_set)
    }

    /// [`Self::decode`] with an injectable "environment variable is non-empty"
    /// probe, used by the `ai.agentService.apiKeyEnv` check.
    pub(crate) fn decode_with_env(
        bytes: &[u8],
        env_is_set: &dyn Fn(&str) -> bool,
    ) -> Result<Self, ConfigError> {
        let top = json::parse(bytes).map_err(|err| ConfigError::Parse(err.to_string()))?;
        let empty = JsonObject::default();
        let obj = match &top {
            JsonValue::Object(obj) => obj,
            // Go unmarshals `null` into a nil map: every key is absent.
            JsonValue::Null => &empty,
            other => {
                return Err(ConfigError::Parse(format!(
                    "top-level value must be a JSON object, got {}",
                    other.kind()
                )));
            }
        };
        let mut warnings = Vec::new();

        let mut version = CURRENT_VERSION;
        if let Some(raw) = lookup(obj, "version", "")?
            && let Some(found) = go_int(raw, "version")?
        {
            version = found;
        }
        if version != CURRENT_VERSION {
            return Err(ConfigError::UnsupportedVersion { found: version });
        }

        let logging = match lookup(obj, "logging", "")? {
            Some(raw) => client::decode_logging(raw, &mut warnings)?,
            None => LoggingConfig::default(),
        };
        let ai = match lookup(obj, "ai", "")? {
            Some(raw) => client::validate_ai(raw, env_is_set, &mut warnings)?,
            None => None,
        };
        if let Some(raw) = lookup(obj, "texturePackPath", "")? {
            client::validate_texture_pack_path(raw)?;
        }
        if let Some(raw) = lookup(obj, "audioVolume", "")? {
            client::validate_audio_volume(raw)?;
        }
        if let Some(raw) = lookup(obj, "windowSize", "")? {
            client::validate_window_size(raw)?;
        }
        let mut fluid_enabled = true;
        if let Some(raw) = lookup(obj, "fluidEnabled", "")?
            && let Some(value) = go_bool(raw, "fluidEnabled")?
        {
            fluid_enabled = value;
        }
        if let Some(raw) = lookup(obj, "cameraMode", "")?
            && let Some(mode) = go_int(raw, "cameraMode")?
            && !(0..=2).contains(&mode)
        {
            warnings.push(ConfigWarning::Defaulted {
                field: "cameraMode".into(),
                value: mode.to_string(),
            });
        }

        let mut physics = default_physics_parts();
        if let Some(fields) = group(obj, "physics")? {
            apply_physics(&mut physics, fields, &mut warnings)?;
            warn_unknown_group_fields(fields, "physics", &PHYSICS_FIELDS, &mut warnings);
        }
        let mut sim = default_sim_parts();
        if let Some(fields) = group(obj, "sim")? {
            apply_sim(&mut sim, fields, &mut warnings)?;
            warn_unknown_group_fields(fields, "sim", &SIM_FIELDS, &mut warnings);
        }
        if let Some(fields) = group(obj, "render")? {
            client::validate_render(fields, &mut warnings)?;
            let known: Vec<&str> = client::RENDER_FIELDS
                .iter()
                .map(|(name, _, _)| *name)
                .chain(client::RENDER_LOD_FIELDS)
                .collect();
            warn_unknown_group_fields(fields, "render", &known, &mut warnings);
        }
        for (key, _) in obj.map_entries() {
            if !KNOWN_TOP_LEVEL.contains(&go_to_lower(key).as_str()) {
                warnings.push(ConfigWarning::UnknownField { field: key.into() });
            }
        }

        Self::from_parts(version, physics, sim, fluid_enabled, logging, ai, warnings)
    }

    fn from_parts(
        version: i64,
        physics: PhysicsParts,
        sim: SimParts,
        fluid_enabled: bool,
        logging: LoggingConfig,
        ai: Option<AiConfig>,
        warnings: Vec<ConfigWarning>,
    ) -> Result<Self, ConfigError> {
        let tuning = PhysicsTuning {
            fixed_delta_seconds: physics.fixed_delta_seconds,
            step_height: physics.step_height,
            walk_speed: physics.walk_speed,
            ground_acceleration: physics.ground_acceleration,
            ground_deceleration: physics.ground_deceleration,
            air_acceleration: physics.air_acceleration,
            jump_speed: physics.jump_speed,
            gravity: physics.gravity,
            terminal_fall_speed: physics.terminal_fall_speed,
            fluid_gravity: physics.fluid_gravity,
            fluid_sink_speed: physics.fluid_sink_speed,
            fluid_ascend_speed: physics.fluid_ascend_speed,
            fluid_horizontal_drag: physics.fluid_horizontal_drag,
            sprint_speed_multiplier: physics.sprint_speed_multiplier,
            sneak_speed_multiplier: physics.sneak_speed_multiplier,
        };
        let rule_tunables = RuleTunables::try_new(
            tuning,
            sim.regen_delay_ticks,
            sim.regen_interval_ticks,
            sim.drown_damage_interval_ticks,
            sim.starvation_damage_interval_ticks,
            sim.regen_hunger_threshold,
            sim.exhaustion_threshold_milli,
            sim.eating_ticks,
            sim.furnace_burn_ticks,
            sim.furnace_smelt_ticks,
            u64::from(sim.fluid_flow_delay_ticks),
            sim.random_ticks_per_section,
            sim.crop_growth_chance_percent,
            sim.interaction_reach,
            physics.eye_height,
            sim.drop_pickup_delay_ticks,
            sim.player_drop_pickup_delay_ticks,
            sim.drop_lifetime_ticks,
            sim.drop_pickup_range,
        )
        .map_err(ConfigError::Tunables)?;
        Ok(Self {
            version,
            rule_tunables,
            fluid_updates_per_tick: sim.fluid_updates_per_tick,
            fluid_rescan_cells_per_tick: sim.fluid_rescan_cells_per_tick,
            spawn_radius: sim.spawn_radius,
            fluid_enabled,
            logging,
            ai,
            warnings,
        })
    }

    pub fn version(&self) -> i64 {
        self.version
    }

    /// Plain rule snapshot for `core`; `core` never sees [`RuntimeConfig`].
    pub fn rule_tunables(&self) -> RuleTunables {
        self.rule_tunables
    }

    pub fn fluid_updates_per_tick(&self) -> u32 {
        self.fluid_updates_per_tick
    }

    pub fn fluid_rescan_cells_per_tick(&self) -> u32 {
        self.fluid_rescan_cells_per_tick
    }

    pub fn spawn_radius(&self) -> i32 {
        self.spawn_radius
    }

    pub fn fluid_enabled(&self) -> bool {
        self.fluid_enabled
    }

    /// Frozen `logging` group; the serve host applies it.
    pub fn logging(&self) -> &LoggingConfig {
        &self.logging
    }

    /// Frozen `ai` group; `None` when no companion is configured.
    pub fn ai(&self) -> Option<&AiConfig> {
        self.ai.as_ref()
    }

    /// Findings Go would `slog.Warn` while decoding.
    pub fn warnings(&self) -> &[ConfigWarning] {
        &self.warnings
    }

    fn emit_warnings(&self) {
        for warning in &self.warnings {
            eprintln!("config warning: {warning}");
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PhysicsParts {
    fixed_delta_seconds: f32,
    eye_height: f32,
    step_height: f32,
    walk_speed: f32,
    ground_acceleration: f32,
    ground_deceleration: f32,
    air_acceleration: f32,
    jump_speed: f32,
    gravity: f32,
    terminal_fall_speed: f32,
    fluid_gravity: f32,
    fluid_sink_speed: f32,
    fluid_ascend_speed: f32,
    fluid_horizontal_drag: f32,
    sprint_speed_multiplier: f32,
    sneak_speed_multiplier: f32,
}

#[derive(Clone, Copy, Debug)]
struct SimParts {
    interaction_reach: f32,
    regen_delay_ticks: u32,
    regen_interval_ticks: u32,
    drown_damage_interval_ticks: u32,
    drop_pickup_delay_ticks: u8,
    player_drop_pickup_delay_ticks: u8,
    drop_lifetime_ticks: u32,
    drop_pickup_range: f32,
    spawn_radius: i32,
    furnace_smelt_ticks: u8,
    furnace_burn_ticks: u16,
    fluid_flow_delay_ticks: u32,
    fluid_updates_per_tick: u32,
    fluid_rescan_cells_per_tick: u32,
    random_ticks_per_section: u8,
    crop_growth_chance_percent: u8,
    starvation_damage_interval_ticks: u32,
    exhaustion_threshold_milli: u16,
    regen_hunger_threshold: u8,
    eating_ticks: u16,
}

mod fields;
use self::fields::{
    PHYSICS_FIELDS, SIM_FIELDS, apply_physics, apply_sim, default_physics_parts, default_sim_parts,
    env_var_is_set, go_bool, group, warn_unknown_group_fields,
};
pub(crate) use self::fields::{go_f64, go_int, invalid, lookup, warn_clamp};
#[cfg(test)]
mod tests;

mod errors;
pub use self::errors::{ConfigError, ConfigWarning};
