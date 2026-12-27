use std::time::Instant;

use ::client::contracts::{ClientWorkBudget, SessionEpoch};
use godot::prelude::*;

use crate::abi::boundary::CoreTokenValue;
use crate::bridge::MornleaClientBridge;
use crate::features::frame_admitted;

use super::catalog::{RUST_STEP_MESSAGE_BUDGET, next_mesh_budget};
use super::feature_host::{MornleaFeatureHost, error_label};

impl MornleaFeatureHost {
    pub(super) fn dispatch_tick(&mut self) {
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
                if let Some(batch) = instance.sample_input(token, epoch, ui_blocked)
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
        if report.terminal().is_some() {
            self.rust_epoch = None;
            self.last_frame_stamp = None;
            self.admitted = false;
            self.terrain_stats = None;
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
