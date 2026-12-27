//! Main-thread texture-pack state, worker coordination, and Godot PNG/JSON decoding.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use godot::classes::{FileAccess, Image, Json, image::Format};
use godot::global::Error as GodotError;
use godot::prelude::*;

use crate::bridge::ATLAS_PIXELS_PATH;

use super::compose::{DecodedPack, PackError, compose};
use super::slots::{LAYER_BYTES, LEVEL0_BYTES, SLOTS};
use super::source::{
    PACK_FORMAT_VERSION, PACK_NAME_MAX_BYTES, RawPack, discover, load_selection, packs_root,
    read_pack, save_selection,
};

struct WorkerResult {
    requested: Vec<String>,
    raw_packs: Result<Vec<RawPack>, String>,
    startup: bool,
}

struct PendingLoad {
    rx: Receiver<WorkerResult>,
}

/// Plain-Rust main-thread state. Holds no `Gd` handles or `PackedByteArray` so teardown stays safe.
struct AtlasState {
    base_pixels: Option<Rc<[u8]>>,
    active_pixels: Option<Rc<[u8]>>,
    generation: u64,
    enabled: Vec<String>,
    user_data_dir: Option<PathBuf>,
    last_error: Option<String>,
    pending: Option<PendingLoad>,
}

impl Default for AtlasState {
    fn default() -> Self {
        Self {
            base_pixels: None,
            active_pixels: None,
            generation: 0,
            enabled: Vec::new(),
            user_data_dir: None,
            last_error: None,
            pending: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<AtlasState> = RefCell::new(AtlasState::default());
}

#[derive(Clone, Debug)]
pub(crate) enum ApplyOutcome {
    Applied {
        enabled: Vec<String>,
    },
    Failed {
        error: String,
        reverted_to: Vec<String>,
        startup: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ProbeResult {
    pub(crate) ok: bool,
    pub(crate) error: String,
    pub(crate) equal_to_base: bool,
    pub(crate) layers: usize,
}

fn load_base_pixels() -> Option<Rc<[u8]>> {
    let existing = STATE.with(|cell| cell.borrow().base_pixels.clone());
    if existing.is_some() {
        return existing;
    }
    let bytes = FileAccess::get_file_as_bytes(ATLAS_PIXELS_PATH);
    let slice = bytes.as_slice();
    if slice.is_empty() || !slice.len().is_multiple_of(LAYER_BYTES) {
        return None;
    }
    let rc: Rc<[u8]> = Rc::from(slice);
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        state.base_pixels = Some(Rc::clone(&rc));
        if state.active_pixels.is_none() {
            state.active_pixels = Some(Rc::clone(&rc));
            state.generation = 1;
        }
    });
    Some(rc)
}

/// Returns the currently active composed atlas bytes (loading the bundled base on first access).
pub(crate) fn active_pixels() -> Option<Rc<[u8]>> {
    if let Some(active) = STATE.with(|cell| cell.borrow().active_pixels.clone()) {
        return Some(active);
    }
    let base = load_base_pixels()?;
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.active_pixels.is_none() {
            state.active_pixels = Some(Rc::clone(&base));
            state.generation = 1;
        }
        state.active_pixels.clone()
    })
}

/// Monotonic generation counter incremented whenever the active atlas pixels change.
pub(crate) fn generation() -> u64 {
    STATE.with(|cell| cell.borrow().generation)
}

pub(crate) fn enabled_packs() -> Vec<String> {
    STATE.with(|cell| cell.borrow().enabled.clone())
}

pub(crate) fn last_error() -> Option<String> {
    STATE.with(|cell| cell.borrow().last_error.clone())
}

pub(crate) fn is_loading() -> bool {
    STATE.with(|cell| cell.borrow().pending.is_some())
}

pub(crate) fn set_user_data_dir(user_data_dir: PathBuf) {
    STATE.with(|cell| {
        cell.borrow_mut().user_data_dir = Some(user_data_dir);
    });
}

pub(crate) fn user_data_dir() -> Option<PathBuf> {
    STATE.with(|cell| cell.borrow().user_data_dir.clone())
}

/// Starts loading the saved selection from `<user_data_dir>/texture_packs.txt` on a worker thread.
pub(crate) fn start_saved_selection(user_data_dir: PathBuf) {
    set_user_data_dir(user_data_dir.clone());
    let _ = active_pixels();
    let (tx, rx) = mpsc::channel();
    STATE.with(|cell| {
        cell.borrow_mut().pending = Some(PendingLoad { rx });
    });
    thread::spawn(move || {
        let requested = load_selection(&user_data_dir);
        let result = if requested.is_empty() {
            Ok(Vec::new())
        } else {
            read_stack(&user_data_dir, &requested)
        };
        let _ = tx.send(WorkerResult {
            requested,
            raw_packs: result,
            startup: true,
        });
    });
}

