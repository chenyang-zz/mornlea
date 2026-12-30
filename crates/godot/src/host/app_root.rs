use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use ::client::contracts::{ClientIdentity, ClientLimits, Endpoint};
use domain::PlayerId;
use godot::classes::{Crypto, INode, InputEvent, InputEventKey, Label, Node, Os};
use godot::global::Key;
use godot::prelude::*;
use protocol::LoginStart;

use crate::abi::boundary::CoreOpenSpec;
use crate::bridge::MornleaClientBridge;
use crate::lifecycle;
use crate::texture_pack::{self, ApplyOutcome};

use super::catalog::{parse_player_uuid_hex, parse_tcp_address};
use super::connect_ui::ConnectOverlay;
use super::feature_host::MornleaFeatureHost;
use super::texture_pack_ui::TexturePackOverlay;
use super::ui_mode::DesktopUiMode;

const CATALOG_PATH: &str = "res://config/feature_catalog.tres";
const DEFAULT_VIEW_DISTANCE: u8 = 4;

fn default_open_spec() -> CoreOpenSpec {
    let limits = ClientLimits::try_new_with(
        128, 8192, 8_388_608, 4104, 8_388_608, 256, 4096, 4096, 4096, 67_108_864, 4096, 8_388_608,
    )
    .expect("pinned default client limits stay within contract ceilings");
    CoreOpenSpec {
        limits,
        hello_ms: 5_000,
        login_ms: 10_000,
        connector_capability: 1,
    }
}

fn check_bridge_identity() -> Result<(), &'static str> {
    if !lifecycle::supports_godot_api(4, 8) {
        return Err("MornleaClientBridge rejected Godot API 4.8");
    }
    if (crate::GODOT_API_MAJOR, crate::GODOT_API_MINOR) != (4, 8) {
        return Err("MornleaClientBridge Godot API is not 4.8");
    }
    if crate::GODOT_RUST_VERSION != "0.5.6" {
        return Err("MornleaClientBridge godot-rust version is not 0.5.6");
    }
    if lifecycle::current_stage() != "main-loop" {
        return Err("MornleaClientBridge is outside the Godot main-loop stage");
    }
    Ok(())
}

fn format_hex_32(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn generate_uuid4_bytes() -> Result<[u8; 16], &'static str> {
    let mut crypto = Crypto::new_gd();
    let random = crypto.generate_random_bytes(16);
    let slice = random.as_slice();
    if slice.len() != 16 {
        return Err("cannot load the local player identity");
    }
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(slice);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(bytes)
}

