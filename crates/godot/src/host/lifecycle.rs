use std::collections::{BTreeMap, BTreeSet};

use godot::classes::{PackedScene, ResourceLoader};
use godot::prelude::*;

use super::catalog::{FeatureManifest, PlanResult};
use super::feature_host::MornleaFeatureHost;
use super::mounted::MountedFeature;

impl MornleaFeatureHost {
    pub(crate) fn deactivate(&mut self) {
        while let Some((feature_id, instance)) = self.instances.pop() {
            self.trace.push(format!("deactivate:{feature_id}"));
            instance.deactivate_and_free();
        }
        self.reset_hud_view_state();
        self.close_rust();
    }

    pub(super) fn instantiate_features(
        &mut self,
        plan: PlanResult,
        manifests: &BTreeMap<String, FeatureManifest>,
        epoch: i64,
    ) -> PlanResult {
        let mut disabled: BTreeSet<String> = plan.disabled.iter().cloned().collect();
        let mut reasons = BTreeMap::new();
        for feature_id in &plan.order {
            let manifest = &manifests[feature_id];
            if let Some(dep) = manifest
                .dependencies
                .iter()
                .find(|dep| !self.instances.iter().any(|(id, _)| id == *dep))
            {
                let message = format!(
                    "feature {feature_id} cannot activate after dependency {dep} was disabled"
                );
                if manifest.required {
                    self.deactivate();
                    return PlanResult {
                        ok: false,
                        errors: vec![message],
                        disabled: disabled.into_iter().collect(),
                        order: plan.order,
                        disabled_reasons: BTreeMap::new(),
                    };
                }
                reasons.insert(feature_id.clone(), message);
                disabled.insert(feature_id.clone());
                continue;
            }
            let instantiated = ResourceLoader::singleton()
                .load(&manifest.entry_scene_path)
                .and_then(|res| res.try_cast::<PackedScene>().ok())
                .and_then(|scene| scene.instantiate());
            let mut mounted = match instantiated {
                Some(node) => {
                    self.trace.push(format!("instantiate:{feature_id}"));
                    self.base_mut().add_child(&node);
                    MountedFeature::from_node(node)
                }
                None => {
                    let failure = "entry scene could not be instantiated";
                    if manifest.required {
                        self.deactivate();
                        return PlanResult {
                            ok: false,
                            errors: vec![format!("feature {feature_id} {failure}")],
                            disabled: disabled.into_iter().collect(),
                            order: plan.order,
                            disabled_reasons: BTreeMap::new(),
                        };
                    }
                    reasons.insert(
                        feature_id.clone(),
                        format!("feature {feature_id} {failure}"),
                    );
                    disabled.insert(feature_id.clone());
                    continue;
                }
            };
            let lifecycle_result = self.run_feature_lifecycle(&mut mounted, manifest, epoch);
            if let Err(failure) = lifecycle_result {
                mounted.free_without_deactivate();
                if manifest.required {
                    self.deactivate();
                    return PlanResult {
                        ok: false,
                        errors: vec![format!("feature {feature_id} {failure}")],
                        disabled: disabled.into_iter().collect(),
                        order: plan.order,
                        disabled_reasons: BTreeMap::new(),
                    };
                }
                reasons.insert(
                    feature_id.clone(),
                    format!("feature {feature_id} {failure}"),
                );
                disabled.insert(feature_id.clone());
                continue;
            }
            self.instances.push((feature_id.clone(), mounted));
        }
        PlanResult {
            ok: true,
            errors: Vec::new(),
            disabled: disabled.into_iter().collect(),
            order: plan.order,
            disabled_reasons: reasons,
        }
    }

    fn run_feature_lifecycle(
        &mut self,
        mounted: &mut MountedFeature,
        manifest: &FeatureManifest,
        epoch: i64,
    ) -> Result<(), String> {
        self.trace.push(format!("validate:{}", manifest.feature_id));
        mounted.validate(&manifest.feature_id)?;
        self.trace.push(format!("bind:{}", manifest.feature_id));
        let Some(mut bridge) = self.bridge.clone() else {
            return Err("bind failed: bridge is missing".to_string());
        };
        mounted.bind(&mut bridge, &self.bridge_path)?;
        self.trace
            .push(format!("activate:{}:{epoch}", manifest.feature_id));
        mounted.activate(epoch)
    }

    pub(super) fn close_rust(&mut self) -> bool {
        self.admitted = false;
        self.terrain_stats = None;
        self.last_frame_stamp = None;
        if let Some(token) = self.rust_token {
            self.rust_retiring = true;
            let closed = self
                .bridge
                .as_mut()
                .is_some_and(|bridge| bridge.bind_mut().close_typed(token).is_ok());
            if !closed {
                return false;
            }
        }
        self.rust_token = None;
        self.rust_epoch = None;
        self.rust_retiring = false;
        self.has_terrain = false;
        self.has_far_terrain = false;
        self.has_generic_typed = false;
        self.ui_mode = super::ui_mode::DesktopUiMode::Playing;
        self.bridge = None;
        self.bridge_path.clear();
        true
    }
}
