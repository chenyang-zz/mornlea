pub(crate) mod sky;

use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::{Dimension, FogType, Season, Weather};
use godot::classes::environment::{AmbientSource, BgMode, FogMode};
use godot::classes::{INode, Node, ResourceLoader, ShaderMaterial, WorldEnvironment};
use godot::prelude::*;

use super::frame_admitted;
use super::world::{CUTOUT_MATERIAL_PATH, OPAQUE_MATERIAL_PATH, WATER_MATERIAL_PATH};
use sky::{SkyAtmosphere, compute_atmosphere};

pub(crate) const WEATHER_CLEAR: i64 = 0;
pub(crate) const WEATHER_RAIN: i64 = 1;
pub(crate) const WEATHER_THUNDER: i64 = 2;

const TERRAIN_MATERIAL_PATHS: [&str; 3] = [
    OPAQUE_MATERIAL_PATH,
    CUTOUT_MATERIAL_PATH,
    WATER_MATERIAL_PATH,
];

pub(crate) fn weather_code(weather: Weather) -> i64 {
    match weather {
        Weather::Clear => WEATHER_CLEAR,
        Weather::Rain => WEATHER_RAIN,
        Weather::Thunder => WEATHER_THUNDER,
    }
}

pub(crate) fn season_code(season: Season) -> i64 {
    match season {
        Season::Spring => 0,
        Season::Summer => 1,
        Season::Autumn => 2,
        Season::Winter => 3,
    }
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaEnvironmentFeature {
    world_environment: Option<Gd<WorldEnvironment>>,
    terrain_materials: [Option<Gd<ShaderMaterial>>; 3],
    active: bool,
    weather_state: Weather,
    season_state: Season,
    dimension: Dimension,
    display_time_ticks: u16,
    thunder_flash: f32,
    atmosphere: SkyAtmosphere,
    software_terrain: bool,
    last_synced: Option<(Dimension, u16, Weather, Season, i32, bool)>,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaEnvironmentFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            world_environment: None,
            terrain_materials: [None, None, None],
            active: false,
            weather_state: Weather::Clear,
            season_state: Season::Spring,
            dimension: Dimension::OVERWORLD,
            display_time_ticks: 6_000,
            thunder_flash: 0.0,
            atmosphere: SkyAtmosphere::default(),
            software_terrain: false,
            last_synced: None,
            base,
        }
    }

    fn ready(&mut self) {
        self.world_environment = self
            .base()
            .try_get_node_as::<WorldEnvironment>("WorldEnvironment");
    }
}

