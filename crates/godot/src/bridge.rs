use std::cell::{Cell, RefCell};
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

const ATLAS_MANIFEST_SCHEMA_VERSION: i64 = 1;
const ATLAS_FORMAT: &str = "RGBA8";
const ATLAS_LAYER_SIZE: i64 = 16;
const ATLAS_MIP_LEVELS: i64 = 5;
const ATLAS_STORAGE_ORDER: &str = "layer-major,mip-major";
const ATLAS_MANIFEST_PATH: &str = "res://assets/generated/manifest.json";
pub(crate) const ATLAS_PIXELS_PATH: &str = "res://assets/generated/atlas.rgba8";
const ATLAS_LAYER_NAME: &str = "atlas.rgba8";
pub(crate) const ATLAS_LAYER_BYTES: usize = (16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1) * 4;

pub(crate) struct TerrainAtlas {
    pub(crate) texture: Cell<Rid>,
    pub(crate) pixels: Rc<RefCell<(u64, PackedByteArray)>>,
    pub(crate) bound_materials: RefCell<Vec<Gd<ShaderMaterial>>>,
}

impl TerrainAtlas {
    pub(crate) fn bind_material(&self, material: &Gd<ShaderMaterial>) {
        let rid = material.get_rid();
        if rid.is_invalid() {
            return;
        }
        RenderingServer::singleton().material_set_param(
            rid,
            "atlas",
            &Variant::from(self.texture.get()),
        );
        let mut bound = self.bound_materials.borrow_mut();
        if !bound.iter().any(|existing| existing.get_rid() == rid) {
            bound.push(material.clone());
        }
    }

    pub(crate) fn replace(&self, new_texture: Rid, next_gen: u64, next_pixels: PackedByteArray) {
        let mut server = RenderingServer::singleton();
        for material in self.bound_materials.borrow().iter() {
            let rid = material.get_rid();
            if rid.is_valid() {
                server.material_set_param(rid, "atlas", &Variant::from(new_texture));
            }
        }
        let previous = self.texture.replace(new_texture);
        *self.pixels.borrow_mut() = (next_gen, next_pixels);
        if previous.is_valid() && previous != new_texture {
            server.free_rid(previous);
        }
    }
}

impl Drop for TerrainAtlas {
    fn drop(&mut self) {
        if !MornleaClientBridge::on_main_thread() {
            godot_error!("[mornlea-terrain] refusing off-main-thread atlas RID free");
            return;
        }
        let mut server = RenderingServer::singleton();
        for material in self.bound_materials.borrow_mut().drain(..) {
            let rid = material.get_rid();
            if rid.is_valid() {
                server.material_set_param(rid, "atlas", &Variant::nil());
            }
        }
        server.free_rid(self.texture.get());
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
    "connect_core",
    "submit_typed_input",
    "step",
    "pull_typed_frame",
    "family_table",
    "reset",
    "close",
];

mod api_rust;
mod api_terrain;
pub(crate) mod boundary;
use boundary::*;

fn variant_field<T: godot::meta::FromGodot>(dictionary: &VarDictionary, name: &str) -> Option<T> {
    dictionary
        .get(name)
        .and_then(|value| value.try_to::<T>().ok())
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaClientBridge {
    rust_cores: CoreArena,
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
        self.terrain = None;
        self.terrain_atlas = None;
    }
}

#[godot_api]
impl MornleaClientBridge {
    #[cfg(feature = "runtime-qualification")]
    pub(crate) fn qualification_panic_result(&mut self) -> VarDictionary {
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
        i64::from(crate::GODOT_API_MAJOR)
    }

    #[func]
    fn godot_api_minor() -> i64 {
        i64::from(crate::GODOT_API_MINOR)
    }

    #[func]
    fn godot_rust_version() -> GString {
        crate::GODOT_RUST_VERSION.into()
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