/// Requests an asynchronous reload with `enabled` (ordered highest-priority first).
pub(crate) fn request_apply(enabled: Vec<String>) -> Result<(), String> {
    let dir = user_data_dir().ok_or_else(|| "user data directory unavailable".to_string())?;
    if is_loading() {
        return Err("texture packs are already loading".to_string());
    }
    let _ = active_pixels();
    let (tx, rx) = mpsc::channel();
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        state.last_error = None;
        state.pending = Some(PendingLoad { rx });
    });
    let worker_enabled = enabled.clone();
    thread::spawn(move || {
        let result = if worker_enabled.is_empty() {
            Ok(Vec::new())
        } else {
            read_stack(&dir, &worker_enabled)
        };
        let _ = tx.send(WorkerResult {
            requested: worker_enabled,
            raw_packs: result,
            startup: false,
        });
    });
    Ok(())
}

/// Polls any in-flight pack load on the main thread and applies decoded pixels atomically.
pub(crate) fn poll() -> Option<ApplyOutcome> {
    let worker_result = STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        let pending = state.pending.as_ref()?;
        match pending.rx.try_recv() {
            Ok(result) => {
                state.pending = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                state.pending = None;
                Some(WorkerResult {
                    requested: Vec::new(),
                    raw_packs: Err("texture pack worker disconnected".to_string()),
                    startup: false,
                })
            }
        }
    })?;

    Some(finish_apply(worker_result))
}

fn finish_apply(result: WorkerResult) -> ApplyOutcome {
    let startup = result.startup;
    let requested = result.requested;

    let outcome = (|| -> Result<Rc<[u8]>, String> {
        let base = load_base_pixels()
            .ok_or_else(|| "the base terrain atlas is unavailable".to_string())?;
        if requested.is_empty() {
            return Ok(base);
        }
        let raw_packs = result.raw_packs?;
        let mut decoded = Vec::with_capacity(raw_packs.len());
        for raw in raw_packs {
            decoded.push(decode_raw_pack(raw).map_err(|err| err.to_string())?);
        }
        let composed = compose(&base, &decoded).map_err(|err| err.to_string())?;
        Ok(Rc::from(composed))
    })();

    match outcome {
        Ok(pixels) => {
            let (save_dir, should_save) = STATE.with(|cell| {
                let mut state = cell.borrow_mut();
                state.active_pixels = Some(pixels);
                state.generation = state.generation.saturating_add(1);
                state.enabled = requested.clone();
                state.last_error = None;
                (state.user_data_dir.clone(), !startup)
            });
            if should_save && let Some(dir) = save_dir {
                spawn_save_selection(dir, requested.clone());
            }
            ApplyOutcome::Applied { enabled: requested }
        }
        Err(error) => {
            let (reverted_to, save_dir) = STATE.with(|cell| {
                let mut state = cell.borrow_mut();
                state.last_error = Some(error.clone());
                if startup {
                    if let Some(base) = state.base_pixels.clone() {
                        state.active_pixels = Some(base);
                    }
                    state.enabled.clear();
                    (Vec::new(), state.user_data_dir.clone())
                } else {
                    (state.enabled.clone(), None)
                }
            });
            if startup {
                godot_print!("[mornlea-texpack] startup-fallback error={error}");
                if let Some(dir) = save_dir {
                    spawn_save_selection(dir, Vec::new());
                }
            }
            ApplyOutcome::Failed {
                error,
                reverted_to,
                startup,
            }
        }
    }
}

fn spawn_save_selection(user_data_dir: PathBuf, enabled: Vec<String>) {
    thread::spawn(move || {
        if let Err(err) = save_selection(&user_data_dir, &enabled) {
            godot_print!("[mornlea-texpack] save-selection-failed error={err}");
        }
    });
}

fn read_stack(user_data_dir: &Path, enabled: &[String]) -> Result<Vec<RawPack>, String> {
    let root = packs_root(user_data_dir);
    let mut packs = Vec::with_capacity(enabled.len());
    for dir_name in enabled {
        let dir = root.join(dir_name);
        packs.push(read_pack(&dir, dir_name)?);
    }
    Ok(packs)
}

pub(crate) fn discover_names(user_data_dir: &Path) -> Vec<String> {
    discover(&packs_root(user_data_dir))
        .into_iter()
        .map(|d| d.dir_name)
        .collect()
}

