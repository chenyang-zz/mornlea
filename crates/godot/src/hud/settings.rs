use std::cell::RefCell;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use super::model::Indicator;

pub(crate) const SETTINGS_FILE_NAME: &str = "hud_settings.json";
pub(crate) const MAX_GUI_SCALE: u8 = 4;
const MAX_SETTINGS_BYTES: usize = 4 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HudSettings {
    pub gui_scale: u8,
    pub indicator: Indicator,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            gui_scale: 0,
            indicator: Indicator::Crosshair,
        }
    }
}

impl HudSettings {
    pub(crate) fn cycle_gui_scale(&mut self) {
        self.gui_scale = if self.gui_scale >= MAX_GUI_SCALE {
            0
        } else {
            self.gui_scale + 1
        };
    }

    pub(crate) fn cycle_indicator(&mut self) {
        self.indicator = match self.indicator {
            Indicator::Crosshair => Indicator::Bar,
            Indicator::Bar => Indicator::Off,
            Indicator::Off => Indicator::Crosshair,
        };
    }

    pub(crate) fn gui_scale_label(self) -> &'static str {
        match self.gui_scale {
            1 => "HUD Scale: 1",
            2 => "HUD Scale: 2",
            3 => "HUD Scale: 3",
            4 => "HUD Scale: 4",
            _ => "HUD Scale: Auto",
        }
    }

    pub(crate) fn indicator_label(self) -> &'static str {
        match self.indicator {
            Indicator::Crosshair => "Attack Indicator: Crosshair",
            Indicator::Bar => "Attack Indicator: Hotbar",
            Indicator::Off => "Attack Indicator: Off",
        }
    }
}

fn indicator_token(indicator: Indicator) -> &'static str {
    match indicator {
        Indicator::Crosshair => "crosshair",
        Indicator::Bar => "hotbar",
        Indicator::Off => "off",
    }
}

fn parse_indicator(token: &str) -> Option<Indicator> {
    match token {
        "crosshair" => Some(Indicator::Crosshair),
        "hotbar" => Some(Indicator::Bar),
        "off" => Some(Indicator::Off),
        _ => None,
    }
}

pub(crate) fn format_settings(settings: HudSettings) -> String {
    let scale = settings.gui_scale.min(MAX_GUI_SCALE);
    format!(
        "{{\"gui_scale\":{scale},\"attack_indicator\":\"{}\"}}\n",
        indicator_token(settings.indicator)
    )
}

pub(crate) fn parse_settings(text: &str) -> Option<HudSettings> {
    let mut parser = JsonParser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    parser.expect_byte(b'{')?;
    parser.skip_ws();

    let (mut settings, mut seen_scale, mut seen_indicator) = (HudSettings::default(), false, false);
    if parser.peek() != Some(b'}') {
        loop {
            parser.skip_ws();
            let key = parser.parse_string()?;
            parser.skip_ws();
            parser.expect_byte(b':')?;
            parser.skip_ws();
            match key.as_str() {
                "gui_scale" if !seen_scale => {
                    seen_scale = true;
                    let value = parser.parse_u8()?;
                    if value > MAX_GUI_SCALE {
                        return None;
                    }
                    settings.gui_scale = value;
                }
                "attack_indicator" if !seen_indicator => {
                    seen_indicator = true;
                    settings.indicator = parse_indicator(&parser.parse_string()?)?;
                }
                "gui_scale" | "attack_indicator" => return None,
                _ => parser.skip_value()?,
            }
            parser.skip_ws();
            match parser.peek()? {
                b',' => parser.pos += 1,
                b'}' => break,
                _ => return None,
            }
        }
    }
    parser.expect_byte(b'}')?;
    parser.skip_ws();
    (parser.pos == parser.bytes.len()).then_some(settings)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Option<()> {
        (self.peek() == Some(expected)).then(|| self.pos += 1)
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Option<()> {
        (self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal))
            .then(|| self.pos += literal.len())
    }

    fn parse_string(&mut self) -> Option<String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.pos += 1;
                    out.push(match esc {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{0008}',
                        b'f' => '\u{000C}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        _ => return None,
                    });
                }
                0x00..=0x1f => return None,
                _ => {
                    let start = self.pos - 1;
                    while matches!(self.peek(), Some(n) if n != b'"' && n != b'\\' && n >= 0x20) {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.pos]).ok()?);
                }
            }
        }
        None
    }

    fn take_digits(&mut self) -> Option<&'a str> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        (self.pos > start)
            .then(|| std::str::from_utf8(&self.bytes[start..self.pos]).ok())
            .flatten()
    }

    fn parse_u8(&mut self) -> Option<u8> {
        let digits = self.take_digits()?;
        if digits.len() > 1 && digits.starts_with('0') {
            return None;
        }
        digits.parse::<u8>().ok()
    }

    fn skip_delimited(&mut self, close: u8, keyed: bool) -> Option<()> {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(close) {
            self.pos += 1;
            return Some(());
        }
        loop {
            if keyed {
                self.skip_ws();
                self.parse_string()?;
                self.skip_ws();
                self.expect_byte(b':')?;
            }
            self.skip_value()?;
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b if b == close => {
                    self.pos += 1;
                    return Some(());
                }
                _ => return None,
            }
        }
    }

    fn skip_value(&mut self) -> Option<()> {
        self.skip_ws();
        match self.peek()? {
            b'"' => self.parse_string().map(|_| ()),
            b'{' => self.skip_delimited(b'}', true),
            b'[' => self.skip_delimited(b']', false),
            b't' => self.expect_literal(b"true"),
            b'f' => self.expect_literal(b"false"),
            b'n' => self.expect_literal(b"null"),
            b'-' | b'0'..=b'9' => {
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                self.take_digits()?;
                if self.peek() == Some(b'.') {
                    self.pos += 1;
                    self.take_digits()?;
                }
                if matches!(self.peek(), Some(b'e' | b'E')) {
                    self.pos += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) {
                        self.pos += 1;
                    }
                    self.take_digits()?;
                }
                Some(())
            }
            _ => None,
        }
    }
}

