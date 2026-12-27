//! Pure std filesystem discovery, bounded reading, and selection persistence for texture packs.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use super::slots::SLOTS;

pub(crate) const PACK_DIR_NAME: &str = "texturepacks";
pub(crate) const SELECTION_FILE_NAME: &str = "texture_packs.txt";
pub(crate) const PACK_MANIFEST_LIMIT: usize = 4 * 1024;
pub(crate) const PACK_TEXTURE_LIMIT: usize = 64 * 1024;
pub(crate) const PACK_NAME_MAX_BYTES: usize = 128;
pub(crate) const PACK_FORMAT_VERSION: u64 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PackDir {
    pub(crate) dir_name: String,
    pub(crate) path: PathBuf,
}

#[derive(Clone, Debug)]
pub(crate) struct RawPack {
    pub(crate) dir_name: String,
    pub(crate) manifest_bytes: Vec<u8>,
    pub(crate) textures: Vec<(usize, Vec<u8>)>,
}

pub(crate) fn packs_root(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join(PACK_DIR_NAME)
}

pub(crate) fn selection_path(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join(SELECTION_FILE_NAME)
}

/// Discovers candidate pack directories containing a `pack.json`, sorted by directory name.
pub(crate) fn discover(root: &Path) -> Vec<PackDir> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if !path.join("pack.json").exists() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_valid_dir_name(&name) {
            continue;
        }
        found.push(PackDir {
            dir_name: name,
            path,
        });
    }
    found.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));
    found
}

/// Parses `texture_packs.txt`, ignoring blank lines and preserving priority order.
pub(crate) fn parse_selection(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !is_valid_dir_name(trimmed) {
            continue;
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub(crate) fn format_selection(enabled: &[String]) -> String {
    let mut out = String::new();
    for name in enabled {
        let trimmed = name.trim();
        if !trimmed.is_empty() && is_valid_dir_name(trimmed) {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

pub(crate) fn load_selection(user_data_dir: &Path) -> Vec<String> {
    let path = selection_path(user_data_dir);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_selection(&text)
}

/// Atomically writes `texture_packs.txt` via a sibling temporary file and rename.
pub(crate) fn save_selection(user_data_dir: &Path, enabled: &[String]) -> Result<(), String> {
    fs::create_dir_all(user_data_dir)
        .map_err(|err| format!("create user data directory failed: {err}"))?;
    let target = selection_path(user_data_dir);
    let tmp = user_data_dir.join(format!("{SELECTION_FILE_NAME}.tmp"));
    let contents = format_selection(enabled);
    fs::write(&tmp, contents.as_bytes())
        .map_err(|err| format!("write temporary selection file failed: {err}"))?;
    fs::rename(&tmp, &target).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("replace selection file failed: {err}")
    })
}

/// Reads a pack manifest and all present known slot PNGs with regular-file and size checks.
pub(crate) fn read_pack(dir: &Path, dir_name: &str) -> Result<RawPack, String> {
    let meta = fs::symlink_metadata(dir)
        .map_err(|err| format!("pack \"{dir_name}\": cannot inspect directory: {err}"))?;
    if !meta.file_type().is_dir() {
        return Err(format!("pack \"{dir_name}\": path is not a directory"));
    }

    let manifest_path = dir.join("pack.json");
    let manifest_bytes = read_regular_limited(&manifest_path, PACK_MANIFEST_LIMIT)
        .map_err(|reason| format!("pack \"{dir_name}\": {reason}"))?;

    let mut textures = Vec::new();
    let textures_dir = dir.join("textures");
    if textures_dir.exists() {
        let tex_meta = fs::symlink_metadata(&textures_dir)
            .map_err(|err| format!("pack \"{dir_name}\": cannot inspect textures/: {err}"))?;
        if !tex_meta.file_type().is_dir() {
            return Err(format!("pack \"{dir_name}\": textures is not a directory"));
        }
        for (slot_idx, slot) in SLOTS.iter().enumerate() {
            let file_path = textures_dir.join(format!("{}.png", slot.name));
            if !file_path.exists() && fs::symlink_metadata(&file_path).is_err() {
                continue;
            }
            let bytes = read_regular_limited(&file_path, PACK_TEXTURE_LIMIT).map_err(|reason| {
                format!("pack \"{dir_name}\" slot \"{}\": {reason}", slot.name)
            })?;
            textures.push((slot_idx, bytes));
        }
    }

    Ok(RawPack {
        dir_name: dir_name.to_string(),
        manifest_bytes,
        textures,
    })
}

fn read_regular_limited(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("<file>");
    let meta =
        fs::symlink_metadata(path).map_err(|err| format!("cannot inspect {label}: {err}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("{label} is not a regular file"));
    }
    let file = File::open(path).map_err(|err| format!("cannot open {label}: {err}"))?;
    let mut data = Vec::with_capacity(meta.len().min(limit as u64 + 1) as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|err| format!("cannot read {label}: {err}"))?;
    if data.len() > limit {
        return Err(format!("{label} exceeds {limit} bytes"));
    }
    Ok(data)
}

fn is_valid_dir_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\r', '\n', '\0'])
}
