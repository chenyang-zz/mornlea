use ::client::contracts::{ClientError, ClientIdentity, Endpoint, InputReceipt, SessionEpoch};
use ::client::input::{ClientIntent, InputAction, InputBatch};
use domain::HotbarSlot;
use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::abi::boundary::{CoreOpenSpec, CoreTokenValue};
use crate::bridge::MornleaClientBridge;
use crate::terrain_bridge::RustTerrainReport;

use super::catalog::{
    PlanResult, RUST_STEP_MESH_BUDGET, json_string_array, plan_from_manifests,
    validate_family_descriptors,
};
use super::loader::{decode_activation_args, load_catalog, load_declared_descriptors};
use super::mounted::MountedFeature;
use super::ui_mode::DesktopUiMode;

pub(super) fn error_label(error: ClientError) -> &'static str {
    match error {
        ClientError::InvalidInput => "InvalidInput",
        ClientError::IncompatibleVersion => "IncompatibleVersion",
        ClientError::InvalidState => "InvalidState",
        ClientError::StaleEpoch => "StaleEpoch",
        ClientError::Capacity => "Capacity",
        ClientError::Timeout => "Timeout",
        ClientError::Disconnected => "Disconnected",
        ClientError::Io => "Io",
        ClientError::Internal => "Internal",
    }
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaFeatureHost {
    pub(super) instances: Vec<(String, MountedFeature)>,
    pub(super) bridge: Option<Gd<MornleaClientBridge>>,
    pub(super) bridge_path: String,
    pub(super) trace: Vec<String>,
    pub(super) mesh_budget: u16,
    pub(super) last_rust_failure: String,
    pub(super) rust_retiring: bool,
    pub(super) rust_token: Option<CoreTokenValue>,
    pub(super) rust_epoch: Option<SessionEpoch>,
    pub(super) admitted: bool,
    pub(super) has_terrain: bool,
    pub(super) has_far_terrain: bool,
    pub(super) has_generic_typed: bool,
    pub(super) terrain_stats: Option<RustTerrainReport>,
    pub(super) last_frame_stamp: Option<(u64, u64)>,
    pub(super) ui_mode: DesktopUiMode,
    pub(super) dev_mode: bool,
    pub(super) debug_overlay_open: bool,
    pub(super) hud_hidden: bool,
    pub(super) third_person: bool,
    pub(super) disconnected_reason: Option<String>,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaFeatureHost {
    fn init(base: Base<Node>) -> Self {
        Self {
            instances: Vec::new(),
            bridge: None,
            bridge_path: String::new(),
            trace: Vec::new(),
            mesh_budget: RUST_STEP_MESH_BUDGET,
            last_rust_failure: String::new(),
            rust_retiring: false,
            rust_token: None,
            rust_epoch: None,
            admitted: false,
            has_terrain: false,
            has_far_terrain: false,
            has_generic_typed: false,
            terrain_stats: None,
            last_frame_stamp: None,
            ui_mode: DesktopUiMode::Playing,
            dev_mode: false,
            debug_overlay_open: false,
            hud_hidden: false,
            third_person: false,
            disconnected_reason: None,
            base,
        }
    }

    fn exit_tree(&mut self) {
        self.reset_hud_view_state();
        self.deactivate();
    }

    fn process(&mut self, _delta: f64) {
        if self.bridge.is_none() {
            return;
        }
        self.dispatch_tick();
    }
}

#[godot_api]
impl MornleaFeatureHost {
    #[func]
    fn activate_rust_catalog(
        &mut self,
        catalog_path: GString,
        bridge_path: GString,
        epoch: i64,
        config: VarDictionary,
        endpoint: Variant,
        identity: Variant,
    ) -> GString {
        let path = bridge_path.to_string();
        let Some(bridge) = self.base().try_get_node_as::<MornleaClientBridge>(&path) else {
            return GString::from(
                PlanResult::failed(vec![format!("bridge node is missing at {path}")])
                    .to_json()
                    .as_str(),
            );
        };
        let (spec, initial_connect) = match decode_activation_args(&config, &endpoint, &identity) {
            Ok(parsed) => parsed,
            Err(err) => return GString::from(PlanResult::failed(vec![err]).to_json().as_str()),
        };
        let plan = self.activate_catalog_with_connection(
            &catalog_path.to_string(),
            bridge,
            epoch,
            spec,
            initial_connect,
        );
        GString::from(plan.to_json().as_str())
    }

    #[func]
    fn last_rust_failure(&self) -> GString {
        GString::from(self.last_rust_failure.as_str())
    }

    #[func]
    fn terrain_stats_json(&self) -> GString {
        let Some(ref report) = self.terrain_stats else {
            return GString::from("{}");
        };
        let text = format!(
            "{{\"deferred_pending\":{},\"live_sections\":{},\"pending_uploads\":{},\"status\":0,\"uploads_applied\":{},\"uploads_discarded\":{},\"uploads_failed\":{},\"upserts_submitted\":{}}}",
            report.ingest.deferred_pending,
            report.live_sections,
            report.pending_uploads,
            report.uploads.uploads_applied,
            report.uploads.uploads_discarded,
            report.uploads.uploads_failed,
            report.ingest.upserts_submitted,
        );
        GString::from(text.as_str())
    }

    #[func]
    fn select_hotbar(&mut self, slot: i64) -> bool {
        self.select_hotbar_typed(slot)
    }

    #[func]
    fn play_bubble_pop(&mut self, volume: f64, pitch: f64) {
        for (_, instance) in &mut self.instances {
            if let MountedFeature::DesktopAudio(audio) = instance {
                audio
                    .bind_mut()
                    .play_bubble_pop_typed(volume as f32, pitch as f32);
                break;
            }
        }
    }

    #[func]
    fn rust_session_epoch(&self) -> GString {
        match self.rust_epoch {
            Some(epoch) => GString::from(epoch.get().to_string().as_str()),
            None => GString::new(),
        }
    }

    #[func]
    fn reset_features(&mut self, epoch: i64) {
        self.reset_session(epoch);
    }

    #[func]
    fn deactivate_features(&mut self) {
        self.reset_hud_view_state();
        self.deactivate();
    }

    #[func]
    pub(crate) fn active_count(&self) -> i64 {
        self.instances.len() as i64
    }

    #[func]
    fn trace_json(&self) -> GString {
        GString::from(json_string_array(&self.trace).as_str())
    }
}

impl MornleaFeatureHost {
    pub(crate) fn activate_catalog_typed(
        &mut self,
        catalog_path: &str,
        bridge: Gd<MornleaClientBridge>,
        epoch: i64,
        spec: CoreOpenSpec,
    ) -> PlanResult {
        self.activate_catalog_with_connection(catalog_path, bridge, epoch, spec, None)
    }

    fn activate_catalog_with_connection(
        &mut self,
        catalog_path: &str,
        mut bridge: Gd<MornleaClientBridge>,
        epoch: i64,
        spec: CoreOpenSpec,
        initial_connect: Option<(Endpoint, ClientIdentity)>,
    ) -> PlanResult {
        if self.rust_retiring {
            return PlanResult::failed(vec![
                "the rust core is awaiting an explicit close retry".to_string(),
            ]);
        }
        self.deactivate();
        self.reset_hud_view_state();
        if self.rust_retiring {
            return PlanResult::failed(vec![
                "the rust core refused to close before activation".to_string(),
            ]);
        }
        self.trace.clear();
        let bridge_path = bridge.get_path().to_string();
        self.bridge_path = bridge_path;
        let token = match bridge.bind_mut().open_core_typed(&spec) {
            Ok(token) => token,
            Err(err) => {
                return PlanResult::failed(vec![format!(
                    "the rust core refused to open ({})",
                    error_label(err)
                )]);
            }
        };
        self.bridge = Some(bridge.clone());
        self.rust_token = Some(token);
        if let Some((endpoint, identity)) = initial_connect
            && let Err(failure) = self.connect_typed(endpoint, identity)
        {
            self.close_rust();
            return PlanResult::failed(vec![failure]);
        }
        let live_descriptors = match bridge.bind().family_descriptors_typed(token) {
            Ok(descriptors) => descriptors,
            Err(err) => {
                self.close_rust();
                return PlanResult::failed(vec![format!(
                    "the rust core did not answer its family table ({})",
                    error_label(err)
                )]);
            }
        };
        let Some(declared) = load_declared_descriptors() else {
            self.close_rust();
            return PlanResult::failed(vec![
                "the declared rust producer table is unavailable".to_string(),
            ]);
        };
        let table = match validate_family_descriptors(live_descriptors, &declared) {
            Ok(table) => table,
            Err(err) => {
                self.close_rust();
                return PlanResult::failed(vec![err]);
            }
        };
        let (manifests_list, catalog_errors) = load_catalog(catalog_path);
        let (plan, manifests) = plan_from_manifests(manifests_list, catalog_errors, Some(&table));
        if !plan.ok {
            self.close_rust();
            return plan;
        }
        let result = self.instantiate_features(plan, &manifests, epoch);
        if !result.ok {
            return result;
        }
        self.has_terrain = self.instances.iter().any(|(id, inst)| {
            !matches!(inst, MountedFeature::Generic(_))
                && manifests.get(id).is_some_and(|m| {
                    m.required_bridge_families
                        .iter()
                        .any(|f| f.starts_with("terrain@"))
                })
        });
        self.has_far_terrain = self
            .instances
            .iter()
            .any(|(_, inst)| matches!(inst, MountedFeature::World(_)));
        self.has_generic_typed = self
            .instances
            .iter()
            .any(|(_, inst)| inst.accepts_generic_typed_frame());
        self.last_rust_failure.clear();
        self.disconnected_reason = None;
        result
    }

    pub(crate) fn connect_typed(
        &mut self,
        endpoint: Endpoint,
        identity: ClientIdentity,
    ) -> Result<(), String> {
        let (Some(bridge), Some(token)) = (self.bridge.as_mut(), self.rust_token) else {
            return Err("the Rust host is not ready".to_string());
        };
        if self.rust_retiring {
            return Err("the Rust host is not ready".to_string());
        }
        if self.rust_epoch.is_some() {
            return Err("a connection request is already active".to_string());
        }
        let epoch = bridge
            .bind_mut()
            .connect_core_typed(token, endpoint, identity)
            .map_err(|err| {
                format!(
                    "the rust core refused the connection ({})",
                    error_label(err)
                )
            })?;
        self.rust_epoch = Some(epoch);
        self.mesh_budget = RUST_STEP_MESH_BUDGET;
        self.last_rust_failure.clear();
        self.admitted = false;
        self.terrain_stats = None;
        self.last_frame_stamp = None;
        self.ui_mode = DesktopUiMode::Playing;
        self.debug_overlay_open = false;
        self.reset_hud_view_state();
        self.disconnected_reason = None;
        if epoch.get() > 1 {
            let epoch_i64 = epoch.get() as i64;
            for (_, instance) in &mut self.instances {
                instance.reset(epoch_i64);
            }
        }
        Ok(())
    }

    pub(crate) fn select_hotbar_typed(&mut self, slot: i64) -> bool {
        if !(0..=8).contains(&slot) {
            return false;
        }
        let Ok(hotbar_slot) = HotbarSlot::new(slot as u8) else {
            return false;
        };
        self.submit_actions_typed(vec![InputAction {
            intent: ClientIntent::SelectHotbar(hotbar_slot),
            container: None,
            crafting: None,
        }])
    }

    pub(crate) fn submit_actions_typed(&mut self, actions: Vec<InputAction>) -> bool {
        let (Some(bridge), Some(token), Some(epoch)) =
            (self.bridge.as_mut(), self.rust_token, self.rust_epoch)
        else {
            return false;
        };
        if self.rust_retiring || self.last_frame_stamp.is_none() || actions.is_empty() {
            return false;
        }
        let Ok(batch) = InputBatch::try_new(epoch, actions) else {
            return false;
        };
        matches!(
            bridge.bind_mut().submit_input_typed(token, batch),
            Ok(InputReceipt::Queued { .. })
        )
    }

    pub(crate) fn is_admitted(&self) -> bool {
        self.admitted
    }

    pub(crate) fn ui_mode(&self) -> &DesktopUiMode {
        &self.ui_mode
    }

    pub(crate) fn set_ui_mode(&mut self, mode: DesktopUiMode) {
        self.ui_mode = mode;
    }

    pub(crate) fn set_dev_mode(&mut self, enabled: bool) {
        self.dev_mode = enabled;
        if !enabled {
            self.debug_overlay_open = false;
        }
    }

    pub(crate) fn dev_mode(&self) -> bool {
        self.dev_mode
    }

    pub(crate) fn debug_overlay_open(&self) -> bool {
        self.dev_mode && self.debug_overlay_open
    }

    pub(crate) fn toggle_debug_overlay(&mut self) -> bool {
        if !self.dev_mode {
            return false;
        }
        self.debug_overlay_open = !self.debug_overlay_open;
        self.debug_overlay_open
    }

    pub(crate) fn terrain_stats(&self) -> Option<&RustTerrainReport> {
        self.terrain_stats.as_ref()
    }

    pub(crate) fn session_handles(
        &self,
    ) -> Option<(Gd<MornleaClientBridge>, CoreTokenValue, SessionEpoch)> {
        if self.rust_retiring {
            return None;
        }
        Some((self.bridge.clone()?, self.rust_token?, self.rust_epoch?))
    }

    pub(crate) fn request_disconnect(&mut self) {
        self.ui_mode = DesktopUiMode::Playing;
        self.debug_overlay_open = false;
        self.reset_hud_view_state();
        if self.rust_retiring {
            return;
        }
        if let (Some(bridge), Some(token)) = (self.bridge.as_mut(), self.rust_token)
            && let Err(err) = bridge.bind_mut().disconnect_core_typed(token)
        {
            self.last_rust_failure = format!("disconnect:{}", error_label(err));
            return;
        }
        self.rust_epoch = None;
        self.mesh_budget = RUST_STEP_MESH_BUDGET;
        self.last_rust_failure.clear();
        self.admitted = false;
        self.terrain_stats = None;
        self.last_frame_stamp = None;
        for (_, instance) in &mut self.instances {
            instance.reset(0);
        }
        self.disconnected_reason = Some("Disconnected.".to_string());
    }

    pub(crate) fn take_disconnect_notice(&mut self) -> Option<String> {
        self.disconnected_reason.take()
    }

    pub(crate) fn reset_session(&mut self, epoch: i64) {
        let (Some(bridge), Some(token), Some(session_epoch)) =
            (self.bridge.as_mut(), self.rust_token, self.rust_epoch)
        else {
            return;
        };
        if self.rust_retiring {
            return;
        }
        let Ok(fresh) = bridge.bind_mut().reset_typed(token, session_epoch) else {
            return;
        };
        self.rust_epoch = Some(fresh);
        self.mesh_budget = RUST_STEP_MESH_BUDGET;
        self.last_rust_failure.clear();
        self.admitted = false;
        self.terrain_stats = None;
        self.last_frame_stamp = None;
        self.ui_mode = DesktopUiMode::Playing;
        self.reset_hud_view_state();
        for (feature_id, instance) in &mut self.instances {
            self.trace.push(format!("reset:{feature_id}:{epoch}"));
            instance.reset(epoch);
        }
    }
}
