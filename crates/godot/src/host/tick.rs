use std::time::Instant;

use ::client::contracts::{ClientWorkBudget, CloseReason, SessionEpoch};
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::features::entities::MornleaEntityPresentation;
use crate::features::frame_admitted;
use crate::hud::model::Indicator;
use crate::hud::settings::{self as hud_settings, HudSettings};

use super::catalog::{RUST_STEP_MESSAGE_BUDGET, next_mesh_budget};
use super::feature_host::{MornleaFeatureHost, error_label};
use super::ui_mode::DesktopUiMode;

fn terminal_disconnect_reason(reason: &CloseReason) -> String {
    match reason {
        CloseReason::LocalClose => "Disconnected.".to_string(),
        CloseReason::Timeout => "Connection timed out.".to_string(),
        CloseReason::Capacity | CloseReason::Internal => "Connection closed.".to_string(),
        CloseReason::RemoteDisconnect(text) => {
            let trimmed = text.as_str().trim();
            if trimmed.is_empty() {
                "Connection closed.".to_string()
            } else {
                trimmed.to_string()
            }
        }
        CloseReason::LoginRejected(text) => {
            let trimmed = text.as_str().trim();
            if trimmed.is_empty() {
                "Login rejected.".to_string()
            } else {
                trimmed.to_string()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct HostHudSignals {
    pub blocks_hotbar: bool,
    pub third_person: bool,
    pub hide_hud: bool,
    pub living_target: bool,
    pub settings: HudSettings,
}

impl MornleaFeatureHost {
    pub(crate) fn hud_hidden(&self) -> bool {
        self.hud_hidden
    }

    pub(crate) fn toggle_hud_hidden(&mut self) -> bool {
        self.hud_hidden = !self.hud_hidden;
        self.hud_hidden
    }

    pub(crate) fn hud_settings(&self) -> HudSettings {
        hud_settings::current()
    }

    pub(crate) fn cycle_hud_scale(&mut self) -> HudSettings {
        hud_settings::cycle_gui_scale()
    }

    pub(crate) fn cycle_attack_indicator(&mut self) -> HudSettings {
        hud_settings::cycle_indicator()
    }

    pub(crate) fn has_milkable_cow_along_ray(
        &self,
        look: domain::LookAngles,
        block_hit: Option<domain::BlockPos>,
    ) -> bool {
        let mut eye = None;
        let mut entities = None;
        for (_, instance) in &self.instances {
            match instance {
                super::mounted::MountedFeature::PlayerView(pv) => {
                    eye = pv.bind().live_melee_ray().map(|(pos, _, _)| pos);
                }
                super::mounted::MountedFeature::Actors(actors) => {
                    entities =
                        actors.try_get_node_as::<MornleaEntityPresentation>("EntityPresentation");
                }
                _ => {}
            }
        }
        let (Some(eye), Some(entities)) = (eye, entities) else {
            return false;
        };
        let dir = crate::features::camera::perspective::look_forward(look.yaw(), look.pitch());
        let mut max_dist = ::client::presentation::FiniteRay::MAX_REACH;
        if let Some(pos) = block_hit {
            max_dist = crate::hud::attack::clamp_melee_reach_for_block(eye, dir, pos, max_dist);
        }
        entities
            .bind()
            .has_milkable_cow_along_ray(eye, dir, max_dist)
    }

    pub(crate) fn live_hud_signals(&self, check_living_target: bool) -> HostHudSignals {
        let settings = hud_settings::current();
        let blocks_hotbar = self.ui_mode.blocks_hud_hotbar();
        let hide_hud = self.hud_hidden;
        let query_target = check_living_target
            && !hide_hud
            && !blocks_hotbar
            && settings.indicator == Indicator::Crosshair;
        let mut third_person = false;
        let mut melee_ray = None;
        let mut entities = None;
        for (_, instance) in &self.instances {
            match instance {
                super::mounted::MountedFeature::PlayerView(pv) => {
                    let guard = pv.bind();
                    third_person = guard.is_third_person();
                    if query_target && !third_person {
                        melee_ray = guard.live_melee_ray();
                    }
                }
                super::mounted::MountedFeature::Actors(actors) if query_target => {
                    entities =
                        actors.try_get_node_as::<MornleaEntityPresentation>("EntityPresentation");
                }
                _ => {}
            }
        }
        let living_target = if query_target && !third_person {
            match (melee_ray, entities) {
                (Some((eye, dir, max_dist)), Some(entities)) => entities
                    .bind()
                    .has_living_target_along_ray(eye, dir, max_dist),
                _ => false,
            }
        } else {
            false
        };
        HostHudSignals {
            blocks_hotbar,
            third_person,
            hide_hud,
            living_target,
            settings,
        }
    }

    pub(super) fn dispatch_tick(&mut self, delta: f64) {
        let (Some(mut bridge), Some(token), Some(epoch)) =
            (self.bridge.clone(), self.rust_token, self.rust_epoch)
        else {
            return;
        };
        if self.rust_retiring {
            return;
        }
        let mut input_failure = String::new();
        if self.admitted {
            let ui_blocked = self.ui_mode.blocks_world_input();
            for (_, instance) in &mut self.instances {
                if let Some(batch) = instance.sample_input(delta, token, epoch, ui_blocked)
                    && let Err(err) = bridge.bind_mut().submit_input_typed(token, batch)
                {
                    input_failure = format!("submit_typed_input:{}", error_label(err));
                    break;
                }
            }
        }
        let mesh_budget = self.mesh_budget;
        let Ok(work) = ClientWorkBudget::try_new(RUST_STEP_MESSAGE_BUDGET, mesh_budget)
            .map(|w| w.with_far_terrain(self.has_generic_typed || self.has_far_terrain))
        else {
            self.last_rust_failure = "step:InvalidInput".to_string();
            return;
        };
        let started = Instant::now();
        let report = match bridge.bind_mut().step_typed(token, epoch, work) {
            Ok(report) => report,
            Err(err) => {
                self.last_rust_failure = format!("step:{}", error_label(err));
                return;
            }
        };
        if report.processed_meshes() > mesh_budget {
            self.last_rust_failure = "step:InvalidInput".to_string();
            return;
        }
        if mesh_budget > 0 {
            self.mesh_budget = next_mesh_budget(
                mesh_budget,
                started.elapsed().as_nanos(),
                report.processed_meshes(),
                report.pending_preparation(),
            );
        }
        self.deliver_frame(&mut bridge, token, epoch, &input_failure);
        if let Some(reason) = report.terminal() {
            self.rust_epoch = None;
            self.last_frame_stamp = None;
            self.admitted = false;
            self.terrain_stats = None;
            self.ui_mode = DesktopUiMode::Playing;
            self.debug_overlay_open = false;
            self.hud_hidden = false;
            for (_, instance) in &mut self.instances {
                if let super::mounted::MountedFeature::DesktopInput(input) = instance {
                    input.bind_mut().leave_scene_on_disconnect();
                }
            }
            self.disconnected_reason = Some(terminal_disconnect_reason(reason));
        }
    }

    fn deliver_frame(
        &mut self,
        bridge: &mut Gd<MornleaClientBridge>,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        input_failure: &str,
    ) {
        let frame = match bridge.bind_mut().pull_frame_typed(token, epoch) {
            Ok(frame) => frame,
            Err(err) => {
                self.last_rust_failure = format!("pull_typed_frame:{}", error_label(err));
                return;
            }
        };
        let stamp = (frame.confirmed_revision().get(), frame.frame_index());
        if let Some((prev_rev, prev_idx)) = self.last_frame_stamp
            && (stamp.0 < prev_rev || stamp.1 < prev_idx)
        {
            self.last_rust_failure = "pull_typed_frame:InvalidInput".to_string();
            return;
        }
        if self.has_terrain {
            match bridge.bind_mut().present_terrain_typed(token, epoch) {
                Ok(report) if report.uploads.uploads_failed == 0 => {
                    self.terrain_stats = Some(report);
                }
                _ => {
                    self.last_rust_failure = "present_terrain:InvalidState".to_string();
                    return;
                }
            }
        }
        let generic_frame = if self.has_generic_typed {
            match bridge.bind_mut().pull_typed_frame_variant(token, epoch) {
                Ok(dict) => Some(dict),
                Err(err) => {
                    self.last_rust_failure = format!("pull_typed_frame:{}", error_label(err));
                    return;
                }
            }
        } else {
            None
        };
        self.admitted = frame_admitted(&frame);
        self.last_frame_stamp = Some(stamp);
        let mut apply_failure = String::new();
        for (_, instance) in &mut self.instances {
            if let Some(ref dict) = generic_frame {
                instance.apply_generic_typed_frame(dict);
            }
            if let Err(err) = instance.apply_frame(&frame, token, epoch)
                && apply_failure.is_empty()
            {
                apply_failure = format!("apply_rust_frame:{err}");
            }
        }
        self.last_rust_failure = if !apply_failure.is_empty() {
            apply_failure
        } else {
            input_failure.to_string()
        };
    }
}

#[cfg(test)]
mod tests {
    use ::client::contracts::CloseReason;
    use ::client::presentation::{BoundedText, TextKind};

    use super::terminal_disconnect_reason;

    fn control_text(text: &str) -> BoundedText {
        BoundedText::try_new(text.to_string(), TextKind::Control).unwrap()
    }

    #[test]
    fn terminal_disconnect_reason_maps_all_close_reasons_concisely() {
        let cases = [
            (CloseReason::LocalClose, "Disconnected."),
            (CloseReason::Timeout, "Connection timed out."),
            (CloseReason::Capacity, "Connection closed."),
            (CloseReason::Internal, "Connection closed."),
            (
                CloseReason::RemoteDisconnect(control_text("")),
                "Connection closed.",
            ),
            (
                CloseReason::RemoteDisconnect(control_text("Server shutting down")),
                "Server shutting down",
            ),
            (
                CloseReason::LoginRejected(control_text("")),
                "Login rejected.",
            ),
            (
                CloseReason::LoginRejected(control_text("World full")),
                "World full",
            ),
        ];
        for (reason, expected) in cases {
            assert_eq!(terminal_disconnect_reason(&reason), expected);
        }
    }
}
