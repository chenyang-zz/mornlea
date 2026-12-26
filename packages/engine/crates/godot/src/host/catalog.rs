use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};

use crate::feature_negotiation::{ProducerFamilyDescriptor, RUST_PRODUCER_NAME};

pub(crate) const HOST_PROTOCOL_MAJOR: i64 = 1;
pub(crate) const HOST_PROTOCOL_MINOR: i64 = 0;
pub(crate) const RUST_REGISTRY_PATH: &str = "res://catalog/capability_registry.tres";
pub(crate) const RUST_STEP_MESSAGE_BUDGET: u16 = 64;
pub(crate) const RUST_STEP_MESH_BUDGET: u16 = 32;

const BUDGET_CLASSES: &[&str] = &["bootstrap", "light", "standard", "heavy"];
const RESET_POLICIES: &[&str] = &["reset", "recreate"];

pub(crate) type DescriptorTuple = (u16, u16, u16, u64, u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FeatureManifest {
    pub feature_id: String,
    pub host_protocol_major: i64,
    pub host_protocol_minor: i64,
    pub entry_scene_path: String,
    pub dependencies: Vec<String>,
    pub required_bridge_families: Vec<String>,
    pub required: bool,
    pub enabled: bool,
    pub budget_class: String,
    pub reset_policy: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FamilyTable {
    pub versions: BTreeMap<String, (u16, u16)>,
    pub descriptors: BTreeMap<String, DescriptorTuple>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanResult {
    pub ok: bool,
    pub errors: Vec<String>,
    pub disabled: Vec<String>,
    pub order: Vec<String>,
    pub disabled_reasons: BTreeMap<String, String>,
}

impl PlanResult {
    pub(crate) fn failed(errors: Vec<String>) -> Self {
        Self {
            ok: false,
            errors,
            disabled: Vec::new(),
            order: Vec::new(),
            disabled_reasons: BTreeMap::new(),
        }
    }

    pub(crate) fn to_json(&self) -> String {
        let disabled = json_string_array(&self.disabled);
        let reasons = json_string_object(&self.disabled_reasons);
        let errors = json_string_array(&self.errors);
        let order = json_string_array(&self.order);
        format!(
            "{{\"disabled\":{disabled},\"disabled_reasons\":{reasons},\"errors\":{errors},\"ok\":{},\"order\":{order}}}",
            self.ok
        )
    }
}

pub(crate) fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn json_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&json_escape(item));
    }
    out.push(']');
    out
}

fn json_string_object(map: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in map.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&json_escape(key));
        out.push(':');
        out.push_str(&json_escape(value));
    }
    out.push('}');
    out
}

pub(crate) fn parse_version(value: &str) -> Option<(u16, u16)> {
    let (major, minor) = value.split_once('.')?;
    if major.is_empty()
        || minor.is_empty()
        || !major.bytes().all(|b| b.is_ascii_digit())
        || !minor.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

pub(crate) fn parse_u64_decimal(value: &str) -> Option<u64> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if value.len() > 1 && value.starts_with('0') {
        return None;
    }
    value.parse().ok()
}

pub(crate) fn parse_registry_descriptors(
    producer: &str,
    tokens: &[String],
) -> Option<BTreeMap<String, DescriptorTuple>> {
    if producer != RUST_PRODUCER_NAME || tokens.is_empty() {
        return None;
    }
    let mut descriptors = BTreeMap::new();
    for token in tokens {
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 4 {
            return None;
        }
        let (name, version_text) = parts[0].rsplit_once('@')?;
        let (major, minor) = parse_version(version_text)?;
        let numeric_id = u16::try_from(parse_u64_decimal(parts[1])?).ok()?;
        let record_limit = parse_u64_decimal(parts[2])?;
        let record_bytes = parse_u64_decimal(parts[3])?;
        if name.is_empty() || numeric_id == 0 || descriptors.contains_key(name) {
            return None;
        }
        descriptors.insert(
            name.to_string(),
            (numeric_id, major, minor, record_limit, record_bytes),
        );
    }
    Some(descriptors)
}

