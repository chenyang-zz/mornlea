use std::collections::BTreeMap;

use godot::classes::{Resource, ResourceLoader};
use godot::prelude::*;

use super::catalog::{
    DescriptorTuple, FeatureManifest, HOST_PROTOCOL_MAJOR, HOST_PROTOCOL_MINOR, RUST_REGISTRY_PATH,
    parse_registry_descriptors,
};

fn meta_i64(resource: &Gd<Resource>, name: &str, default: i64) -> i64 {
    if !resource.has_meta(name) {
        return default;
    }
    resource.get_meta(name).try_to::<i64>().unwrap_or(default)
}

fn meta_bool(resource: &Gd<Resource>, name: &str, default: bool) -> bool {
    if !resource.has_meta(name) {
        return default;
    }
    resource.get_meta(name).try_to::<bool>().unwrap_or(default)
}

fn meta_string(resource: &Gd<Resource>, name: &str, default: &str) -> String {
    if !resource.has_meta(name) {
        return default.to_string();
    }
    resource
        .get_meta(name)
        .try_to::<GString>()
        .map(|s| s.to_string())
        .unwrap_or_else(|_| default.to_string())
}

fn meta_strings(resource: &Gd<Resource>, name: &str) -> Vec<String> {
    if !resource.has_meta(name) {
        return Vec::new();
    }
    let value = resource.get_meta(name);
    if let Ok(packed) = value.try_to::<PackedStringArray>() {
        return packed.as_slice().iter().map(|s| s.to_string()).collect();
    }
    if let Ok(single) = value.try_to::<GString>() {
        return vec![single.to_string()];
    }
    Vec::new()
}

pub(crate) fn load_catalog(catalog_path: &str) -> (Vec<FeatureManifest>, Vec<String>) {
    let mut errors = Vec::new();
    let mut loader = ResourceLoader::singleton();
    let Some(catalog) = loader.load(catalog_path) else {
        return (
            Vec::new(),
            vec![format!("feature catalog is missing: {catalog_path}")],
        );
    };
    let major = meta_i64(&catalog, "host_protocol_major", 0);
    let minor = meta_i64(&catalog, "host_protocol_minor", 0);
    if major != HOST_PROTOCOL_MAJOR || minor > HOST_PROTOCOL_MINOR {
        errors.push(format!(
            "feature catalog has incompatible host protocol {major}.{minor}"
        ));
    }
    let manifest_paths = meta_strings(&catalog, "manifest_paths");
    if manifest_paths.is_empty() {
        errors.push("feature catalog has no manifest paths".to_string());
    }
    let mut manifests = Vec::with_capacity(manifest_paths.len());
    for manifest_path in manifest_paths {
        let Some(resource) = loader.load(&manifest_path) else {
            errors.push(format!("feature manifest is missing: {manifest_path}"));
            continue;
        };
        manifests.push(FeatureManifest {
            feature_id: meta_string(&resource, "feature_id", ""),
            host_protocol_major: meta_i64(&resource, "host_protocol_major", 0),
            host_protocol_minor: meta_i64(&resource, "host_protocol_minor", 0),
            entry_scene_path: meta_string(&resource, "entry_scene_path", ""),
            dependencies: meta_strings(&resource, "dependencies"),
            required_bridge_families: meta_strings(&resource, "required_bridge_families"),
            required: meta_bool(&resource, "required", true),
            enabled: meta_bool(&resource, "enabled", true),
            budget_class: meta_string(&resource, "budget_class", "standard"),
            reset_policy: meta_string(&resource, "reset_policy", "reset"),
        });
    }
    (manifests, errors)
}

pub(crate) fn load_declared_descriptors() -> Option<BTreeMap<String, DescriptorTuple>> {
    let registry = ResourceLoader::singleton().load(RUST_REGISTRY_PATH)?;
    let producer = meta_string(&registry, "rust_producer", "");
    let tokens = meta_strings(&registry, "rust_producer_families");
    parse_registry_descriptors(&producer, &tokens)
}

pub(crate) fn decode_activation_args(
    config: &VarDictionary,
    endpoint: &Variant,
    identity: &Variant,
) -> Result<
    (
        crate::abi::boundary::CoreOpenSpec,
        Option<(
            ::client::contracts::Endpoint,
            ::client::contracts::ClientIdentity,
        )>,
    ),
    String,
> {
    use crate::abi::boundary::{decode_endpoint, decode_identity, decode_open_core};
    use crate::bridge::boundary::boundary_from_variant;

    let spec = boundary_from_variant(&config.to_variant())
        .and_then(|v| decode_open_core(&v))
        .map_err(|_| "the rust configuration argument is invalid".to_string())?;
    if endpoint.is_nil() && identity.is_nil() {
        return Ok((spec, None));
    }
    let ep = boundary_from_variant(endpoint)
        .and_then(|v| decode_endpoint(&v))
        .map_err(|_| "invalid connection arguments".to_string())?;
    let id = boundary_from_variant(identity)
        .and_then(|v| decode_identity(&v))
        .map_err(|_| "invalid connection arguments".to_string())?;
    Ok((spec, Some((ep, id))))
}
