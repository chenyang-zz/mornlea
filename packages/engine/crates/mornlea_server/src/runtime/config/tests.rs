use super::*;
use crate::runtime::source_check::production_source;
use std::path::PathBuf;

/// Every Go-pinned server default; cite source file:line in the assert label.
#[test]
fn defaults_pin_every_go_server_field() {
    let cfg = RuntimeConfig::defaults();
    let t = cfg.rule_tunables();
    let p = t.physics();

    // version — packages/shared/config/config.go:33 CurrentVersion
    assert_eq!(cfg.version(), 1, "config.go:33 CurrentVersion");
    // fluidEnabled — packages/shared/config/config.go:236 Defaults
    assert!(
        cfg.fluid_enabled(),
        "config.go:236 FluidEnabled default true"
    );

    // physics.FixedDeltaSeconds — packages/shared/physics/types.go:15
    assert_eq!(p.fixed_delta_seconds, 0.05, "physics/types.go:15");
    // physics defaults — packages/shared/physics/types.go:48-74 + tunables.go:43
    assert_eq!(t.eye_height(), 1.62, "physics/types.go:48 defaultEyeHeight");
    assert_eq!(p.step_height, 0.6, "physics/types.go:49");
    assert_eq!(p.walk_speed, 4.3, "physics/types.go:50");
    assert_eq!(p.ground_acceleration, 40.0, "physics/types.go:51");
    assert_eq!(p.ground_deceleration, 50.0, "physics/types.go:52");
    assert_eq!(p.air_acceleration, 8.0, "physics/types.go:53");
    assert_eq!(p.jump_speed, 8.4, "physics/types.go:54");
    assert_eq!(p.gravity, 32.0, "physics/types.go:55");
    assert_eq!(p.terminal_fall_speed, 78.4, "physics/types.go:56");
    assert_eq!(p.fluid_gravity, 6.4, "physics/types.go:68");
    assert_eq!(p.fluid_sink_speed, 3.0, "physics/types.go:69");
    assert_eq!(p.fluid_ascend_speed, 4.0, "physics/types.go:70");
    assert_eq!(p.fluid_horizontal_drag, 0.8, "physics/types.go:71");
    assert_eq!(p.sprint_speed_multiplier, 1.3, "physics/types.go:73");
    assert_eq!(p.sneak_speed_multiplier, 0.3, "physics/types.go:74");

    // sim defaults — packages/shared/tuning/tunables.go
    assert_eq!(t.interaction_reach(), 6.0, "tuning/tunables.go:10");
    assert_eq!(t.regen_delay_ticks(), 100, "tuning/tunables.go:11");
    assert_eq!(t.regen_interval_ticks(), 40, "tuning/tunables.go:12");
    assert_eq!(t.drown_interval_ticks(), 20, "tuning/tunables.go:13");
    assert_eq!(t.drop_pickup_delay_ticks(), 10, "tuning/tunables.go:14");
    assert_eq!(
        t.player_drop_pickup_delay_ticks(),
        40,
        "tuning/tunables.go:15"
    );
    assert_eq!(t.drop_lifetime_ticks(), 6000, "tuning/tunables.go:16");
    assert_eq!(t.drop_pickup_range(), 1.25, "tuning/tunables.go:17");
    assert_eq!(cfg.spawn_radius(), 16, "tuning/tunables.go:18");
    assert_eq!(t.furnace_smelt_ticks(), 200, "core/furnace.go:8");
    assert_eq!(t.furnace_burn_ticks(), 1600, "core/furnace.go:9");
    assert_eq!(t.fluid_delay(), 5, "tuning/tunables.go:187");
    assert_eq!(
        cfg.fluid_updates_per_tick(),
        512,
        "tuning/tunables.go:189 defaultFluidUpdatesPerTick"
    );
    assert_eq!(
        cfg.fluid_rescan_cells_per_tick(),
        65_536,
        "tuning/tunables.go:197 defaultFluidRescanCellsPerTick"
    );
    assert_eq!(t.random_attempts(), 3, "tuning/tunables.go:206");
    assert_eq!(t.crop_growth_percent(), 50, "tuning/tunables.go:218");
    assert_eq!(t.starvation_interval_ticks(), 80, "tuning/tunables.go:21");
    assert_eq!(
        t.exhaustion_threshold_milli(),
        4000,
        "tuning/tunables.go:22"
    );
    assert_eq!(t.regen_hunger_threshold(), 18, "tuning/tunables.go:23");
    assert_eq!(t.eating_ticks(), 32, "tuning/tunables.go:24");
}

