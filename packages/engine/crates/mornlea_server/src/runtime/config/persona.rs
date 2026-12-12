use std::collections::btree_map::Entry;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

#[cfg(unix)]
use super::resolve::same_file;
use super::{ConfigError, ConfigWarning, RuntimeConfig};
use crate::agent::host::MAX_PERSONA_BYTES;
use crate::agent::memory::valid_memory_text;

impl RuntimeConfig {
    pub(super) fn decode_file(bytes: &[u8], path: &Path) -> Result<Self, ConfigError> {
        let mut config = Self::decode(bytes)?;
        let Some(ai) = config.ai.as_mut() else {
            return Ok(config);
        };
        let dir = path.with_file_name("personas");
        for (id, name) in &ai.companions {
            let name = name.as_str();
            if name.contains(['/', '\\']) || (cfg!(windows) && name.contains(':')) {
                continue;
            }
            let path = dir.join(format!("{name}.txt"));
            let reason = match ai.personas.entry(*id) {
                Entry::Occupied(entry) => {
                    if entry.get().is_empty() || !path.is_file() {
                        continue;
                    }
                    "inline text takes precedence"
                }
                Entry::Vacant(entry) => match read_persona(&path) {
                    Ok(text) if valid_memory_text(&text, MAX_PERSONA_BYTES) => {
                        entry.insert(text);
                        continue;
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    _ => "invalid or unreadable file",
                },
            };
            config.warnings.push(ConfigWarning::PersonaIgnored {
                source: path.display().to_string(),
                reason,
            });
        }
        Ok(config)
    }
}

fn read_persona(path: &Path) -> io::Result<String> {
    let dir = path.parent().unwrap();
    let parent = fs::symlink_metadata(dir)?;
    if !parent.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let checked = fs::symlink_metadata(path)?;
    if !checked.is_file() || checked.len() > MAX_PERSONA_BYTES as u64 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.read(true).open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(unix)]
    if !same_file(&parent, &fs::symlink_metadata(dir)?) || !same_file(&checked, &opened) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut text = String::new();
    file.take(MAX_PERSONA_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    Ok(text)
}