pub(crate) fn validate_family_descriptors(
    live: &[ProducerFamilyDescriptor],
    declared: &BTreeMap<String, DescriptorTuple>,
) -> Result<FamilyTable, String> {
    if live.is_empty() || live.len() > declared.len() {
        return Err("the rust family table has an invalid descriptor count".to_string());
    }
    let mut versions = BTreeMap::new();
    let mut accepted = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for descriptor in live {
        let name = descriptor.logical_name;
        if name.is_empty() {
            return Err("the rust family table reported an unnamed descriptor".to_string());
        }
        if versions.contains_key(name) {
            return Err(format!("the rust family table reports family {name} twice"));
        }
        if descriptor.numeric_id == 0 {
            return Err(format!(
                "the rust family table reported invalid fields for {name}"
            ));
        }
        let identity = (
            descriptor.numeric_id,
            descriptor.major,
            descriptor.minor,
            descriptor.record_limit,
            descriptor.record_bytes,
        );
        if !ids.insert(descriptor.numeric_id) || declared.get(name) != Some(&identity) {
            return Err(format!(
                "the rust family table disagrees with the declared descriptor for {name}"
            ));
        }
        versions.insert(name.to_string(), (descriptor.major, descriptor.minor));
        accepted.insert(name.to_string(), identity);
    }
    if accepted.len() != declared.len() {
        return Err("the rust family table is missing a declared descriptor".to_string());
    }
    Ok(FamilyTable {
        versions,
        descriptors: accepted,
    })
}

fn family_incompatibility(table: Option<&FamilyTable>, spec: &str) -> Option<String> {
    let Some((name, version_text)) = spec.rsplit_once('@') else {
        return Some(format!("has invalid bridge family requirement {spec}"));
    };
    let Some((req_major, req_minor)) = parse_version(version_text) else {
        return Some(format!("has invalid bridge family requirement {spec}"));
    };
    let Some(&(actual_major, actual_minor)) = table.and_then(|t| t.versions.get(name)) else {
        return Some(format!("requires unavailable bridge family {name}"));
    };
    if actual_major != req_major || actual_minor < req_minor {
        return Some(format!("requires newer bridge family {spec}"));
    }
    None
}

fn manifest_incompatibility(
    manifest: &FeatureManifest,
    table: Option<&FamilyTable>,
) -> Option<String> {
    if !manifest.enabled {
        return Some("is explicitly disabled".to_string());
    }
    if manifest.host_protocol_major != HOST_PROTOCOL_MAJOR
        || manifest.host_protocol_minor > HOST_PROTOCOL_MINOR
    {
        return Some(format!(
            "has incompatible host protocol {}.{}",
            manifest.host_protocol_major, manifest.host_protocol_minor
        ));
    }
    if !manifest.entry_scene_path.starts_with("res://") {
        return Some("has no project-local entry scene".to_string());
    }
    if !BUDGET_CLASSES.contains(&manifest.budget_class.as_str()) {
        return Some(format!(
            "has unknown budget class {}",
            manifest.budget_class
        ));
    }
    if !RESET_POLICIES.contains(&manifest.reset_policy.as_str()) {
        return Some(format!(
            "has unknown reset policy {}",
            manifest.reset_policy
        ));
    }
    for spec in &manifest.required_bridge_families {
        if let Some(reason) = family_incompatibility(table, spec) {
            return Some(reason);
        }
    }
    None
}

fn exclude_or_fail(
    manifest: &FeatureManifest,
    reason: &str,
    errors: &mut Vec<String>,
    disabled: &mut BTreeSet<String>,
    excluded: &mut BTreeSet<String>,
) {
    if !excluded.insert(manifest.feature_id.clone()) {
        return;
    }
    if manifest.required {
        errors.push(format!("required feature {} {reason}", manifest.feature_id));
    } else {
        disabled.insert(manifest.feature_id.clone());
    }
}

fn visit_feature(
    feature_id: &str,
    manifests: &BTreeMap<String, FeatureManifest>,
    excluded: &BTreeSet<String>,
    states: &mut BTreeMap<String, u8>,
    stack: &mut Vec<String>,
    order: &mut Vec<String>,
    errors: &mut Vec<String>,
) {
    match states.get(feature_id).copied().unwrap_or(0) {
        2 => return,
        1 => {
            if let Some(start) = stack.iter().position(|id| id == feature_id) {
                let mut cycle: Vec<&str> = stack[start..].iter().map(String::as_str).collect();
                cycle.push(feature_id);
                errors.push(format!("feature dependency cycle: {}", cycle.join(" -> ")));
            }
            return;
        }
        _ => {}
    }
    states.insert(feature_id.to_string(), 1);
    stack.push(feature_id.to_string());
    let mut deps = manifests[feature_id].dependencies.clone();
    deps.sort();
    for dep in deps {
        if manifests.contains_key(&dep) && !excluded.contains(&dep) {
            visit_feature(&dep, manifests, excluded, states, stack, order, errors);
        }
    }
    stack.pop();
    states.insert(feature_id.to_string(), 2);
    if !order.iter().any(|existing| existing == feature_id) {
        order.push(feature_id.to_string());
    }
}