fn load_or_create_player_id() -> Result<([u8; 16], String), &'static str> {
    let user_dir = PathBuf::from(Os::singleton().get_user_data_dir().to_string());
    fs::create_dir_all(&user_dir).map_err(|_| "cannot load the local player identity")?;
    let path = user_dir.join("player.uuid");
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            let bytes = generate_uuid4_bytes()?;
            let hex = format_hex_32(&bytes);
            file.write_all(hex.as_bytes())
                .map_err(|_| "cannot load the local player identity")?;
            Ok((bytes, hex))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let text =
                fs::read_to_string(&path).map_err(|_| "cannot load the local player identity")?;
            parse_player_uuid_hex(&text)
        }
        Err(_) => Err("cannot load the local player identity"),
    }
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaAppRoot {
    connect_overlay: Option<ConnectOverlay>,
    texture_pack_overlay: Option<TexturePackOverlay>,
    catalog_epoch: i64,
    dev_mode: bool,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaAppRoot {
    fn init(base: Base<Node>) -> Self {
        Self {
            connect_overlay: None,
            texture_pack_overlay: None,
            catalog_epoch: 1,
            dev_mode: false,
            base,
        }
    }

    fn ready(&mut self) {
        let user_dir = PathBuf::from(Os::singleton().get_user_data_dir().to_string());
        crate::hud::settings::start_saved_settings(user_dir.clone());
        texture_pack::start_saved_selection(user_dir);
        self.base_mut().set_process_input(true);
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>("ClientBridge")
        else {
            godot_print!("[mornlea-host] bridge=failed error=ClientBridge node is missing");
            return;
        };
        if let Err(error) = check_bridge_identity() {
            godot_print!("[mornlea-host] bridge=failed error={error}");
            return;
        }
        godot_print!("[mornlea-lifecycle] host-init=app");
        let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        else {
            self.set_join_status("Rust feature activation failed", true);
            return;
        };
        let plan = host.bind_mut().activate_catalog_typed(
            CATALOG_PATH,
            bridge,
            self.catalog_epoch,
            default_open_spec(),
        );
        godot_print!("[mornlea-host] catalog={}", plan.to_json());
        if !plan.ok {
            self.set_join_status("Rust feature activation failed", true);
            return;
        }
        self.set_join_status("", false);
        let prefix = "--mornlea-rust-server=";
        let args = Os::singleton().get_cmdline_user_args();
        let all_args = Os::singleton().get_cmdline_args();
        let dev_mode = args
            .as_slice()
            .iter()
            .chain(all_args.as_slice().iter())
            .any(|arg| arg.to_string() == "--dev");
        self.dev_mode = dev_mode;
        host.bind_mut().set_dev_mode(dev_mode);
        let app_root = self.to_gd();
        let mut parent = self.base().clone();
        self.connect_overlay = Some(ConnectOverlay::mount(&mut parent, &app_root));
        self.texture_pack_overlay = Some(TexturePackOverlay::mount(&mut parent, &app_root));
        let servers: Vec<String> = args
            .as_slice()
            .iter()
            .filter_map(|arg| arg.to_string().strip_prefix(prefix).map(str::to_string))
            .collect();
        if servers.is_empty() {
            godot_print!("[mornlea-host] state=idle network=not-started");
            if let Some(overlay) = self.connect_overlay.as_mut() {
                overlay.show_offline();
            }
            return;
        }
        let outcome = if servers.len() == 1 {
            self.connect_server(&servers[0])
        } else {
            let err = "duplicate endpoint".to_string();
            if let Some(overlay) = self.connect_overlay.as_mut() {
                overlay.on_connect_error(&err);
            }
            Err(err)
        };
        if let Err(failure) = outcome {
            godot_print!("[mornlea-host] connect=failed error={failure}");
        }
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        let visible = self
            .texture_pack_overlay
            .as_ref()
            .is_some_and(TexturePackOverlay::is_visible);
        if !visible {
            return;
        }
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if !key.is_pressed() || key.is_echo() || key.get_keycode() != Key::ESCAPE {
            return;
        }
        let restore_pause = self
            .texture_pack_overlay
            .as_mut()
            .is_some_and(|overlay| overlay.cancel() && overlay.from_pause());
        if restore_pause {
            self.restore_pause_if_texture_packs();
        }
        if let Some(mut viewport) = self.base().get_viewport() {
            viewport.set_input_as_handled();
        }
    }

    fn process(&mut self, _delta: f64) {
        crate::hud::settings::poll();
        if let Some(outcome) = texture_pack::poll() {
            self.handle_texture_pack_outcome(outcome);
        }
        if let Some(catalog) = texture_pack::poll_catalog()
            && let Some(overlay) = self.texture_pack_overlay.as_mut()
        {
            overlay.on_catalog_loaded(catalog.discovered, catalog.display_names);
        }
        let (notice, mode) = match self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        {
            Some(mut host) => {
                let mut bound = host.bind_mut();
                (
                    bound.take_disconnect_notice(),
                    Some(bound.ui_mode().clone()),
                )
            }
            None => (None, None),
        };
        if let Some(reason) = notice
            && let Some(overlay) = self.connect_overlay.as_mut()
        {
            overlay.show_disconnected(Some(reason.as_str()));
        }
        let overlay_visible = self
            .texture_pack_overlay
            .as_ref()
            .is_some_and(TexturePackOverlay::is_visible);
        if matches!(mode, Some(DesktopUiMode::TexturePacks))
            && !overlay_visible
            && let Some(overlay) = self.texture_pack_overlay.as_mut()
        {
            overlay.open_from_store(true);
        }
    }

    fn exit_tree(&mut self) {
        self.texture_pack_overlay = None;
        self.connect_overlay = None;
        if let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        {
            host.bind_mut().deactivate();
            crate::terrain_resources::clear_software_resources();
            godot_print!("[mornlea-lifecycle] host-deinit=features");
        }
        if self
            .base()
            .try_get_node_as::<MornleaClientBridge>("ClientBridge")
            .is_some()
        {
            godot_print!("[mornlea-lifecycle] host-deinit=bridge");
        }
    }
}

#[godot_api]
impl MornleaAppRoot {
    #[func]
    fn request_connect(&mut self, address: GString) -> GString {
        match self.connect_server(&address.to_string()) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err.as_str()),
        }
    }

    #[func]
    fn on_connect_pressed(&mut self) {
        let address = self
            .connect_overlay
            .as_ref()
            .map(ConnectOverlay::address_input)
            .unwrap_or_default();
        if let Err(failure) = self.connect_server(&address) {
            godot_print!("[mornlea-host] connect=failed error={failure}");
        }
    }

    #[func]
    fn on_address_submitted(&mut self, address: GString) {
        if let Err(failure) = self.connect_server(&address.to_string()) {
            godot_print!("[mornlea-host] connect=failed error={failure}");
        }
    }

    #[func]
    fn on_quit_pressed(&mut self) {
        if let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        {
            host.bind_mut().deactivate();
        }
        if let Some(mut tree) = self.base().get_tree_or_null() {
            tree.set_auto_accept_quit(true);
            tree.quit();
        }
    }

    #[func]
    fn on_texture_packs_pressed(&mut self) {
        if let Some(overlay) = self.texture_pack_overlay.as_mut() {
            overlay.open_from_store(false);
        }
    }

    #[func]
    fn on_tp_open_folder_pressed(&mut self) {
        if let Some(overlay) = self.texture_pack_overlay.as_mut() {
            overlay.open_folder();
        }
    }

    #[func]
    fn on_tp_toggle_pack(&mut self, folder: GString) {
        if let Some(overlay) = self.texture_pack_overlay.as_mut() {
            overlay.toggle(&folder.to_string());
        }
    }

    #[func]
    fn on_tp_move_pack(&mut self, folder: GString, delta: i64) {
        if let Some(overlay) = self.texture_pack_overlay.as_mut() {
            overlay.move_by(&folder.to_string(), delta);
        }
    }

    #[func]
    fn on_tp_done_pressed(&mut self) {
        let (draft, closed_from_pause) = match self.texture_pack_overlay.as_mut() {
            Some(overlay) => {
                let draft = overlay.begin_done();
                let closed = draft.is_none() && !overlay.is_visible() && overlay.from_pause();
                (draft, closed)
            }
            None => return,
        };
        if let Some(enabled) = draft {
            if let Err(err) = texture_pack::request_apply(enabled)
                && let Some(overlay) = self.texture_pack_overlay.as_mut()
            {
                overlay.on_apply_failed(err, texture_pack::enabled_packs());
            }
        } else if closed_from_pause {
            self.restore_pause_if_texture_packs();
        }
    }
}

