use std::rc::Rc;

use godot::classes::image::Format as ImageFormat;
use godot::classes::rendering_server::TextureLayeredType;
use godot::classes::{
    FileAccess, INode, Json, Node, Node3D, RenderingServer, ResourceLoader, ShaderMaterial,
};
use godot::prelude::*;

use crate::abi;
use crate::client_core::{
    self, ClientHandle, CoreCalls, ProducerLoadFailure, PullFamily, producer_identity,
    production_core_calls,
};
use crate::feature_negotiation::PILOT_FAMILIES;
use crate::frame_decode::{TypedFrame, apply_environment_projection, decode_frame_record};
use crate::lifecycle;
use crate::pull_buffers::{PullBufferSet, pull_via_buffer};
use crate::status_decode::{TypedStatus, decode_status_record};
use crate::terrain_bridge::{
    BridgeTerrain, TerrainFrameSummary, TerrainIngestSummary, TerrainInputs,
};
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::{TerrainMaterials, TerrainRenderer, production_render_backend};

const GODOT_API_MAJOR: i64 = 4;
const GODOT_API_MINOR: i64 = 7;
const GODOT_RUST_VERSION: &str = "0.5.5";

// Pinned atlas identity the Rust-side loader validates before building the
// layered texture: the same fields the world feature's Python bind pins
// (schema version, pixel format, layer size, mip count, storage order, and
// pixel file name). The manifest's byte-level currency is enforced by the
// asset gate; this validation fails closed on identity drift only.
const ATLAS_MANIFEST_SCHEMA_VERSION: i64 = 1;
const ATLAS_FORMAT: &str = "RGBA8";
const ATLAS_LAYER_SIZE: i64 = 16;
const ATLAS_MIP_LEVELS: i64 = 5;
const ATLAS_STORAGE_ORDER: &str = "layer-major,mip-major";
const ATLAS_MANIFEST_PATH: &str = "res://assets/generated/manifest.json";
pub(crate) const ATLAS_PIXELS_PATH: &str = "res://assets/generated/atlas.rgba8";
const ATLAS_LAYER_NAME: &str = "atlas.rgba8";
/// Bytes of one atlas layer: the full 16x16 RGBA8 mip chain (256+64+16+4+1
/// texels, four bytes each).
pub(crate) const ATLAS_LAYER_BYTES: usize = 1364;

struct TerrainAtlas {
    texture: Rid,
    pixels: PackedByteArray,
}

impl Drop for TerrainAtlas {
    fn drop(&mut self) {
        if !MornleaClientBridge::on_main_thread() {
            godot_error!("[mornlea-terrain] refusing off-main-thread atlas RID free");
            return;
        }
        RenderingServer::singleton().free_rid(self.texture);
    }
}

#[cfg(test)]
pub(crate) const BRIDGE_CLASS_NAME: &str = "MornleaClientBridge";
#[cfg(test)]
pub(crate) const IDENTITY_METHODS: [&str; 7] = [
    "client_core_abi_major",
    "client_core_abi_minor",
    "godot_api_major",
    "godot_api_minor",
    "godot_rust_version",
    "lifecycle_stage",
    "supports_godot_api",
];

/// The eight rust-producer facade methods in the frozen facade-contract
/// order. Every one marshals its Godot arguments into owned boundary copies
/// and calls the shared engine-independent routines in
/// `client_core::rust_core`; the old `session_*` surface above stays the
/// explicitly pilot-only Go path.
#[cfg(test)]
pub(crate) const RUST_FACADE_METHODS: [&str; 8] = [
    "open_core",
    "connect",
    "submit_typed_input",
    "step",
    "pull_typed_frame",
    "family_table",
    "reset",
    "close",
];

mod boundary;
use boundary::*;

mod session;
use session::BridgeSession;
mod api_pilot;
mod api_rust;
mod api_terrain;

/// One typed manifest-field reader: the engine's own JSON parse hands back
/// a Variant, and every field is read through the typed conversion so a
/// drifted manifest fails closed instead of decoding as zero.
fn variant_field<T: godot::meta::FromGodot>(dictionary: &VarDictionary, name: &str) -> Option<T> {
    dictionary
        .get(name)
        .and_then(|value| value.try_to::<T>().ok())
}

