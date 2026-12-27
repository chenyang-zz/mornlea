use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::{Season, Weather};
use godot::classes::{INode, Node, WorldEnvironment};
use godot::prelude::*;

use super::frame_admitted;

pub(crate) const WEATHER_CLEAR: i64 = 0;
pub(crate) const WEATHER_RAIN: i64 = 1;
pub(crate) const WEATHER_THUNDER: i64 = 2;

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
    active: bool,
    weather: i64,
    season: i64,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaEnvironmentFeature {
    fn init(base: Base<Node>) -> Self {
        Self {
            world_environment: None,
            active: false,
            weather: WEATHER_CLEAR,
            season: 0,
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
        self.weather
    }

    #[func]
    fn season_kind(&self) -> i64 {
        self.season
    }
}

impl MornleaEnvironmentFeature {
    pub(crate) fn bind_environment(&mut self) -> Result<(), &'static str> {
        if self.world_environment.is_none() {
            return Err("the WorldEnvironment node is missing");
        }
        Ok(())
    }

    pub(crate) fn activate(&mut self) -> Result<(), &'static str> {
        if self.world_environment.is_none() {
            return Err("environment activation before bind");
        }
        self.active = true;
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.clear();
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.world_environment = None;
        self.clear();
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active {
            return;
        }
        if !frame_admitted(frame) {
            self.clear();
            return;
        }
        for family in frame.families() {
            if let FamilyRecords::WorldUi(records) = family.records() {
                for record in records.iter().rev() {
                    if let WorldUiView::Environment(state) = record.view() {
                        self.weather = weather_code(state.weather());
                        self.season = season_code(state.season());
                        return;
                    }
                }
            }
        }
    }

    fn clear(&mut self) {
        self.weather = WEATHER_CLEAR;
        self.season = 0;
    }
}
