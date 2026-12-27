use super::*;

/// Hard error from a present but unusable config file.
#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    Path {
        path: PathBuf,
        detail: String,
    },
    Parse(String),
    UnsupportedVersion {
        found: i64,
    },
    InvalidField {
        field: String,
        detail: String,
    },
    /// No exact key matched and multiple keys differed only by case.
    AmbiguousKey {
        field: String,
        keys: Vec<String>,
    },
    Tunables(ServerError),
    InsecurePath {
        path: PathBuf,
        detail: String,
    },
    Replaced {
        path: PathBuf,
    },
    /// Only the legacy pre-rename config file exists.
    LegacyConfigNeedsMigration {
        legacy: PathBuf,
        current: PathBuf,
    },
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
/// Non-fatal configuration warning.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigWarning {
    UnknownField {
        field: String,
    },
    Clamped {
        field: String,
        value: f64,
        clamped: f64,
    },
    InvalidTypeIgnored {
        field: String,
        want: &'static str,
    },
    Defaulted {
        field: String,
        value: String,
    },
    UnknownLogLevel {
        field: String,
        value: String,
    },
    RetiredFieldIgnored {
        field: String,
    },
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