pub(crate) fn plan_from_manifests(
    manifests_list: Vec<FeatureManifest>,
    mut errors: Vec<String>,
    table: Option<&FamilyTable>,
) -> (PlanResult, BTreeMap<String, FeatureManifest>) {
    let mut disabled = BTreeSet::new();
    let mut excluded = BTreeSet::new();
    let mut manifests = BTreeMap::new();
    for manifest in manifests_list {
        if manifest.feature_id.is_empty() {
            errors.push("feature manifest has an empty ID".to_string());
            continue;
        }
        if manifests.contains_key(&manifest.feature_id) {
            errors.push(format!("duplicate feature ID: {}", manifest.feature_id));
            continue;
        }
        if let Some(reason) = manifest_incompatibility(&manifest, table) {
            exclude_or_fail(
                &manifest,
                &reason,
                &mut errors,
                &mut disabled,
                &mut excluded,
            );
        }
        manifests.insert(manifest.feature_id.clone(), manifest);
    }
    let mut changed = true;
    while changed {
        changed = false;
        let ids: Vec<String> = manifests.keys().cloned().collect();
        for feature_id in ids {
            if excluded.contains(&feature_id) {
                continue;
            }
            let manifest = &manifests[&feature_id];
            let unique: BTreeSet<&str> = manifest.dependencies.iter().map(String::as_str).collect();
            if unique.len() != manifest.dependencies.len() {
                exclude_or_fail(
                    manifest,
                    "has a duplicate dependency",
                    &mut errors,
                    &mut disabled,
                    &mut excluded,
                );
                changed = true;
                continue;
            }
            if let Some(dep) = manifest
                .dependencies
                .iter()
                .find(|d| !manifests.contains_key(*d) || excluded.contains(*d))
                .cloned()
            {
                exclude_or_fail(
                    manifest,
                    &format!("has missing or disabled dependency {dep}"),
                    &mut errors,
                    &mut disabled,
                    &mut excluded,
                );
                changed = true;
            }
        }
    }
    let mut states = BTreeMap::new();
    let mut stack = Vec::new();
    let mut order = Vec::new();
    for feature_id in manifests.keys() {
        if !excluded.contains(feature_id) {
            visit_feature(
                feature_id,
                &manifests,
                &excluded,
                &mut states,
                &mut stack,
                &mut order,
                &mut errors,
            );
        }
    }
    let result = PlanResult {
        ok: errors.is_empty(),
        errors,
        disabled: disabled.into_iter().collect(),
        order,
        disabled_reasons: BTreeMap::new(),
    };
    (result, manifests)
}

pub(crate) fn next_mesh_budget(
    limit: u16,
    elapsed_ns: u128,
    processed: u16,
    pending: usize,
) -> u16 {
    if processed == 0 && pending == 0 {
        return limit;
    }
    if elapsed_ns > 9_000_000 {
        return (limit * 3 / 4).max(8);
    }
    if elapsed_ns < 6_000_000 {
        return (limit + 4).min(RUST_STEP_MESH_BUDGET);
    }
    limit
}

pub(crate) fn parse_tcp_address(address: &str) -> Result<SocketAddr, &'static str> {
    let (host, port_text) = address
        .rsplit_once(':')
        .ok_or("expected a numeric server address and port")?;
    if host.is_empty()
        || port_text.is_empty()
        || port_text.len() > 5
        || !port_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("expected a numeric server address and port");
    }
    let port: u16 = port_text
        .parse()
        .map_err(|_| "expected a numeric server address and port")?;
    if port == 0 {
        return Err("expected a numeric server address and port");
    }
    let host_clean = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    let ip: IpAddr = host_clean
        .parse()
        .map_err(|_| "expected a numeric server address and port")?;
    Ok(SocketAddr::new(ip, port))
}

pub(crate) fn parse_player_uuid_hex(text: &str) -> Result<([u8; 16], String), &'static str> {
    let stripped: String = text.trim().chars().filter(|&c| c != '-').collect();
    if stripped.len() != 32 || !stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("cannot load the local player identity");
    }
    let mut bytes = [0u8; 16];
    for (index, slot) in bytes.iter_mut().enumerate() {
        let pair = &stripped[index * 2..index * 2 + 2];
        *slot =
            u8::from_str_radix(pair, 16).map_err(|_| "cannot load the local player identity")?;
    }
    Ok((bytes, stripped.to_ascii_lowercase()))
}