#[test]
fn missing_file_returns_defaults_without_creating() {
    let path = PathBuf::from("/tmp/mornlea-runtime-config-missing-does-not-exist.json");
    assert!(!path.exists());
    let cfg = RuntimeConfig::load(&path).expect("missing file is defaults");
    assert_eq!(cfg.version(), RuntimeConfig::defaults().version());
    assert!(!path.exists(), "loader must never create the config file");
}

#[test]
fn malformed_json_is_typed_error() {
    let err = RuntimeConfig::decode(b"{not json").expect_err("malformed");
    assert!(matches!(err, ConfigError::Parse(_)));
}

#[test]
fn wrong_version_is_typed_error() {
    let err = RuntimeConfig::decode(br#"{"version":99}"#).expect_err("version");
    match err {
        ConfigError::UnsupportedVersion { found } => assert_eq!(found, 99),
        other => panic!("expected UnsupportedVersion, got {other}"),
    }
}

#[test]
fn fluid_enabled_wrong_type_is_typed_error() {
    let err = RuntimeConfig::decode(br#"{"fluidEnabled":"yes"}"#).expect_err("type");
    assert!(matches!(
        err,
        ConfigError::InvalidField { ref field, .. } if field == "fluidEnabled"
    ));
}

#[test]
fn present_file_overrides_and_clamps() {
    let json = br#"{
            "version": 1,
            "fluidEnabled": false,
            "sim": {
                "fluidUpdatesPerTick": 999999,
                "fluidRescanCellsPerTick": 0,
                "interactionReach": 2.5
            },
            "physics": { "walkSpeed": 0.1 }
        }"#;
    let cfg = RuntimeConfig::decode(json).expect("valid");
    assert!(!cfg.fluid_enabled());
    // Clamp to Fields() max 65536 / min 1 (config.go:1466-1467).
    assert_eq!(cfg.fluid_updates_per_tick(), 65_536);
    assert_eq!(cfg.fluid_rescan_cells_per_tick(), 1);
    assert_eq!(cfg.rule_tunables().interaction_reach(), 2.5);
    // walkSpeed min 0.5 (config.go:1437)
    assert_eq!(cfg.rule_tunables().physics().walk_speed, 0.5);
}

#[test]
fn case_insensitive_keys_match_go() {
    let json = br#"{"Version":1,"FluidEnabled":false,"SIM":{"FluidUpdatesPerTick":64}}"#;
    let cfg = RuntimeConfig::decode(json).expect("ci keys");
    assert!(!cfg.fluid_enabled());
    assert_eq!(cfg.fluid_updates_per_tick(), 64);
}

#[test]
fn empty_object_keeps_defaults() {
    let cfg = RuntimeConfig::decode(b"{}").expect("empty");
    let d = RuntimeConfig::defaults();
    assert_eq!(cfg.fluid_updates_per_tick(), d.fluid_updates_per_tick());
    assert_eq!(cfg.fluid_enabled(), d.fluid_enabled());
}

#[test]
fn load_never_writes_existing_file() {
    let dir = std::env::temp_dir().join(format!("mornlea-runtime-config-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let original = br#"{"version":1,"fluidEnabled":false}"#;
    fs::write(&path, original).unwrap();
    let cfg = RuntimeConfig::load(&path).expect("load");
    assert!(!cfg.fluid_enabled());
    let after = fs::read(&path).unwrap();
    assert_eq!(after, original, "loader must not rewrite the file");
    let _ = fs::remove_dir_all(&dir);
}

/// Source-scan: modules that must not depend on `runtime`.
#[test]
fn dependency_direction_forbids_runtime_imports() {
    let crate_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let forbidden = ["core", "rules", "store", "transport", "agent"];
    let mut offenders = Vec::new();
    for name in forbidden {
        let mut root = crate_src.join(name);
        if !root.is_dir() {
            root = crate_src.join("../../server/src").join(name);
        }
        assert!(root.is_dir());
        for entry in walkdir(&root) {
            let text = fs::read_to_string(&entry).unwrap_or_default();
            for (idx, line) in text.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                if mentions_runtime_module(trimmed) {
                    offenders.push(format!("{}:{}: {trimmed}", entry.display(), idx + 1));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "runtime must not be imported from {:?}:\n{}",
        forbidden,
        offenders.join("\n")
    );
}

/// `\bruntime::` (any path into the module, including grouped `use
/// crate::{runtime::..}` and `super::super::runtime::..`) or a bare
/// `crate::runtime` / `server::runtime` import.
fn mentions_runtime_module(line: &str) -> bool {
    let word_path = line.match_indices("runtime::").any(|(index, _)| {
        line[..index]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
    });
    word_path || line.contains("crate::runtime") || line.contains("server::runtime")
}

#[test]
fn runtime_import_matcher_catches_grouped_and_relative_paths() {
    assert!(mentions_runtime_module(
        "use crate::{core, runtime::config};"
    ));
    assert!(mentions_runtime_module(
        "use super::super::runtime::RuntimeConfig;"
    ));
    assert!(mentions_runtime_module("use crate::runtime;"));
    assert!(mentions_runtime_module(
        "let c = runtime::RuntimeConfig::defaults();"
    ));
    assert!(!mentions_runtime_module("let tokio_runtime::x = 1;"));
    assert!(!mentions_runtime_module("fn runtime_budget() {}"));
}

#[test]
fn version_must_be_an_integer_literal() {
    for body in [
        r#"{"version":1.0}"#,
        r#"{"version":1e0}"#,
        r#"{"version":"1"}"#,
    ] {
        assert!(
            matches!(
                RuntimeConfig::decode(body.as_bytes()),
                Err(ConfigError::InvalidField { ref field, .. }) if field == "version"
            ),
            "{body}"
        );
    }
}

#[test]
fn audio_volume_rounds_the_literal_once_like_go() {
    // Go reads 1.0000001 (one float32 rounding) and refuses it as above 1.
    assert!(matches!(
        RuntimeConfig::decode(br#"{"audioVolume":1.00000005960464477539062500000000001}"#),
        Err(ConfigError::InvalidField { ref field, .. }) if field == "audioVolume"
    ));
    RuntimeConfig::decode(br#"{"audioVolume":1.000000059604644775390625}"#)
        .expect("exact midpoint ties to 1.0 in Go");
}

#[test]
fn negative_zero_integer_literal_decodes_as_zero_in_every_int_field() {
    // cameraMode: Go reads 0, a valid mode, with no warning.
    let cfg = RuntimeConfig::decode(br#"{"cameraMode":-0}"#).expect("cameraMode -0");
    assert!(cfg.warnings().is_empty());
    // version: Go reads 0 and refuses it as an unsupported version.
    assert!(matches!(
        RuntimeConfig::decode(br#"{"version":-0}"#),
        Err(ConfigError::UnsupportedVersion { found: 0 })
    ));
    // ai.taskTimeoutMinutes: Go reads 0 and refuses it by range.
    let ai = |minutes: &str| {
        format!(
            r#"{{"ai":{{"agentService":{{"endpoint":"http://127.0.0.1:8765","apiKeyEnv":"K"}},"companions":[{{"id":"3f2b8c1e-4a5d-4e6f-8a7b-9c0d1e2f3a4b","name":"Mira"}}],"taskTimeoutMinutes":{minutes}}}}}"#
        )
    };
    let err = RuntimeConfig::decode_with_env(ai("-0").as_bytes(), &|name| name == "K")
        .expect_err("taskTimeoutMinutes -0");
    assert!(
        matches!(err, ConfigError::InvalidField { ref field, ref detail }
                if field == "ai.taskTimeoutMinutes" && detail.contains("outside 1..60")),
        "{err}"
    );
    // Zeros with a fraction or exponent stay type errors, as in Go.
    for (body, field) in [
        (r#"{"cameraMode":-0.0}"#.to_owned(), "cameraMode"),
        (r#"{"cameraMode":-0e0}"#.to_owned(), "cameraMode"),
        (r#"{"version":-0e0}"#.to_owned(), "version"),
        (ai("-0.0"), "ai.taskTimeoutMinutes"),
    ] {
        let err =
            RuntimeConfig::decode_with_env(body.as_bytes(), &|name| name == "K").expect_err(&body);
        assert!(
            matches!(err, ConfigError::InvalidField { field: ref got, ref detail }
                    if got == field && detail.contains("integer literal")),
            "{body}: {err}"
        );
    }
}

#[test]
fn nulls_go_treats_as_absent_are_accepted() {
    for body in [
        "null",
        r#"{"version":null}"#,
        r#"{"fluidEnabled":null}"#,
        r#"{"physics":null,"sim":null,"render":null,"logging":null,"ai":null}"#,
        r#"{"cameraMode":null}"#,
    ] {
        let cfg = RuntimeConfig::decode(body.as_bytes()).expect(body);
        assert!(cfg.fluid_enabled(), "{body}");
        assert_eq!(cfg.version(), CURRENT_VERSION);
    }
    for body in [
        r#"{"audioVolume":null}"#,
        r#"{"windowSize":null}"#,
        r#"{"texturePackPath":null}"#,
    ] {
        assert!(RuntimeConfig::decode(body.as_bytes()).is_err(), "{body}");
    }
}

#[test]
fn null_tunable_is_zero_then_clamped_like_go() {
    let cfg = RuntimeConfig::decode(
            br#"{"physics":{"walkSpeed":null,"stepHeight":null},"sim":{"spawnRadius":null,"regenDelayTicks":null}}"#,
        )
        .expect("null tunables");
    let t = cfg.rule_tunables();
    assert_eq!(t.physics().walk_speed, 0.5);
    assert_eq!(t.physics().step_height, 0.0);
    assert_eq!(cfg.spawn_radius(), 1);
    assert_eq!(t.regen_delay_ticks(), 0);
}

#[test]
fn sim_bounds_match_go_fields() {
    let cfg = RuntimeConfig::decode(
            br#"{"sim":{"spawnRadius":0,"fluidRescanCellsPerTick":2000000,"fluidUpdatesPerTick":70000}}"#,
        )
        .expect("clamped");
    assert_eq!(cfg.spawn_radius(), 1);
    assert_eq!(cfg.fluid_rescan_cells_per_tick(), 1_048_576);
    assert_eq!(cfg.fluid_updates_per_tick(), 65_536);
}

#[test]
fn sim_and_physics_type_errors_are_rejected() {
    for body in [
        r#"{"sim":{"spawnRadius":"8"}}"#,
        r#"{"sim":{"eatingTicks":true}}"#,
        r#"{"sim":{"fluidUpdatesPerTick":[1]}}"#,
        r#"{"sim":[]}"#,
        r#"{"physics":{"walkSpeed":{}}}"#,
        r#"{"physics":"fast"}"#,
    ] {
        assert!(
            matches!(
                RuntimeConfig::decode(body.as_bytes()),
                Err(ConfigError::InvalidField { .. })
            ),
            "{body}"
        );
    }
}

#[test]
fn exact_key_wins_over_case_variants() {
    let cfg = RuntimeConfig::decode(br#"{"Version":2,"version":1}"#).expect("exact wins");
    assert_eq!(cfg.version(), 1);
    assert!(RuntimeConfig::decode(br#"{"version":2,"Version":1}"#).is_err());
    assert!(RuntimeConfig::decode(br#"{"sim":{"SpawnRadius":8,"spawnRadius":"x"}}"#).is_err());
    let cfg = RuntimeConfig::decode(br#"{"sim":{"SpawnRadius":"x","spawnRadius":8}}"#)
        .expect("exact wins");
    assert_eq!(cfg.spawn_radius(), 8);
}

#[test]
fn case_only_duplicates_without_exact_key_are_ambiguous() {
    // Go picks one of these at random, so it accepts or rejects this file
    // nondeterministically; Rust always refuses.
    let err = RuntimeConfig::decode(br#"{"sim":{"SpawnRadius":8,"SPAWNRADIUS":"x"}}"#)
        .expect_err("ambiguous");
    match err {
        ConfigError::AmbiguousKey { field, keys } => {
            assert_eq!(field, "sim.spawnRadius");
            assert_eq!(keys.len(), 2);
        }
        other => panic!("expected AmbiguousKey, got {other}"),
    }
    assert!(matches!(
        RuntimeConfig::decode(br#"{"FluidEnabled":true,"FLUIDENABLED":false}"#),
        Err(ConfigError::AmbiguousKey { .. })
    ));
}

#[test]
fn logging_is_parsed_and_kept() {
    let cfg = RuntimeConfig::decode(
            br#"{"logging":{"default":" Debug ","modules":{"net":"warning","sim":"loud"},"Modules":{"store":"error"}}}"#,
        )
        .expect("logging");
    let logging = cfg.logging();
    assert_eq!(logging.default, LogLevel::Debug);
    assert_eq!(logging.default.slog_value(), -4);
    // Repeated `modules` objects merge, as Go decoding into one map does.
    assert_eq!(logging.modules.get("net"), Some(&LogLevel::Warn));
    assert_eq!(logging.modules.get("store"), Some(&LogLevel::Error));
    assert!(!logging.modules.contains_key("sim"));
    assert!(cfg.warnings().contains(&ConfigWarning::UnknownLogLevel {
        field: "logging.modules.sim".into(),
        value: "loud".into(),
    }));
    let reset = RuntimeConfig::decode(br#"{"logging":{"modules":{"net":"warn"},"modules":null}}"#)
        .expect("null resets");
    assert!(reset.logging().modules.is_empty());
    assert!(RuntimeConfig::decode(br#"{"logging":{"default":5,"default":"info"}}"#).is_err());
    assert_eq!(
        RuntimeConfig::defaults().logging(),
        &LoggingConfig::default()
    );
}

#[test]
fn client_only_scalars_follow_go_rules() {
    let ok = |body: &str| RuntimeConfig::decode(body.as_bytes()).is_ok();
    assert!(ok(r#"{"audioVolume":1.00000001}"#));
    assert!(!ok(r#"{"audioVolume":1.0000001}"#));
    assert!(!ok(r#"{"audioVolume":"0.5"}"#));
    assert!(ok(r#"{"windowSize":"960x540"}"#));
    assert!(!ok(r#"{"windowSize":"800x600"}"#));
    assert!(ok(&format!(
        r#"{{"texturePackPath":"{}"}}"#,
        "p".repeat(1024)
    )));
    assert!(!ok(&format!(
        r#"{{"texturePackPath":"{}"}}"#,
        "p".repeat(1025)
    )));
    assert!(!ok(r#"{"texturePackPath":"a\nb"}"#));
    assert!(ok(r#"{"cameraMode":7}"#));
    assert!(!ok(r#"{"cameraMode":1.0}"#));
    assert!(!ok(r#"{"cameraMode":"1"}"#));
    assert!(ok(r#"{"render":{"lodEnabled":"yes","lodStep":3}}"#));
    assert!(!ok(r#"{"render":{"lodStep":"4"}}"#));
    assert!(!ok(r#"{"render":{"fovDegrees":true}}"#));
}

#[test]
fn warnings_mirror_go_slog_findings() {
    let cfg = RuntimeConfig::decode(
        br#"{"future":1,"cameraMode":9,
                "physics":{"walkSpeed":99,"futureKnob":1},
                "render":{"lodEnabled":"yes","lodStep":3},
                "ai":{"model":"m","futureKnob":1}}"#,
    )
    .expect("warnings only");
    let warnings = cfg.warnings();
    let has = |want: ConfigWarning| warnings.contains(&want);
    assert!(has(ConfigWarning::UnknownField {
        field: "future".into()
    }));
    assert!(has(ConfigWarning::UnknownField {
        field: "physics.futureKnob".into()
    }));
    assert!(has(ConfigWarning::UnknownField {
        field: "ai.futureKnob".into()
    }));
    assert!(has(ConfigWarning::Clamped {
        field: "physics.walkSpeed".into(),
        value: 99.0,
        clamped: 20.0
    }));
    assert!(has(ConfigWarning::InvalidTypeIgnored {
        field: "render.lodEnabled".into(),
        want: "bool"
    }));
    assert!(has(ConfigWarning::Defaulted {
        field: "render.lodStep".into(),
        value: "3".into()
    }));
    assert!(has(ConfigWarning::Defaulted {
        field: "cameraMode".into(),
        value: "9".into()
    }));
    assert!(has(ConfigWarning::RetiredFieldIgnored {
        field: "ai.model".into()
    }));
    assert!(RuntimeConfig::decode(b"{}").unwrap().warnings().is_empty());
}

#[test]
fn ai_is_judged_only_with_companions() {
    const COMPANION: &str = r#"[{"id":"3f2b8c1e-4a5d-4e6f-8a7b-9c0d1e2f3a4b","name":"Mira"}]"#;
    let with_env = |body: &str, set: bool| {
        RuntimeConfig::decode_with_env(body.as_bytes(), &|name| set && name == "K").is_ok()
    };
    let ai = |service: &str, extra: &str| {
        format!(r#"{{"ai":{{"agentService":{service},"companions":{COMPANION}{extra}}}}}"#)
    };
    let service = r#"{"endpoint":"http://127.0.0.1:8765","apiKeyEnv":"K"}"#;
    assert!(with_env(&ai(service, ""), true));
    assert!(
        !with_env(&ai(service, ""), false),
        "named env var must be non-empty"
    );
    assert!(!with_env(&ai(service, r#","taskTimeoutMinutes":0"#), true));
    assert!(with_env(&ai(service, r#","taskTimeoutMinutes":60"#), true));
    assert!(
        !with_env(&ai(service, r#","endpoint":"x""#), true),
        "retired key"
    );
    assert!(!with_env(
        &ai(r#"{"endpoint":"http://10.0.0.1:1","apiKeyEnv":"K"}"#, ""),
        true
    ));
    assert!(with_env(
        r#"{"ai":{"companions":[],"agentService":7}}"#,
        false
    ));
    assert!(!with_env(
        r#"{"ai":{"companions":[],"COMPANIONS":[]}}"#,
        false
    ));
}

/// `TickBudget` construction is visibility-gated (`pub(crate)` / test-support).
/// Text guards pin trait/derive/field paths; constructor call sites are
/// scanned by `tick_budget_constructors_stay_on_tick_startup_path`.
/// `try_new` / `full` stay `pub(crate)` unless `test-support` is on.
#[test]
fn tick_budget_constructors_are_pub_crate_without_test_support() {
    let contracts =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/core/contracts.rs"))
            .unwrap();
    let tokens = code_tokens(&contracts);
    assert!(
        tokens.contains(r#"#[cfg(not(feature = "test-support"))] pub(crate) fn try_new("#),
        "try_new must be pub(crate) without test-support"
    );
    assert!(
        tokens.contains(r#"#[cfg(not(feature = "test-support"))] pub(crate) fn full()"#),
        "full must be pub(crate) without test-support"
    );
    assert!(
        tokens.contains(r#"#[cfg(feature = "test-support")] pub fn try_new("#),
        "try_new must be pub under test-support"
    );
    assert!(
        tokens.contains(r#"#[cfg(feature = "test-support")] pub fn full()"#),
        "full must be pub under test-support"
    );
}

#[test]
fn tick_budget_forbids_trait_impl_and_public_fields() {
    let name = ["Tick", "Budget"].concat();
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let trait_impl = format!("for {name}");
    for entry in walkdir(&src) {
        let code = code_tokens(&fs::read_to_string(&entry).unwrap());
        assert!(
            !code.contains(&trait_impl),
            "{} gives the fluid tick budget a trait impl",
            entry.display()
        );
    }
    let contracts = fs::read_to_string(src.join("core/contracts.rs")).unwrap();
    let declaration = format!("pub struct {name} {{");
    let lines: Vec<&str> = contracts.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == declaration)
        .expect("the budget declaration");
    let derive = lines[at - 1].trim();
    assert!(derive.starts_with("#[derive("), "{derive}");
    for forbidden in ["Default", "Deserialize"] {
        assert!(!derive.contains(forbidden), "{derive}");
    }
    for field in lines[at + 1..].iter().take_while(|line| line.trim() != "}") {
        assert!(!field.trim_start().starts_with("pub"), "{field}");
    }
}

/// Owen: production code outside `TickStartup` (tick_loop.rs) must not
/// call `TickBudget::try_new` / `TickBudget::full`. Allowlisted:
/// tick_loop (TickStartup), core/state harness helpers, core/step
/// FinalReducer/revalidation. Serve must construct only via TickStartup.
#[test]
fn tick_budget_constructors_stay_on_tick_startup_path() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let allow = [
        "core/contracts.rs", // definitions
        "runtime/tick_loop.rs",
        "core/state.rs", // advance_tick_full / advance_tick_commands
        "core/step.rs",  // FinalReducer + revalidation
    ];
    let mut offenders = Vec::new();
    for entry in walkdir(&src) {
        let rel = entry
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel.contains("tests") || rel.ends_with("_tests.rs") {
            continue;
        }
        // Skip cfg(test) modules roughly by filename conventions already.
        if allow.iter().any(|a| rel.ends_with(a)) {
            continue;
        }
        let text = fs::read_to_string(&entry).unwrap();
        let production = production_source(&text);
        if production.contains("TickBudget::try_new") || production.contains("TickBudget::full") {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "TickBudget::try_new/full outside TickStartup path: {offenders:?}"
    );
}

/// Owen: production code must not call `advance_tick_full` (serve uses
/// `ServerTick::step`). The helper may remain for out-of-crate harnesses.
#[test]
fn production_code_does_not_call_advance_tick_full() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    for entry in walkdir(&src) {
        let rel = entry
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel.ends_with("core/state.rs") {
            continue; // definition
        }
        if rel.contains("tests") || rel.ends_with("_tests.rs") {
            continue;
        }
        let text = fs::read_to_string(&entry).unwrap();
        let production = production_source(&text);
        if production.contains("advance_tick_full") {
            offenders.push(rel);
        }
    }
    // Also scan the binary.
    let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/bin/mornlea-server.rs");
    let bin_text = fs::read_to_string(&bin).unwrap();
    if production_source(&bin_text).contains("advance_tick_full") {
        offenders.push("bin/mornlea-server.rs".into());
    }
    assert!(
        offenders.is_empty(),
        "production advance_tick_full calls: {offenders:?}"
    );
}

/// Owen: no Cargo.toml outside `server` enables `test-support`
/// (Godot facade, cmd, and every other workspace crate stay clean).
#[test]
fn test_support_feature_stays_inside_server_cargo_toml() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // packages/engine/crates/server -> packages/
    let packages = manifest_dir
        .ancestors()
        .nth(3)
        .expect("packages/")
        .to_path_buf();
    assert!(packages.ends_with("packages"), "{packages:?}");
    let server_cargo = manifest_dir.join("Cargo.toml");
    let mut offenders = Vec::new();
    let mut stack = vec![packages];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml") {
                continue;
            }
            if path == server_cargo {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            if text.contains("test-support") {
                offenders.push(path);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "Cargo.toml outside server must not enable test-support: {offenders:?}"
    );
}

#[test]
fn production_source_keeps_code_after_early_cfg_test_module() {
    let sample = r#"
fn production_one() {}
#[cfg(test)]
mod early_tests {
    fn hidden() { advance_tick_full(); }
}
fn production_two() { TickBudget::full(); }
#[cfg(test)]
mod late_tests {
    fn also_hidden() {}
}
"#;
    let prod = production_source(sample);
    assert!(prod.contains("production_one"), "{prod}");
    assert!(prod.contains("production_two"), "{prod}");
    assert!(prod.contains("TickBudget::full"), "{prod}");
    assert!(!prod.contains("advance_tick_full"), "{prod}");
    assert!(!prod.contains("early_tests"), "{prod}");
    assert!(!prod.contains("late_tests"), "{prod}");
}

/// Source text without line comments, whitespace collapsed to single
/// spaces and none around `::`, so a line break or spacing cannot hide
/// a path from the guards above.
fn code_tokens(text: &str) -> String {
    let code = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join(" ");
    code.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" ::", "::")
        .replace(":: ", "::")
}

fn walkdir(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    if root.ends_with("src") {
        stack.push(root.join("../../server/src"));
    }
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    out
}
