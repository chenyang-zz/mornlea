use crate::feature_negotiation::{RUST_PRODUCER_FAMILIES, RUST_PRODUCER_NAME};

use super::catalog::{
    FeatureManifest, HOST_PROTOCOL_MAJOR, HOST_PROTOCOL_MINOR, RUST_STEP_MESH_BUDGET,
    next_mesh_budget, parse_player_uuid_hex, parse_registry_descriptors, parse_tcp_address,
    plan_from_manifests, validate_family_descriptors,
};

fn manifest(
    id: &str,
    deps: &[&str],
    families: &[&str],
    required: bool,
    enabled: bool,
) -> FeatureManifest {
    FeatureManifest {
        feature_id: id.to_string(),
        host_protocol_major: HOST_PROTOCOL_MAJOR,
        host_protocol_minor: HOST_PROTOCOL_MINOR,
        entry_scene_path: format!("res://features/{id}/feature_root.tscn"),
        dependencies: deps.iter().map(|s| (*s).to_string()).collect(),
        required_bridge_families: families.iter().map(|s| (*s).to_string()).collect(),
        required,
        enabled,
        budget_class: "standard".to_string(),
        reset_policy: "reset".to_string(),
    }
}

fn default_table() -> super::catalog::FamilyTable {
    let tokens: Vec<String> = RUST_PRODUCER_FAMILIES
        .iter()
        .map(|d| {
            format!(
                "{}@{}.{}:{}:{}:{}",
                d.logical_name, d.major, d.minor, d.numeric_id, d.record_limit, d.record_bytes
            )
        })
        .collect();
    let declared = parse_registry_descriptors(RUST_PRODUCER_NAME, &tokens).unwrap();
    validate_family_descriptors(&RUST_PRODUCER_FAMILIES, &declared).unwrap()
}

#[test]
fn catalog_plan_orders_desktop_features_deterministically() {
    let table = default_table();
    let manifests = vec![
        manifest(
            "platform.desktop.lifecycle",
            &[],
            &["lifecycle@1.0"],
            false,
            true,
        ),
        manifest("platform.desktop.input", &[], &["input@1.0"], true, true),
        manifest(
            "platform.desktop.audio",
            &["platform.desktop.lifecycle"],
            &["audio-cues@1.0"],
            false,
            true,
        ),
        manifest("session", &[], &["session@1.0"], true, true),
        manifest(
            "player_view",
            &["session"],
            &["session@1.0", "player-view@1.0"],
            true,
            true,
        ),
        manifest(
            "world",
            &["session"],
            &["session@1.0", "terrain@1.0", "world-ui@1.0"],
            true,
            true,
        ),
        manifest(
            "actors",
            &["session"],
            &["session@1.0", "actors@1.0"],
            false,
            true,
        ),
        manifest(
            "chat",
            &["session"],
            &["session@1.0", "world-ui@1.0", "input@1.0"],
            false,
            true,
        ),
        manifest(
            "containers",
            &["session"],
            &["session@1.0", "inventory-ui@1.0", "input@1.0"],
            false,
            true,
        ),
        manifest(
            "menus",
            &["session"],
            &["session@1.0", "world-ui@1.0", "player-view@1.0"],
            false,
            true,
        ),
        manifest(
            "ui",
            &["session"],
            &[
                "session@1.0",
                "inventory-ui@1.0",
                "world-ui@1.0",
                "input@1.0",
            ],
            false,
            true,
        ),
    ];
    let (plan, _) = plan_from_manifests(manifests, Vec::new(), Some(&table));
    assert!(plan.ok, "unexpected errors: {:?}", plan.errors);
    assert_eq!(
        plan.order,
        vec![
            "session",
            "actors",
            "chat",
            "containers",
            "menus",
            "platform.desktop.lifecycle",
            "platform.desktop.audio",
            "platform.desktop.input",
            "player_view",
            "ui",
            "world",
        ]
    );
    assert!(plan.disabled.is_empty());
    assert!(plan.to_json().contains("\"ok\":true"));
}

#[test]
fn catalog_plan_isolates_optional_failures_and_rejects_required_failures_or_cycles() {
    let table = default_table();
    let optional_chain = vec![
        manifest("session", &[], &["session@1.0"], true, true),
        manifest("opt_base", &["session"], &["missing@1.0"], false, true),
        manifest("opt_child", &["opt_base"], &["session@1.0"], false, true),
    ];
    let (plan, _) = plan_from_manifests(optional_chain, Vec::new(), Some(&table));
    assert!(plan.ok);
    assert_eq!(plan.order, vec!["session"]);
    assert_eq!(plan.disabled, vec!["opt_base", "opt_child"]);

    let required_missing = vec![manifest(
        "world",
        &["session"],
        &["terrain@1.0"],
        true,
        true,
    )];
    let (plan, _) = plan_from_manifests(required_missing, Vec::new(), Some(&table));
    assert!(!plan.ok);
    assert!(
        plan.errors
            .iter()
            .any(|e| e.contains("missing or disabled dependency session"))
    );

    let cycle = vec![
        manifest("alpha", &["beta"], &["session@1.0"], true, true),
        manifest("beta", &["alpha"], &["session@1.0"], true, true),
    ];
    let (plan, _) = plan_from_manifests(cycle, Vec::new(), Some(&table));
    assert!(!plan.ok);
    assert!(plan.errors.iter().any(|e| e.contains("dependency cycle")));
}

#[test]
fn adaptive_mesh_budget_scales_within_bounds_only_when_terrain_work_runs() {
    assert_eq!(next_mesh_budget(20, 12_000_000, 0, 0), 20);
    assert_eq!(next_mesh_budget(32, 10_000_000, 4, 0), 24);
    assert_eq!(next_mesh_budget(10, 10_000_000, 1, 2), 8);
    assert_eq!(next_mesh_budget(16, 4_000_000, 0, 3), 20);
    assert_eq!(next_mesh_budget(30, 4_000_000, 2, 0), RUST_STEP_MESH_BUDGET);
    assert_eq!(next_mesh_budget(20, 7_500_000, 2, 1), 20);
}

#[test]
fn endpoint_and_uuid_parsers_reject_invalid_inputs() {
    let parsed = parse_tcp_address("127.0.0.1:25565").unwrap();
    assert_eq!(parsed.to_string(), "127.0.0.1:25565");
    for bad in [
        "localhost:25565",
        "127.0.0.1:0",
        "127.0.0.1:70000",
        "127.0.0.1",
        ":25565",
    ] {
        assert!(
            parse_tcp_address(bad).is_err(),
            "expected failure for {bad}"
        );
    }

    let (bytes, hex) = parse_player_uuid_hex("00010203-0405-0607-0809-0a0b0c0d0e0f\n").unwrap();
    assert_eq!(bytes[15], 15);
    assert_eq!(hex, "000102030405060708090a0b0c0d0e0f");
    assert!(parse_player_uuid_hex("not-a-uuid").is_err());
}