#[godot_api]
impl MornleaEnvironmentFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "world.environment" {
            GString::new()
        } else {
            GString::from("unexpected environment feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, _services_path: GString) -> GString {
        match self.bind_environment() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn activate_feature(&mut self, _epoch: i64) -> GString {
        match self.activate() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
    }

    #[func]
    fn reset_feature(&mut self, _epoch: i64) {
        self.reset();
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn weather_kind(&self) -> i64 {
        weather_code(self.weather_state)
    }

    #[func]
    fn season_kind(&self) -> i64 {
        season_code(self.season_state)
    }

    #[func]
    fn daylight_level(&self) -> f32 {
        self.atmosphere.daylight
    }

    #[func]
    fn display_time(&self) -> i64 {
        i64::from(self.display_time_ticks)
    }
}

impl MornleaEnvironmentFeature {
    pub(crate) fn bind_environment(&mut self) -> Result<(), &'static str> {
        if self.world_environment.is_none() {
            return Err("the WorldEnvironment node is missing");
        }
        let mut loader = ResourceLoader::singleton();
        for (slot, path) in self
            .terrain_materials
            .iter_mut()
            .zip(TERRAIN_MATERIAL_PATHS)
        {
            *slot = loader
                .load(path)
                .and_then(|res| res.try_cast::<ShaderMaterial>().ok());
        }
        Ok(())
    }

    pub(crate) fn activate(&mut self) -> Result<(), &'static str> {
        if self.world_environment.is_none() {
            return Err("environment activation before bind");
        }
        self.active = true;
        self.last_synced = None;
        self.sync_visuals();
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.clear();
        self.last_synced = None;
        self.sync_visuals();
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.software_terrain = false;
        self.clear();
        self.last_synced = None;
        self.sync_visuals();
        self.world_environment = None;
        self.terrain_materials = [None, None, None];
    }

    pub(crate) fn set_software_terrain(&mut self, enabled: bool) {
        if self.software_terrain != enabled {
            self.software_terrain = enabled;
            self.last_synced = None;
            if self.active {
                self.sync_visuals();
            }
        }
    }

    pub(crate) fn current_atmosphere(&self) -> SkyAtmosphere {
        self.atmosphere
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active {
            return;
        }
        if !frame_admitted(frame) {
            self.clear();
            self.sync_visuals();
            return;
        }
        for family in frame.families() {
            if let FamilyRecords::WorldUi(records) = family.records() {
                for record in records.iter().rev() {
                    if let WorldUiView::Environment(environment) = record.view() {
                        let state = environment.world();
                        self.dimension = environment.dimension();
                        self.weather_state = state.weather();
                        self.season_state = state.season();
                        self.display_time_ticks = state.effective_day_phase();
                        if self.weather_state != Weather::Thunder
                            || !self.dimension.facts().allows_precipitation()
                        {
                            self.thunder_flash = 0.0;
                        }
                        self.sync_visuals();
                        return;
                    }
                }
            }
        }
    }

    pub(crate) fn set_thunder_flash(&mut self, flash: f32) {
        if !self.active {
            return;
        }
        let next = if self.dimension.facts().allows_precipitation()
            && self.weather_state == Weather::Thunder
            && flash.is_finite()
        {
            flash.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if (self.thunder_flash - next).abs() > 1e-3 {
            self.thunder_flash = next;
            self.sync_visuals();
        }
    }

    fn clear(&mut self) {
        self.weather_state = Weather::Clear;
        self.season_state = Season::Spring;
        self.dimension = Dimension::OVERWORLD;
        self.display_time_ticks = 6_000;
        self.thunder_flash = 0.0;
        self.atmosphere = SkyAtmosphere::default();
        self.last_synced = None;
    }

    fn sync_visuals(&mut self) {
        let flash_q = (self.thunder_flash * 100.0).round() as i32;
        let key = (
            self.dimension,
            self.display_time_ticks,
            self.weather_state,
            self.season_state,
            flash_q,
            self.software_terrain,
        );
        if self.last_synced == Some(key) {
            return;
        }
        self.last_synced = Some(key);

        let atmosphere = compute_atmosphere(
            self.dimension,
            self.display_time_ticks,
            self.weather_state,
            self.season_state,
            self.thunder_flash,
        );
        let lighting_changed = (self.atmosphere.daylight - atmosphere.daylight).abs() > 1e-4
            || (self.atmosphere.sky_light_floor - atmosphere.sky_light_floor).abs() > 1e-4;
        self.atmosphere = atmosphere;

        if let Some(world_env) = self.world_environment.as_ref()
            && let Some(mut env) = world_env.get_environment()
        {
            let [sr, sg, sb] = atmosphere.sky_color;
            let [fr, fg, fb] = atmosphere.fog_color;
            let [ar, ag, ab] = atmosphere.ambient_color;
            if self.software_terrain {
                env.set_background(BgMode::CANVAS);
                env.set_canvas_max_layer(crate::terrain_resources::SOFTWARE_BACKDROP_CANVAS_LAYER);
            } else {
                env.set_background(BgMode::COLOR);
                env.set_bg_color(Color::from_rgb(sr, sg, sb));
            }
            env.set_fog_enabled(true);
            match atmosphere.fog_type {
                FogType::Atmospheric => {
                    env.set_fog_mode(FogMode::EXPONENTIAL);
                    env.set_fog_density(atmosphere.fog_density);
                }
                FogType::Enclosed => {
                    env.set_fog_mode(FogMode::DEPTH);
                    env.set_fog_depth_begin(0.0);
                    env.set_fog_depth_end(48.0);
                }
            }
            env.set_fog_light_color(Color::from_rgb(fr, fg, fb));
            env.set_ambient_source(AmbientSource::COLOR);
            env.set_ambient_light_color(Color::from_rgb(ar, ag, ab));
            env.set_ambient_light_energy(atmosphere.ambient_energy);
        }

        if lighting_changed || !self.software_terrain {
            let daylight_variant = Variant::from(atmosphere.daylight);
            let sky_light_floor_variant = Variant::from(atmosphere.sky_light_floor);
            for material in self.terrain_materials.iter_mut().flatten() {
                material.set_shader_parameter("daylight", &daylight_variant);
                material.set_shader_parameter("sky_light_floor", &sky_light_floor_variant);
            }
        }
    }
}