pub(crate) fn settings_path(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join(SETTINGS_FILE_NAME)
}

fn read_regular_limited(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|err| format!("stat failed: {err}"))?;
    if !meta.file_type().is_file() {
        return Err("settings path is not a regular file".to_string());
    }
    let file = File::open(path).map_err(|err| format!("open failed: {err}"))?;
    let opened = file
        .metadata()
        .map_err(|err| format!("fstat failed: {err}"))?;
    if !opened.file_type().is_file() {
        return Err("opened settings file is not regular".to_string());
    }
    let mut data = Vec::with_capacity(opened.len().min(limit as u64 + 1) as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|err| format!("read failed: {err}"))?;
    if data.len() > limit {
        return Err(format!("settings file exceeds {limit} bytes"));
    }
    Ok(data)
}

pub(crate) fn load_settings(user_data_dir: &Path) -> HudSettings {
    let path = settings_path(user_data_dir);
    let Ok(bytes) = read_regular_limited(&path, MAX_SETTINGS_BYTES) else {
        return HudSettings::default();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return HudSettings::default();
    };
    parse_settings(&text).unwrap_or_default()
}

pub(crate) fn save_settings(user_data_dir: &Path, settings: HudSettings) -> Result<(), String> {
    fs::create_dir_all(user_data_dir)
        .map_err(|err| format!("create user data directory failed: {err}"))?;
    let target = settings_path(user_data_dir);
    let tmp = user_data_dir.join(format!("{SETTINGS_FILE_NAME}.tmp"));
    fs::write(&tmp, format_settings(settings).as_bytes())
        .map_err(|err| format!("write temporary hud settings failed: {err}"))?;
    fs::rename(&tmp, &target).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("replace hud settings failed: {err}")
    })
}

pub(crate) struct HudSettingsSaver {
    tx: Option<mpsc::Sender<(PathBuf, HudSettings)>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl HudSettingsSaver {
    pub(crate) fn spawn_with_error_handler(on_error: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<(PathBuf, HudSettings)>();
        let handle = thread::spawn(move || {
            while let Ok(mut pending) = rx.recv() {
                loop {
                    match rx.try_recv() {
                        Ok(next) if next.0 == pending.0 => pending = next,
                        Ok(next) => {
                            if let Err(err) = save_settings(&pending.0, pending.1) {
                                on_error(err);
                            }
                            pending = next;
                        }
                        Err(_) => break,
                    }
                }
                if let Err(err) = save_settings(&pending.0, pending.1) {
                    on_error(err);
                }
            }
        });
        Self {
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    pub(crate) fn enqueue(&self, user_data_dir: PathBuf, settings: HudSettings) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send((user_data_dir, settings)).is_ok())
    }
}

impl Drop for HudSettingsSaver {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Default)]
struct SettingsStore {
    current: HudSettings,
    user_data_dir: Option<PathBuf>,
    pending_load: Option<Receiver<HudSettings>>,
    user_modified: bool,
    saver: Option<HudSettingsSaver>,
}

thread_local! {
    static STORE: RefCell<SettingsStore> = RefCell::new(SettingsStore::default());
}

pub(crate) fn start_saved_settings(user_data_dir: PathBuf) {
    let (tx, rx) = mpsc::channel();
    STORE.with(|cell| {
        let mut store = cell.borrow_mut();
        store.user_data_dir = Some(user_data_dir.clone());
        store.pending_load = Some(rx);
        store.user_modified = false;
    });
    thread::spawn(move || {
        let _ = tx.send(load_settings(&user_data_dir));
    });
}

pub(crate) fn poll() -> bool {
    STORE.with(|cell| {
        let mut store = cell.borrow_mut();
        let Some(rx) = store.pending_load.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(loaded) => {
                store.pending_load = None;
                if !store.user_modified && store.current != loaded {
                    store.current = loaded;
                    return true;
                }
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                store.pending_load = None;
                false
            }
        }
    })
}

pub(crate) fn current() -> HudSettings {
    poll();
    STORE.with(|cell| cell.borrow().current)
}

fn update(mutate: impl FnOnce(&mut HudSettings)) -> HudSettings {
    poll();
    STORE.with(|cell| {
        let mut store = cell.borrow_mut();
        store.user_modified = true;
        mutate(&mut store.current);
        let updated = store.current;
        if let Some(dir) = store.user_data_dir.clone() {
            let saver = store.saver.get_or_insert_with(|| {
                HudSettingsSaver::spawn_with_error_handler(|err| {
                    eprintln!("[mornlea-hud] save-settings-failed error={err}");
                })
            });
            let _ = saver.enqueue(dir, updated);
        }
        updated
    })
}

pub(crate) fn cycle_gui_scale() -> HudSettings {
    update(HudSettings::cycle_gui_scale)
}

pub(crate) fn cycle_indicator() -> HudSettings {
    update(HudSettings::cycle_indicator)
}