/// The project-owned native bridge: identity statics for qualification plus
/// one scene-held session surface whose every value is a Godot-owned typed
/// value (integers, strings, dictionaries, packed byte arrays). Python never
/// receives a pointer, a raw buffer it must free, or a producer status it
/// cannot classify.
///
/// Main-thread discipline: Godot dispatches node calls on the main thread and
/// the bridge guards every instance method with `godot::init::is_main_thread`
/// anyway, answering off-thread calls with the internal status word instead
/// of panicking, so the single session is never raced.
#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaClientBridge {
    session: BridgeSession,
    /// The rust-producer core arena. It is disjoint from the pilot
    /// `session` above: rust mode never loads the Go producer and the pilot
    /// path never touches a core token.
    rust_cores: crate::client_core::rust_core::CoreArena,
    /// The bridge owns this atlas until both sessions release their terrain resources.
    terrain_atlas: Option<Rc<TerrainAtlas>>,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaClientBridge {
    fn init(base: Base<Node>) -> Self {
        Self {
            session: BridgeSession::new(production_core_calls()),
            rust_cores: crate::client_core::rust_core::CoreArena::new(),
            terrain_atlas: None,
            base,
        }
    }

    fn exit_tree(&mut self) {
        // Node teardown is the one owner-side moment the atlas may be
        // freed: close resets the stage, detach_terrain drops the terrain
        // backend (including any software draw callback and composite
        // instance), and the rendering server still exists on this thread.
        self.session.close();
        if let Err(error) = crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.close_all()
        }) {
            godot_error!("Rust client bridge teardown failed: {error:?}");
        }
        self.session.detach_terrain();
        self.terrain_atlas = None;
    }
}

#[godot_api]
impl MornleaClientBridge {
    #[cfg(feature = "runtime-qualification")]
    pub(crate) fn qualification_panic_result(&mut self) -> VarDictionary {
        // The expected probe panic must not masquerade as an uncaught engine error.
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {
            eprintln!("[mornlea-rust-session] expected-native-panic");
        }));
        let result = self.rust_call(
            || -> Result<crate::abi::boundary::BoundaryValue, _> {
                panic!("native boundary qualification panic")
            },
            |arena, token| arena.family_table_routine(token),
        );
        std::panic::set_hook(previous);
        result
    }

    #[cfg(feature = "runtime-qualification")]
    pub(crate) fn qualification_releases(&self) -> usize {
        self.rust_cores.releases()
    }

    #[cfg(feature = "runtime-qualification")]
    pub(crate) fn qualification_token(&mut self) -> VarDictionary {
        self.rust_call(
            || Ok(()),
            |arena, ()| {
                crate::abi::boundary::outcome(
                    arena
                        .qualification_live_token()
                        .map(|token| token.to_boundary()),
                )
            },
        )
    }

    // Identity calls are deliberately allocation-free except for the Godot string
    // conversion and do not create a second path to engine or gameplay state.
    // The client-core identity comes from the header-pinned abi module, so a
    // header bump moves the Godot-visible identity with it.
    #[func]
    fn client_core_abi_major() -> i64 {
        i64::from(abi::ABI_MAJOR)
    }

    #[func]
    fn client_core_abi_minor() -> i64 {
        i64::from(abi::ABI_MINOR)
    }

    #[func]
    fn godot_api_major() -> i64 {
        GODOT_API_MAJOR
    }

    #[func]
    fn godot_api_minor() -> i64 {
        GODOT_API_MINOR
    }

    #[func]
    fn godot_rust_version() -> GString {
        GODOT_RUST_VERSION.into()
    }

    #[func]
    fn lifecycle_stage() -> GString {
        lifecycle::current_stage().into()
    }

    #[func]
    fn supports_godot_api(major: i64, minor: i64) -> bool {
        lifecycle::supports_godot_api(major, minor)
    }

    // -----------------------------------------------------------------
    // The rust-producer facade. Each method marshals its Godot arguments
    // into an owned boundary copy and calls the identical engine-free
    // routine the adapter tests drive; the result dictionary is the closed
    // ok/value/error envelope. These paths create the safe Rust core and
    // never the Go loader or its CoreCalls table.
    // -----------------------------------------------------------------
}

#[cfg(test)]
#[path = "bridge/tests.rs"]
mod tests;
