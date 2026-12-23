use std::rc::Rc;

use godot::classes::image::Format as ImageFormat;
use godot::classes::rendering_server::TextureLayeredType;
use godot::classes::{
    FileAccess, INode, Json, Node, Node3D, RenderingServer, ResourceLoader, ShaderMaterial,
};
use godot::prelude::*;

use crate::abi;
use crate::lifecycle;
use crate::rust_core::CoreArena;
use crate::terrain_bridge::{BridgeTerrain, TerrainInputs};
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::{
    TerrainMaterialResources, TerrainMaterials, TerrainRenderer, production_render_backend,
};

const GODOT_API_MAJOR: i64 = 4;
const GODOT_API_MINOR: i64 = 7;
const GODOT_RUST_VERSION: &str = "0.5.5";

const ATLAS_MANIFEST_SCHEMA_VERSION: i64 = 1;
const ATLAS_FORMAT: &str = "RGBA8";
const ATLAS_LAYER_SIZE: i64 = 16;
const ATLAS_MIP_LEVELS: i64 = 5;
const ATLAS_STORAGE_ORDER: &str = "layer-major,mip-major";
const ATLAS_MANIFEST_PATH: &str = "res://assets/generated/manifest.json";
pub(crate) const ATLAS_PIXELS_PATH: &str = "res://assets/generated/atlas.rgba8";
const ATLAS_LAYER_NAME: &str = "atlas.rgba8";
/// Bytes of one atlas layer: the full 16x16 RGBA8 mip chain (256+64+16+4+1 texels * 4 B).
pub(crate) const ATLAS_LAYER_BYTES: usize = 1364;

pub(crate) struct TerrainAtlas {
    pub(crate) texture: Rid,
    pub(crate) pixels: PackedByteArray,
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
pub(crate) const IDENTITY_METHODS: [&str; 5] = [
    "godot_api_major",
    "godot_api_minor",
    "godot_rust_version",
    "lifecycle_stage",
    "supports_godot_api",
];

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

mod api_rust;
mod api_terrain;
mod boundary;
use boundary::*;

fn variant_field<T: godot::meta::FromGodot>(dictionary: &VarDictionary, name: &str) -> Option<T> {
    dictionary
        .get(name)
        .and_then(|value| value.try_to::<T>().ok())
}

/// Project-owned GDExtension node bridging Godot scripts to `CoreArena` and
/// the bounded terrain renderer. All instance calls guard main-thread
/// affinity and contain panics before returning to Godot.
#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaClientBridge {
    rust_cores: CoreArena,
    // Declared before `terrain_atlas` so terrain mesh/instance RIDs drop before
    // the shared atlas texture RID even outside `exit_tree`.
    terrain: Option<BridgeTerrain>,
    terrain_atlas: Option<Rc<TerrainAtlas>>,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaClientBridge {
    fn init(base: Base<Node>) -> Self {
        Self {
            rust_cores: CoreArena::new(),
            terrain: None,
            terrain_atlas: None,
            base,
        }
    }

    fn exit_tree(&mut self) {
        if let Err(error) = crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.close_all()
        }) {
            godot_error!("Rust client bridge teardown failed: {error:?}");
        }
        // Free terrain RIDs and join the mesh worker before freeing the shared atlas texture.
        self.terrain = None;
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
}

#[cfg(test)]
#[path = "bridge/tests.rs"]
mod tests;
