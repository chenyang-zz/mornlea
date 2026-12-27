use ::client::contracts::SessionEpoch;
use ::client::presentation::frame::PresentationFrame;
use godot::classes::{FileAccess, INode, Json, Node, Node3D, ResourceLoader, ShaderMaterial};
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::host::feature_host::MornleaFeatureHost;
use crate::terrain_bridge::TerrainInputs;
use crate::terrain_lod::FarTerrainRenderer;

use super::environment::MornleaEnvironmentFeature;
use super::particles::ParticleRenderer;
use super::weather::WeatherRenderer;

pub(crate) const OPAQUE_MATERIAL_PATH: &str = "res://features/world/terrain_near/opaque.tres";
pub(crate) const CUTOUT_MATERIAL_PATH: &str = "res://features/world/terrain_near/cutout.tres";
pub(crate) const WATER_MATERIAL_PATH: &str = "res://features/world/terrain_near/water.tres";
pub(crate) const OPAQUE_SHADER_PATH: &str = "res://features/world/terrain_near/opaque.gdshader";
pub(crate) const CUTOUT_SHADER_PATH: &str = "res://features/world/terrain_near/cutout.gdshader";
pub(crate) const WATER_SHADER_PATH: &str = "res://features/world/terrain_near/water.gdshader";
pub(crate) const ATLAS_MANIFEST_PATH: &str = "res://assets/generated/manifest.json";
pub(crate) const ATLAS_PIXELS_PATH: &str = "res://assets/generated/atlas.rgba8";

const ATLAS_MANIFEST_SCHEMA_VERSION: f64 = 1.0;
const ATLAS_FORMAT: &str = "RGBA8";
const ATLAS_LAYER_SIZE: f64 = 16.0;
const ATLAS_MIP_LEVELS: f64 = 5.0;
const ATLAS_STORAGE_ORDER: &str = "layer-major,mip-major";
const ATLAS_FILE_NAME: &str = "atlas.rgba8";

const SHADER_REQUIRED_TOKENS: &[&str] = &[
    "shader_type spatial",
    "sampler2DArray atlas",
    "uniform float daylight",
    "filter_nearest_mipmap",
    "repeat_enable",
    "cull_disabled",
    "varying vec4 terrain_data",
];

pub(crate) fn validate_shader_code(surface: &str, code: &str) -> Result<(), String> {
    if code.is_empty() {
        return Err(format!("the {surface} terrain shader code is unavailable"));
    }
    let class_tokens: &[&str] = match surface {
        "opaque" => &["depth_draw_always"],
        "cutout" => &["depth_draw_always", "discard"],
        "water" => &["blend_mix", "depth_draw_never", "ALPHA ="],
        _ => return Err(format!("unknown terrain surface class {surface}")),
    };
    for &token in SHADER_REQUIRED_TOKENS.iter().chain(class_tokens.iter()) {
        if !code.contains(token) {
            return Err(format!(
                "the {surface} terrain shader lost the pinned parameter {token}"
            ));
        }
    }
    Ok(())
}

fn validate_material(material_path: &str, shader_path: &str, surface: &str) -> Result<(), String> {
    let loaded = ResourceLoader::singleton()
        .load(material_path)
        .ok_or_else(|| format!("the {surface} terrain material could not be loaded"))?;
    let material = loaded
        .try_cast::<ShaderMaterial>()
        .map_err(|_| format!("the {surface} terrain material could not be loaded"))?;
    let shader = material
        .get_shader()
        .ok_or_else(|| format!("the {surface} terrain material has no shader"))?;
    if shader.get_path() != shader_path {
        return Err(format!(
            "the {surface} terrain shader is not the pinned resource"
        ));
    }
    validate_shader_code(surface, &shader.get_code().to_string())
}

fn dict_number(dictionary: &VarDictionary, key: &str) -> Option<f64> {
    let value = dictionary.get(key)?;
    if value.get_type() == VariantType::BOOL {
        return None;
    }
    value
        .try_to::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.fract() == 0.0)
}

fn dict_text(dictionary: &VarDictionary, key: &str) -> Option<String> {
    dictionary
        .get(key)
        .and_then(|v| v.try_to::<GString>().ok())
        .map(|s| s.to_string())
}

