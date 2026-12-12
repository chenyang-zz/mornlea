//! Groups the Rust server does not run but must judge exactly like Go.
//!
//! A config file rolls back and forth between the Go and Rust servers, so
//! every group Go `decodeConfig` type-checks is checked here with the same
//! accept/reject outcome. `logging` is kept (the host applies it later);
//! `render`, `ai`, `texturePackPath`, `audioVolume` and `windowSize` are
//! validated and dropped. `ai` is frozen into [`AiConfig`] once companions
//! are configured; persona text is not resolved here because Go only warns
//! about it and only the dialogue path consumes it.

use std::collections::BTreeMap;

use domain::{CompanionId, CompanionName};

use crate::agent::http::AgentEndpoint;
use crate::core::companion_runner::TaskTimeoutMinutes;

use super::go_int;
use super::json::{JsonObject, JsonValue, go_equal_fold, go_to_lower};
use super::{AiConfig, ConfigError, ConfigWarning, go_f64, invalid, lookup, warn_clamp};

/// Mirrors `config.MaxTexturePackPathBytes`.
const MAX_TEXTURE_PACK_PATH_BYTES: usize = 1024;
/// Mirrors `companion.MaxActive`.
const MAX_ACTIVE_COMPANIONS: usize = 4;
/// Mirrors the `companion.ValidateTaskTimeoutMinutes` range.
const TASK_TIMEOUT_MINUTES: std::ops::RangeInclusive<i64> = 1..=60;
/// Mirrors the `WindowSize` presets.
const WINDOW_SIZES: [&str; 3] = ["640x360", "960x540", "1280x720"];

