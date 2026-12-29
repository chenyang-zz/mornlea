use client::SessionPhase;
use client::contracts::CloseReason;
use client::presentation::frame::{FamilyRecords, PresentationFrame};
use godot::classes::{Control, IControl, Label};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use super::frame_admitted;

pub(crate) fn session_display(
    phase: &SessionPhase,
    terminal: Option<&CloseReason>,
) -> (&'static str, String) {
    if let Some(reason) = terminal {
        let error = match reason {
            CloseReason::LocalClose => String::new(),
            CloseReason::Timeout => "Timeout".to_string(),
            CloseReason::Capacity => "Capacity".to_string(),
            CloseReason::Internal => "Internal".to_string(),
            CloseReason::RemoteDisconnect(text) | CloseReason::LoginRejected(text) => {
                text.as_str().to_string()
            }
        };
        return ("Disconnected", error);
    }
    let label = match phase {
        SessionPhase::Disconnected | SessionPhase::Closing => "Disconnected",
        SessionPhase::Connecting => "Connecting",
        SessionPhase::Handshaking => "Logging in",
        SessionPhase::Admitted => "Play",
    };
    (label, String::new())
}

#[derive(GodotClass)]
#[class(base=Control)]
pub(crate) struct MornleaSessionFeature {
    bridge: Option<Gd<MornleaClientBridge>>,
    epoch: i64,
    phase_text: String,
    error_text: String,
    phase_visible: Option<bool>,
    labels_synced: bool,
    phase_label: Option<Gd<Label>>,
    error_label: Option<Gd<Label>>,
    #[base]
    base: Base<Control>,
}

#[godot_api]
impl IControl for MornleaSessionFeature {
    fn init(base: Base<Control>) -> Self {
        Self {
            bridge: None,
            epoch: 0,
            phase_text: "Not ready".to_string(),
            error_text: String::new(),
            phase_visible: None,
            labels_synced: false,
            phase_label: None,
            error_label: None,
            base,
        }
    }

    fn ready(&mut self) {
        self.phase_label = self.base().try_get_node_as::<Label>("PhaseLabel");
        self.error_label = self.base().try_get_node_as::<Label>("ErrorLabel");
        self.set_display("Not ready", "");
    }
}

#[godot_api]
impl MornleaSessionFeature {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "session" {
            GString::new()
        } else {
            GString::from("unexpected session feature ID")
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
        self.bind_bridge(bridge);
        GString::new()
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        match self.activate(epoch) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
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
    fn phase_text(&self) -> GString {
        GString::from(self.phase_text.as_str())
    }

    #[func]
    fn error_text(&self) -> GString {
        GString::from(self.error_text.as_str())
    }
}

impl MornleaSessionFeature {
    pub(crate) fn bind_bridge(&mut self, bridge: Gd<MornleaClientBridge>) {
        self.bridge = Some(bridge);
    }

    pub(crate) fn activate(&mut self, epoch: i64) -> Result<(), &'static str> {
        if self.bridge.is_none() {
            return Err("activation before bind");
        }
        self.epoch = epoch;
        self.reset_display();
        Ok(())
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.reset_display();
    }

    pub(crate) fn deactivate(&mut self) {
        self.reset_display();
        self.bridge = None;
        self.epoch = 0;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        let Some(record) = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::Session(items) => items.first(),
                _ => None,
            })
        else {
            return Ok(());
        };
        let (phase, error) = session_display(record.phase(), record.terminal());
        self.set_phase_visible(!frame_admitted(frame));
        self.set_display(phase, &error);
        Ok(())
    }

    fn reset_display(&mut self) {
        self.set_phase_visible(true);
        self.set_display("Not ready", "");
    }

    fn set_phase_visible(&mut self, visible: bool) {
        if self.phase_visible == Some(visible) {
            return;
        }
        self.phase_visible = Some(visible);
        if let Some(label) = self.phase_label.as_mut() {
            label.set_visible(visible);
        }
    }

    fn set_display(&mut self, phase: &str, error: &str) {
        let phase_changed = !self.labels_synced || self.phase_text != phase;
        let error_changed = !self.labels_synced || self.error_text != error;
        if phase_changed {
            self.phase_text.clear();
            self.phase_text.push_str(phase);
            if let Some(label) = self.phase_label.as_mut() {
                label.set_text(phase);
            }
        }
        if error_changed {
            self.error_text.clear();
            self.error_text.push_str(error);
            if let Some(label) = self.error_label.as_mut() {
                label.set_text(error);
            }
        }
        if self.phase_label.is_some() || self.error_label.is_some() {
            self.labels_synced = true;
        }
    }
}