fn validate_atlas_manifest_godot(manifest_text: &str) -> Result<(), String> {
    if manifest_text.is_empty() {
        return Err("the atlas manifest is missing".to_string());
    }
    let parsed = Json::parse_string(manifest_text);
    let dictionary = parsed
        .try_to::<VarDictionary>()
        .map_err(|_| "the atlas manifest is not valid JSON".to_string())?;
    let schema = dict_number(&dictionary, "schema_version")
        .ok_or_else(|| "the atlas manifest schema version is missing".to_string())?;
    if schema != ATLAS_MANIFEST_SCHEMA_VERSION {
        return Err("the atlas manifest schema version is not supported".to_string());
    }
    let atlas = dictionary
        .get("atlas")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .ok_or_else(|| "the atlas manifest has no atlas identity".to_string())?;
    for (field, expected, description) in [
        ("format", ATLAS_FORMAT, "pixel format"),
        ("storage_order", ATLAS_STORAGE_ORDER, "storage order"),
        ("path", ATLAS_FILE_NAME, "pixel file name"),
    ] {
        if dict_text(&atlas, field).as_deref() != Some(expected) {
            return Err(format!(
                "the atlas manifest {description} is not {expected}"
            ));
        }
    }
    for (field, expected, description) in [
        ("width", ATLAS_LAYER_SIZE, "layer width"),
        ("height", ATLAS_LAYER_SIZE, "layer height"),
        ("mip_levels", ATLAS_MIP_LEVELS, "mip level count"),
    ] {
        if dict_number(&atlas, field) != Some(expected) {
            return Err(format!(
                "the atlas manifest {description} is not {}",
                expected as i64
            ));
        }
    }
    let layers = dict_number(&atlas, "layers").unwrap_or(0.0);
    if layers < 1.0 {
        return Err("the atlas manifest reports no atlas layers".to_string());
    }
    Ok(())
}

fn validate_configuration() -> Result<(), String> {
    for (surface, material, shader) in [
        ("opaque", OPAQUE_MATERIAL_PATH, OPAQUE_SHADER_PATH),
        ("cutout", CUTOUT_MATERIAL_PATH, CUTOUT_SHADER_PATH),
        ("water", WATER_MATERIAL_PATH, WATER_SHADER_PATH),
    ] {
        validate_material(material, shader, surface)?;
    }
    let manifest_text = FileAccess::get_file_as_string(ATLAS_MANIFEST_PATH).to_string();
    validate_atlas_manifest_godot(&manifest_text)?;
    if !FileAccess::file_exists(ATLAS_PIXELS_PATH) {
        return Err("the generated atlas pixels are missing".to_string());
    }
    Ok(())
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaWorldFeature {
    bridge: Option<Gd<MornleaClientBridge>>,
    terrain_near: Option<Gd<Node3D>>,
    environment: Option<Gd<MornleaEnvironmentFeature>>,
    weather: WeatherRenderer,
    particles: ParticleRenderer,
    terrain_lod: FarTerrainRenderer,
    cached_session: Option<(CoreTokenValue, SessionEpoch)>,
    far_terrain_pending_enable: bool,
    epoch: i64,
    active: bool,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaWorldFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            terrain_near: None,
            environment: None,
            weather: WeatherRenderer::default(),
            particles: ParticleRenderer::default(),
            terrain_lod: FarTerrainRenderer::default(),
            cached_session: None,
            far_terrain_pending_enable: false,
            epoch: 0,
            active: false,
            base,
        }
    }

    fn ready(&mut self) {
        self.environment = self
            .base()
            .try_get_node_as::<MornleaEnvironmentFeature>("Environment");
    }

    fn process(&mut self, delta: f64) {
        if !self.active {
            return;
        }
        // MornleaFeatureHost is unborrowed during child _process ticks, so enabling
        // far terrain and reading session handles here avoids re-entrant Gd borrows.
        if self.far_terrain_pending_enable {
            self.sync_host_far_terrain();
        }
        self.refresh_session_and_flush_lod();

        let dt = delta as f32;
        let thunder_flash = self.weather.step(dt);
        self.particles.step(dt);
        if let Some(environment) = self.environment.as_mut() {
            let mut env = environment.bind_mut();
            env.set_thunder_flash(thunder_flash);
            self.terrain_lod.set_daylight(env.current_daylight());
        }
    }
}