/// `slog.Level` values Go `logging.ParseLevel` accepts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    /// Numeric `slog.Level`, kept so hosts and tests compare with Go directly.
    pub fn slog_value(self) -> i32 {
        match self {
            Self::Debug => -4,
            Self::Info => 0,
            Self::Warn => 4,
            Self::Error => 8,
        }
    }

    /// Go `logging.ParseLevel`: trimmed, case-insensitive name.
    fn parse_go(text: &str) -> Option<Self> {
        match go_to_lower(text.trim()).as_str() {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" | "warning" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Frozen `logging` group: global level plus per-module overrides.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoggingConfig {
    pub default: LogLevel,
    pub modules: BTreeMap<String, LogLevel>,
}

impl Default for LoggingConfig {
    /// Go `config.Defaults`: `slog.LevelInfo` with no module overrides.
    fn default() -> Self {
        Self {
            default: LogLevel::Info,
            modules: BTreeMap::new(),
        }
    }
}

/// Go decodes `logging` into a struct, so every key (duplicates included)
/// that folds to `default` or `modules` is type-checked in source order, and
/// repeated `modules` objects merge into one map while `null` resets it.
/// Unknown level names warn and keep the default, like `applyLogging`.
pub(super) fn decode_logging(
    raw: &JsonValue,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<LoggingConfig, ConfigError> {
    let fields = match raw {
        JsonValue::Null => return Ok(LoggingConfig::default()),
        JsonValue::Object(fields) => fields,
        other => {
            return Err(invalid(
                "logging",
                format!("must be an object, got {}", other.kind()),
            ));
        }
    };
    let mut default_text = String::new();
    let mut module_texts: Option<BTreeMap<String, String>> = None;
    for (key, value) in fields.all_entries() {
        if go_equal_fold(key, "default") {
            match value {
                JsonValue::Null => {}
                JsonValue::String(text) => default_text = text.clone(),
                other => {
                    return Err(invalid(
                        "logging.default",
                        format!("must be a string, got {}", other.kind()),
                    ));
                }
            }
        } else if go_equal_fold(key, "modules") {
            match value {
                JsonValue::Null => module_texts = None,
                JsonValue::Object(modules) => {
                    let merged = module_texts.get_or_insert_with(BTreeMap::new);
                    for (name, level) in modules.all_entries() {
                        match level {
                            // A null map element decodes to the zero string.
                            JsonValue::Null => merged.insert(name.to_owned(), String::new()),
                            JsonValue::String(text) => merged.insert(name.to_owned(), text.clone()),
                            other => {
                                return Err(invalid(
                                    format!("logging.modules.{name}"),
                                    format!("must be a string, got {}", other.kind()),
                                ));
                            }
                        };
                    }
                }
                other => {
                    return Err(invalid(
                        "logging.modules",
                        format!("must be an object, got {}", other.kind()),
                    ));
                }
            }
        }
    }

    let mut logging = LoggingConfig::default();
    if !default_text.is_empty() {
        match LogLevel::parse_go(&default_text) {
            Some(level) => logging.default = level,
            None => warnings.push(ConfigWarning::UnknownLogLevel {
                field: "logging.default".into(),
                value: default_text,
            }),
        }
    }
    if let Some(module_texts) = module_texts {
        for (name, text) in module_texts {
            match LogLevel::parse_go(&text) {
                Some(level) => {
                    logging.modules.insert(name, level);
                }
                None => warnings.push(ConfigWarning::UnknownLogLevel {
                    field: format!("logging.modules.{name}"),
                    value: text,
                }),
            }
        }
    }
    Ok(logging)
}

/// `render` keys from `config.Fields()` plus the three LOD keys handled by
/// `applyRenderLOD`.
pub(super) const RENDER_FIELDS: [(&str, f64, f64); 3] = [
    ("viewDistance", 2.0, 64.0),
    ("fovDegrees", 30.0, 110.0),
    ("mouseSensitivity", 0.1, 5.0),
];
pub(super) const RENDER_LOD_FIELDS: [&str; 3] = ["lodEnabled", "lodFarMultiplier", "lodStep"];

/// Go `applyGroups`/`applyRenderLOD` for `render`: numeric keys must decode as
/// numbers (null counts as 0), a non-boolean `lodEnabled` only warns, and an
/// illegal `lodStep` only warns.
pub(super) fn validate_render(
    fields: &JsonObject,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<(), ConfigError> {
    for (name, min, max) in RENDER_FIELDS {
        if let Some(raw) = lookup(fields, name, "render")? {
            let path = format!("render.{name}");
            let value = go_f64(raw, &path)?;
            warn_clamp(warnings, path, value, min, max);
        }
    }
    if let Some(raw) = lookup(fields, "lodEnabled", "render")?
        && !matches!(raw, JsonValue::Bool(_) | JsonValue::Null)
    {
        warnings.push(ConfigWarning::InvalidTypeIgnored {
            field: "render.lodEnabled".into(),
            want: "bool",
        });
    }
    if let Some(raw) = lookup(fields, "lodFarMultiplier", "render")? {
        let value = go_f64(raw, "render.lodFarMultiplier")?;
        warn_clamp(warnings, "render.lodFarMultiplier".into(), value, 2.0, 8.0);
    }
    if let Some(raw) = lookup(fields, "lodStep", "render")? {
        let value = go_f64(raw, "render.lodStep")?;
        if value != 2.0 && value != 4.0 && value != 8.0 {
            warnings.push(ConfigWarning::Defaulted {
                field: "render.lodStep".into(),
                value: value.to_string(),
            });
        }
    }
    Ok(())
}

pub(super) fn validate_texture_pack_path(raw: &JsonValue) -> Result<(), ConfigError> {
    let JsonValue::String(path) = raw else {
        return Err(invalid(
            "texturePackPath",
            format!("must be a string, got {}", raw.kind()),
        ));
    };
    if path.len() > MAX_TEXTURE_PACK_PATH_BYTES {
        return Err(invalid(
            "texturePackPath",
            format!(
                "{} UTF-8 bytes exceed {MAX_TEXTURE_PACK_PATH_BYTES}",
                path.len()
            ),
        ));
    }
    if path.contains(['\r', '\n']) {
        return Err(invalid("texturePackPath", "must be a single line"));
    }
    Ok(())
}

/// Go decodes into `*float32`: null is refused, and the range check runs on
/// the rounded `float32`, so `1.00000001` is accepted as exactly 1.
pub(super) fn validate_audio_volume(raw: &JsonValue) -> Result<(), ConfigError> {
    let volume = match raw {
        JsonValue::Number(number) => number.as_go_f32(),
        _ => None,
    };
    match volume {
        Some(volume) if (0.0..=1.0).contains(&volume) => Ok(()),
        Some(volume) => Err(invalid("audioVolume", format!("{volume} is outside 0..1"))),
        None => Err(invalid("audioVolume", "must be a float32 number in 0..1")),
    }
}

pub(super) fn validate_window_size(raw: &JsonValue) -> Result<(), ConfigError> {
    match raw {
        JsonValue::String(size) if WINDOW_SIZES.contains(&size.as_str()) => Ok(()),
        JsonValue::String(size) => Err(invalid(
            "windowSize",
            format!("unsupported preset {size:?}"),
        )),
        other => Err(invalid(
            "windowSize",
            format!("must be a preset string, got {}", other.kind()),
        )),
    }
}

mod ai_validation;
#[cfg(test)]
pub(super) use self::ai_validation::valid_agent_endpoint;
pub(super) use self::ai_validation::validate_ai;
#[cfg(test)]
use self::ai_validation::{parse_uuid_v4, valid_companion_name};
#[cfg(test)]
mod tests;
