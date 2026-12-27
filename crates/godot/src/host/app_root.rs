use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use ::client::contracts::{ClientIdentity, ClientLimits, Endpoint};
use domain::PlayerId;
use godot::classes::{Crypto, INode, Label, Node, Os};
use godot::prelude::*;
use protocol::LoginStart;

use crate::abi::boundary::CoreOpenSpec;
use crate::bridge::MornleaClientBridge;
use crate::lifecycle;

use super::catalog::{parse_player_uuid_hex, parse_tcp_address};
use super::feature_host::MornleaFeatureHost;

const CATALOG_PATH: &str = "res://config/feature_catalog.tres";
const DEFAULT_VIEW_DISTANCE: u8 = 2;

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
    if !lifecycle::supports_godot_api(4, 7) {
        return Err("MornleaClientBridge rejected Godot API 4.7");
    }
    if (crate::GODOT_API_MAJOR, crate::GODOT_API_MINOR) != (4, 7) {
        return Err("MornleaClientBridge Godot API is not 4.7");
    }
    if crate::GODOT_RUST_VERSION != "0.5.5" {
        return Err("MornleaClientBridge godot-rust version is not 0.5.5");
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
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaAppRoot {
    fn init(base: Base<Node>) -> Self {
        Self { base }
    }

    fn ready(&mut self) {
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
        let plan =
            host.bind_mut()
                .activate_catalog_typed(CATALOG_PATH, bridge, 1, default_open_spec());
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
        host.bind_mut().set_dev_mode(dev_mode);
        let servers: Vec<String> = args
            .as_slice()
            .iter()
            .filter_map(|arg| arg.to_string().strip_prefix(prefix).map(str::to_string))
            .collect();
        if servers.is_empty() {
            godot_print!("[mornlea-host] state=idle network=not-started");
            return;
        }
        let outcome = if servers.len() == 1 {
            self.connect_server(&servers[0])
        } else {
            Err("duplicate endpoint".to_string())
        };
        if let Err(failure) = outcome {
            self.set_join_status(&failure, true);
            godot_print!("[mornlea-host] connect=failed error={failure}");
        }
    }

    fn exit_tree(&mut self) {
        if let Some(mut host) = self
            .base()
            .try_get_node_as::<MornleaFeatureHost>("FeatureHost")
        {
            host.bind_mut().deactivate();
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
}

impl MornleaAppRoot {
    fn connect_server(&mut self, address: &str) -> Result<(), String> {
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
