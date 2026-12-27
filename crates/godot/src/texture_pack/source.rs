//! Pure std filesystem discovery, bounded reading, and serialized selection persistence.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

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
pub(crate) struct DiscoveredPack {
    pub(crate) dir_name: String,
    pub(crate) manifest_bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub(crate) struct RawPack {
    pub(crate) dir_name: String,
    pub(crate) manifest_bytes: Vec<u8>,
    pub(crate) textures: Vec<(usize, Vec<u8>)>,
}

/// Single-writer background queue that persists `texture_packs.txt` in strict application order,
/// preventing concurrent temporary-file collisions or stale overwrites.
pub(crate) struct SelectionSaver {
    tx: Option<mpsc::Sender<(PathBuf, Vec<String>)>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl SelectionSaver {
    pub(crate) fn spawn_with_error_handler(on_error: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<(PathBuf, Vec<String>)>();
        let handle = thread::spawn(move || {
            while let Ok(mut pending) = rx.recv() {
                // Coalesce burst saves for the same directory while preserving strict order across
                // different directories.
                loop {
                    match rx.try_recv() {
                        Ok(next) if next.0 == pending.0 => pending = next,
                        Ok(next) => {
                            if let Err(err) = save_selection(&pending.0, &pending.1) {
                                on_error(err);
                            }
                            pending = next;
                        }
                        Err(_) => break,
                    }
                }
                if let Err(err) = save_selection(&pending.0, &pending.1) {
                    on_error(err);
                }
            }
        });
        Self {
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    pub(crate) fn enqueue(&self, user_data_dir: PathBuf, enabled: Vec<String>) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send((user_data_dir, enabled)).is_ok())
    }
}

impl Drop for SelectionSaver {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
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
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_dir() {
            continue;
        }
        // Inspect without opening so a pack.json FIFO cannot block discovery.
        if fs::symlink_metadata(path.join("pack.json")).is_err() {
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

/// Discovers packs under `root` and reads each `pack.json` with regular-file and 4 KiB limits.
///
/// Non-regular files (symlinks, directories, FIFOs) and oversized manifests yield `None` so
/// display labels fall back to `dir_name` without blocking or exhausting memory.
pub(crate) fn discover_with_manifests(root: &Path) -> Vec<DiscoveredPack> {
    discover(root)
        .into_iter()
        .map(|entry| {
            let manifest_bytes =
                read_regular_limited(&entry.path.join("pack.json"), PACK_MANIFEST_LIMIT).ok();
            DiscoveredPack {
                dir_name: entry.dir_name,
                manifest_bytes,
            }
        })
        .collect()
}

/// Parses `texture_packs.txt`, skipping blank or invalid lines while preserving exact directory
/// names (including leading or trailing spaces) and priority order.
pub(crate) fn parse_selection(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !is_valid_dir_name(line) {
            continue;
        }
        if !out.iter().any(|existing| existing == line) {
            out.push(line.to_string());
        }
    }
    out
}

pub(crate) fn format_selection(enabled: &[String]) -> String {
    let mut out = String::new();
    for name in enabled {
        if is_valid_dir_name(name) {
            out.push_str(name);
            out.push('\n');
        }
    }
    out
}

pub(crate) fn load_selection(user_data_dir: &Path) -> Vec<String> {
    let path = selection_path(user_data_dir);
    let Ok(bytes) = read_regular_limited(&path, PACK_TEXTURE_LIMIT) else {
        return Vec::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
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
    let opened_meta = file
        .metadata()
        .map_err(|err| format!("cannot inspect open {label}: {err}"))?;
    if !opened_meta.file_type().is_file() {
        return Err(format!("{label} is not a regular file"));
    }
    let mut data = Vec::with_capacity(opened_meta.len().min(limit as u64 + 1) as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|err| format!("cannot read {label}: {err}"))?;
    if data.len() > limit {
        return Err(format!("{label} exceeds {limit} bytes"));
    }
    Ok(data)
}

fn is_valid_dir_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\r', '\n', '\0'])
}