impl MornleaAppRoot {
    fn handle_texture_pack_outcome(&mut self, outcome: ApplyOutcome) {
        match outcome {
            ApplyOutcome::Applied { enabled } => {
                if let Some(bridge) = self
                    .base()
                    .try_get_node_as::<MornleaClientBridge>("ClientBridge")
                {
                    bridge.bind().refresh_terrain_atlas();
                }
                let restore_pause = self.texture_pack_overlay.as_mut().is_some_and(|overlay| {
                    overlay.on_apply_succeeded(enabled) && overlay.from_pause()
                });
                if restore_pause {
                    self.restore_pause_if_texture_packs();
                }
            }
            ApplyOutcome::Failed {
                error,
                reverted_to,
                startup,
            } => {
                if startup {
                    godot_warn!("[mornlea-texpack] startup pack load failed: {error}");
                } else if let Some(overlay) = self.texture_pack_overlay.as_mut() {
                    overlay.on_apply_failed(error, reverted_to);
                }
            }
        }
    }

    fn restore_pause_if_texture_packs(&mut self) {
        if let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        {
            let mut bound = host.bind_mut();
            if matches!(bound.ui_mode(), DesktopUiMode::TexturePacks) {
                bound.set_ui_mode(DesktopUiMode::Paused);
            }
        }
    }
    fn connect_server(&mut self, address: &str) -> Result<(), String> {
        let normalized = match self.connect_overlay.as_mut() {
            Some(overlay) => overlay.begin_connect(address).map_err(str::to_string)?,
            None => {
                let trimmed = address.trim();
                parse_tcp_address(trimmed).map_err(str::to_string)?;
                trimmed.to_string()
            }
        };
        match self.connect_server_inner(&normalized) {
            Ok(()) => {
                if let Some(overlay) = self.connect_overlay.as_mut() {
                    overlay.on_connected();
                }
                Ok(())
            }
            Err(err) => {
                if let Some(overlay) = self.connect_overlay.as_mut() {
                    overlay.on_connect_error(&err);
                }
                Err(err)
            }
        }
    }

    fn connect_server_inner(&mut self, address: &str) -> Result<(), String> {
        let socket = parse_tcp_address(address).map_err(str::to_string)?;
        let (player_bytes, player_hex) = load_or_create_player_id().map_err(str::to_string)?;
        let player_id = PlayerId::try_from_bytes(player_bytes)
            .map_err(|_| "cannot load the local player identity".to_string())?;
        let display_name = format!("Player{}", &player_hex[..6]);
        let start = LoginStart::new(player_id, display_name, DEFAULT_VIEW_DISTANCE)
            .map_err(|_| "invalid local login identity".to_string())?;
        let identity = ClientIdentity::try_new(start)
            .map_err(|_| "invalid local login identity".to_string())?;
        let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        else {
            return Err("Rust connection failed".to_string());
        };
        if host.bind().active_count() == 0 {
            let Some(bridge) = self
                .base()
                .try_get_node_as::<MornleaClientBridge>("ClientBridge")
            else {
                return Err("ClientBridge node is missing".to_string());
            };
            self.catalog_epoch = self.catalog_epoch.saturating_add(1);
            let plan = host.bind_mut().activate_catalog_typed(
                CATALOG_PATH,
                bridge,
                self.catalog_epoch,
                default_open_spec(),
            );
            if !plan.ok {
                return Err(plan
                    .errors
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Rust feature activation failed".to_string()));
            }
            host.bind_mut().set_dev_mode(self.dev_mode);
        }
        host.bind_mut()
            .connect_typed(Endpoint::Tcp(socket), identity)
    }

    fn set_join_status(&mut self, text: &str, visible: bool) {
        if let Some(mut label) = self.base().try_get_node_as::<Label>("JoinStatus") {
            if !text.is_empty() {
                label.set_text(text);
            }
            label.set_visible(visible);
        }
    }
}