pub(crate) fn read_pack_name(user_data_dir: &Path, dir_name: &str) -> String {
    let manifest_path = packs_root(user_data_dir).join(dir_name).join("pack.json");
    let Ok(bytes) = std::fs::read(&manifest_path) else {
        return dir_name.to_string();
    };
    if bytes.len() > super::source::PACK_MANIFEST_LIMIT {
        return dir_name.to_string();
    }
    parse_manifest(&bytes, dir_name).unwrap_or_else(|_| dir_name.to_string())
}

/// Synchronously composes a single pack directory over the base atlas for headless checks.
pub(crate) fn probe_pack(dir: &Path) -> ProbeResult {
    let Some(base) = load_base_pixels() else {
        return ProbeResult {
            ok: false,
            error: "base atlas unavailable".to_string(),
            equal_to_base: false,
            layers: 0,
        };
    };
    let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("probe");
    let composed = (|| -> Result<Vec<u8>, String> {
        let raw = read_pack(dir, dir_name)?;
        let decoded = decode_raw_pack(raw).map_err(|err| err.to_string())?;
        compose(&base, &[decoded]).map_err(|err| err.to_string())
    })();
    match composed {
        Ok(bytes) => ProbeResult {
            ok: true,
            error: String::new(),
            equal_to_base: bytes.as_slice() == &*base,
            layers: bytes.len() / LAYER_BYTES,
        },
        Err(error) => ProbeResult {
            ok: false,
            error,
            equal_to_base: false,
            layers: 0,
        },
    }
}

fn decode_raw_pack(raw: RawPack) -> Result<DecodedPack, PackError> {
    let name = parse_manifest(&raw.manifest_bytes, &raw.dir_name)?;
    let mut textures = Vec::with_capacity(raw.textures.len());
    for (slot_idx, bytes) in raw.textures {
        let slot_name = SLOTS.get(slot_idx).map_or("unknown", |s| s.name);
        let pixels =
            decode_png_16x16(&bytes).map_err(|reason| PackError::slot(&name, slot_name, reason))?;
        textures.push((slot_idx, pixels));
    }
    Ok(DecodedPack { name, textures })
}

fn parse_manifest(bytes: &[u8], fallback_name: &str) -> Result<String, PackError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| PackError::manifest(fallback_name, "pack.json is not valid UTF-8"))?;
    let parsed = Json::parse_string(text);
    let dict = parsed
        .try_to::<VarDictionary>()
        .map_err(|_| PackError::manifest(fallback_name, "pack.json is not a JSON object"))?;

    // Godot's JSON parser emits floats for every JSON number.
    let format = dict
        .get("format")
        .and_then(|value| value.try_to::<f64>().ok())
        .ok_or_else(|| PackError::manifest(fallback_name, "pack.json format is missing"))?;
    if format != PACK_FORMAT_VERSION as f64 {
        return Err(PackError::manifest(
            fallback_name,
            format!("pack.json format {format} is unsupported, expected {PACK_FORMAT_VERSION}"),
        ));
    }

    let raw_name = dict
        .get("name")
        .and_then(|value| value.try_to::<GString>().ok())
        .map(|s| s.to_string())
        .ok_or_else(|| PackError::manifest(fallback_name, "pack.json name is missing"))?;
    let name = raw_name.trim().to_string();
    if name.is_empty() || name.len() > PACK_NAME_MAX_BYTES {
        return Err(PackError::manifest(
            fallback_name,
            "pack.json name must be 1..=128 UTF-8 bytes after trimming",
        ));
    }

    for key in dict.keys_shared() {
        let key_str = key.to_string();
        if key_str != "format" && key_str != "name" {
            godot_print!(
                "[mornlea-texpack] pack=\"{name}\" ignoring unknown manifest field \"{key_str}\""
            );
        }
    }
    Ok(name)
}

fn decode_png_16x16(bytes: &[u8]) -> Result<[u8; LEVEL0_BYTES], String> {
    let packed = PackedByteArray::from_iter(bytes.iter().copied());
    let mut image = Image::new_gd();
    let err = image.load_png_from_buffer(&packed);
    if err != GodotError::OK {
        return Err(format!("invalid PNG ({err:?})"));
    }
    let width = image.get_width();
    let height = image.get_height();
    if width != 16 || height != 16 {
        return Err(format!("PNG is {width}x{height}, expected 16x16"));
    }
    if image.get_format() != Format::RGBA8 {
        image.convert(Format::RGBA8);
    }
    let data = image.get_data();
    let slice = data.as_slice();
    if slice.len() != LEVEL0_BYTES {
        return Err(format!(
            "decoded RGBA8 length is {}, expected {LEVEL0_BYTES}",
            slice.len()
        ));
    }
    let mut out = [0u8; LEVEL0_BYTES];
    out.copy_from_slice(slice);
    Ok(out)
}
