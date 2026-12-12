use super::*;

/// Hard error from a present but unusable config file.
#[derive(Debug)]
pub enum ConfigError {
    /// Filesystem failure other than "not found".
    Io(io::Error),
    /// Filesystem failure while resolving a specific path.
    Path { path: PathBuf, detail: String },
    /// JSON syntax or top-level shape failure.
    Parse(String),
    /// `version` present but not [`CURRENT_VERSION`].
    UnsupportedVersion { found: i64 },
    /// A field had the wrong JSON type or failed a Go validation rule.
    InvalidField { field: String, detail: String },
    /// No exact key matched and several keys differ only by case. Go picks one
    /// nondeterministically; Rust refuses (documented known difference).
    AmbiguousKey { field: String, keys: Vec<String> },
    /// Checked tunable construction refused the clamped values.
    Tunables(ServerError),
    /// The default config file or directory failed Go's permission gates.
    InsecurePath { path: PathBuf, detail: String },
    /// The default config file changed identity between checks.
    Replaced { path: PathBuf },
    /// Only the legacy pre-rename file exists; Go must migrate it first.
    LegacyConfigNeedsMigration { legacy: PathBuf, current: PathBuf },
    /// The user config directory cannot be determined.
    NoConfigDir(String),
}
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "config io: {err}"),
            Self::Path { path, detail } => write!(f, "config {}: {detail}", path.display()),
            Self::Parse(detail) => write!(f, "config parse: {detail}"),
            Self::UnsupportedVersion { found } => write!(
                f,
                "config: unsupported version {found}, expected {CURRENT_VERSION}"
            ),
            Self::InvalidField { field, detail } => {
                write!(f, "config: invalid field {field}: {detail}")
            }
            Self::AmbiguousKey { field, keys } => write!(
                f,
                "config: {field} is ambiguous: keys {keys:?} differ only by case"
            ),
            Self::Tunables(err) => write!(f, "config: tunables refused: {err:?}"),
            Self::InsecurePath { path, detail } => {
                write!(f, "config: refusing {}: {detail}", path.display())
            }
            Self::Replaced { path } => write!(
                f,
                "config: {} was replaced while it was being opened",
                path.display()
            ),
            Self::LegacyConfigNeedsMigration { legacy, current } => write!(
                f,
                "config: found legacy config {} but no {}; start Mornlea once with the Go \
                 server or client to migrate it (the Rust server never reads or migrates \
                 the legacy file)",
                legacy.display(),
                current.display()
            ),
            Self::NoConfigDir(detail) => write!(f, "config: no user config directory: {detail}"),
        }
    }
}
impl std::error::Error for ConfigError {}
impl From<io::Error> for ConfigError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}
/// Non-fatal finding, mirroring the `slog.Warn` calls in Go `decodeConfig`.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigWarning {
    /// Unknown key ignored.
    UnknownField { field: String },
    /// Out-of-range number clamped.
    Clamped {
        field: String,
        value: f64,
        clamped: f64,
    },
    /// Wrong type ignored (`render.lodEnabled`).
    InvalidTypeIgnored { field: String, want: &'static str },
    /// Illegal value replaced by its default (`render.lodStep`, `cameraMode`).
    Defaulted { field: String, value: String },
    /// Unknown log level name; the default level stays.
    UnknownLogLevel { field: String, value: String },
    /// Retired `ai` key ignored because no companion is configured.
    RetiredFieldIgnored { field: String },
}
impl fmt::Display for ConfigWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownField { field } => write!(f, "unknown field {field} ignored"),
            Self::Clamped {
                field,
                value,
                clamped,
            } => write!(f, "{field} {value} out of range, clamped to {clamped}"),
            Self::InvalidTypeIgnored { field, want } => {
                write!(f, "{field} is not a {want}, ignored")
            }
            Self::Defaulted { field, value } => {
                write!(f, "{field} {value} is illegal, default used")
            }
            Self::UnknownLogLevel { field, value } => {
                write!(f, "{field} has unknown log level {value:?}, default used")
            }
            Self::RetiredFieldIgnored { field } => {
                write!(f, "retired field {field} ignored")
            }
        }
    }
}