#[godot_api]
impl MornleaWorldFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "world" {
            GString::new()
        } else {
            GString::from("unexpected world feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("the typed bridge service node is missing");
        };
        match self.bind_bridge(bridge) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err.as_str()),
        }
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        match self.activate(epoch) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err.as_str()),
        }
    }

    #[func]
    fn reset_feature(&mut self, epoch: i64) {
        self.reset(epoch);
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn sync_host_far_terrain_deferred(&mut self) {
        if self.active && self.far_terrain_pending_enable {
            self.sync_host_far_terrain();
        }
    }
}

impl MornleaWorldFeature {
    pub(crate) fn bind_bridge(&mut self, bridge: Gd<MornleaClientBridge>) -> Result<(), String> {
        let Some(terrain_near) = self.base().try_get_node_as::<Node3D>("TerrainNear") else {
            return Err("the near-field terrain compartment is missing".to_string());
        };
        let Some(environment) = self.environment.as_mut() else {
            return Err("the environment presentation compartment is missing".to_string());
        };
        validate_configuration()?;
        environment.bind_mut().bind_environment()?;
        self.bridge = Some(bridge);
        self.terrain_near = Some(terrain_near);
        Ok(())
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), String> {
        let (Some(bridge), Some(terrain_near)) = (self.bridge.as_mut(), self.terrain_near.as_ref())
        else {
            return Err("activation before bind".to_string());
        };
        let inputs = TerrainInputs {
            opaque: OPAQUE_MATERIAL_PATH.to_string(),
            cutout: CUTOUT_MATERIAL_PATH.to_string(),
            water: WATER_MATERIAL_PATH.to_string(),
            scenario: terrain_near.get_path().to_string(),
        };
        if let Err((status, detail)) = bridge.bind_mut().attach_terrain_typed(inputs) {
            let suffix = if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            };
            return Err(format!(
                "the native terrain renderer could not attach (status {status}){suffix}"
            ));
        }
        self.epoch = epoch;
        self.active = true;
        if let Some(environment) = self.environment.as_mut()
            && let Err(err) = environment.bind_mut().activate()
        {
            self.active = false;
            bridge.bind_mut().detach_terrain_typed();
            return Err(err.to_string());
        }
        let mut base = self.base().clone();
        self.weather.mount(&mut base);
        self.particles.mount(&mut base);
        self.terrain_lod.mount(&mut base);
        self.cached_session = None;
        self.far_terrain_pending_enable = true;
        self.base_mut()
            .call_deferred("sync_host_far_terrain_deferred", &[]);
        Ok(())
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.cached_session = None;
        self.weather.reset();
        self.particles.reset();
        self.terrain_lod.reset();
        if let Some(environment) = self.environment.as_mut() {
            environment.bind_mut().reset();
        }
        if self.active {
            self.far_terrain_pending_enable = true;
            self.base_mut()
                .call_deferred("sync_host_far_terrain_deferred", &[]);
        }
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.far_terrain_pending_enable = false;
        self.cached_session = None;
        self.weather.deactivate();
        self.particles.deactivate();
        self.terrain_lod.deactivate();
        if let Some(bridge) = self.bridge.as_mut() {
            bridge.bind_mut().detach_terrain_typed();
        }
        self.bridge = None;
        self.terrain_near = None;
        if let Some(environment) = self.environment.as_mut() {
            environment.bind_mut().deactivate();
        }
        self.environment = None;
        self.epoch = 0;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        let Some(environment) = self.environment.as_mut() else {
            return Err("the environment presentation is missing".to_string());
        };
        let daylight = {
            let mut env = environment.bind_mut();
            env.apply_frame(frame);
            env.current_daylight()
        };
        self.weather.apply_frame(frame);
        self.particles.apply_frame(frame);
        self.terrain_lod.set_daylight(daylight);
        self.terrain_lod
            .apply_frame(frame, self.bridge.as_ref(), self.cached_session);
        Ok(())
    }

    fn sync_host_far_terrain(&mut self) {
        let Some(mut host) = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
        else {
            return;
        };
        host.bind_mut().set_far_terrain_enabled(true);
        self.far_terrain_pending_enable = false;
        if let Some((_, token, epoch)) = host.bind().session_handles() {
            self.cached_session = Some((token, epoch));
        }
    }

    fn refresh_session_and_flush_lod(&mut self) {
        let Some(host) = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
        else {
            return;
        };
        let Some((bridge, token, epoch)) = host.bind().session_handles() else {
            self.cached_session = None;
            return;
        };
        self.cached_session = Some((token, epoch));
        self.terrain_lod.flush_pending(&bridge, token, epoch);
    }
}
