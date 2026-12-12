use super::*;

/// Go `os.Getenv(name) != ""`. Names Go could never find (`=` or NUL) count
/// as unset.
pub(super) fn env_var_is_set(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['=', '\0'])
        && std::env::var_os(name).is_some_and(|value| !value.is_empty())
}
pub(super) fn default_physics_parts() -> PhysicsParts {
    PhysicsParts {
        fixed_delta_seconds: 0.05,
        eye_height: domain::mining::DEFAULT_EYE_HEIGHT,
        step_height: 0.6,
        walk_speed: 4.3,
        ground_acceleration: 40.0,
        ground_deceleration: 50.0,
        air_acceleration: 8.0,
        jump_speed: 8.4,
        gravity: 32.0,
        terminal_fall_speed: 78.4,
        fluid_gravity: 6.4,
        fluid_sink_speed: 3.0,
        fluid_ascend_speed: 4.0,
        fluid_horizontal_drag: 0.8,
        sprint_speed_multiplier: 1.3,
        sneak_speed_multiplier: 0.3,
    }
}
pub(super) fn default_sim_parts() -> SimParts {
    SimParts {
        interaction_reach: 6.0,
        regen_delay_ticks: 100,
        regen_interval_ticks: 40,
        drown_damage_interval_ticks: 20,
        drop_pickup_delay_ticks: 10,
        player_drop_pickup_delay_ticks: 40,
        drop_lifetime_ticks: 6000,
        drop_pickup_range: 1.25,
        spawn_radius: 16,
        furnace_smelt_ticks: 200,
        furnace_burn_ticks: 1600,
        fluid_flow_delay_ticks: 5,
        fluid_updates_per_tick: 512,
        fluid_rescan_cells_per_tick: 65_536,
        random_ticks_per_section: 3,
        crop_growth_chance_percent: 50,
        starvation_damage_interval_ticks: 80,
        exhaustion_threshold_milli: 4000,
        regen_hunger_threshold: 18,
        eating_ticks: 32,
    }
}
/// Physics keys from Go `config.Fields()` (config.go:1435+).
pub(super) const PHYSICS_FIELDS: [&str; 15] = [
    "eyeHeight",
    "stepHeight",
    "walkSpeed",
    "groundAcceleration",
    "groundDeceleration",
    "airAcceleration",
    "jumpSpeed",
    "gravity",
    "terminalFallSpeed",
    "fluidGravity",
    "fluidSinkSpeed",
    "fluidAscendSpeed",
    "fluidHorizontalDrag",
    "sprintSpeedMultiplier",
    "sneakSpeedMultiplier",
];
/// Sim keys from Go `config.Fields()` (config.go:1454+).
pub(super) const SIM_FIELDS: [&str; 20] = [
    "interactionReach",
    "regenDelayTicks",
    "regenIntervalTicks",
    "drownDamageIntervalTicks",
    "dropPickupDelayTicks",
    "playerDropPickupDelayTicks",
    "dropLifetimeTicks",
    "dropPickupRange",
    "spawnRadius",
    "furnaceSmeltTicks",
    "furnaceBurnTicks",
    "fluidFlowDelayTicks",
    "fluidUpdatesPerTick",
    "fluidRescanCellsPerTick",
    "randomTicksPerSection",
    "cropGrowthChancePercent",
    "starvationDamageIntervalTicks",
    "exhaustionThresholdMilli",
    "regenHungerThreshold",
    "eatingTicks",
];
/// Go `applyGroups` for one numeric field: decode as `float64` (null is 0),
/// clamp to the `Fields()` range with a warning, and hand back the clamped
/// value for the caller's narrowing cast (Go `setFloat` truncates the same
/// way). `None` means the key is absent and the default stays.
pub(super) fn group_number(
    fields: &JsonObject,
    group: &str,
    name: &str,
    min: f64,
    max: f64,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<Option<f64>, ConfigError> {
    let Some(raw) = lookup(fields, name, group)? else {
        return Ok(None);
    };
    let path = format!("{group}.{name}");
    let value = go_f64(raw, &path)?;
    Ok(Some(warn_clamp(warnings, path, value, min, max)))
}
macro_rules! set_group_fields {
    ($fields:expr, $group:literal, $warnings:expr, $parts:expr,
     $( $name:literal => $slot:ident : $ty:ty , $min:expr , $max:expr ; )*) => {
        $(
            if let Some(value) = group_number($fields, $group, $name, $min, $max, $warnings)? {
                $parts.$slot = value as $ty;
            }
        )*
    };
}
pub(super) fn apply_physics(
    parts: &mut PhysicsParts,
    fields: &JsonObject,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<(), ConfigError> {
    // Ranges from config.Fields() physics group (config.go:1435+).
    set_group_fields!(fields, "physics", warnings, parts,
        "eyeHeight" => eye_height: f32, 1.0, 2.2;
        "stepHeight" => step_height: f32, 0.0, 1.5;
        "walkSpeed" => walk_speed: f32, 0.5, 20.0;
        "groundAcceleration" => ground_acceleration: f32, 1.0, 200.0;
        "groundDeceleration" => ground_deceleration: f32, 1.0, 200.0;
        "airAcceleration" => air_acceleration: f32, 1.0, 100.0;
        "jumpSpeed" => jump_speed: f32, 1.0, 30.0;
        "gravity" => gravity: f32, 1.0, 100.0;
        "terminalFallSpeed" => terminal_fall_speed: f32, 1.0, 200.0;
        "fluidGravity" => fluid_gravity: f32, 0.0, 100.0;
        "fluidSinkSpeed" => fluid_sink_speed: f32, 0.0, 200.0;
        "fluidAscendSpeed" => fluid_ascend_speed: f32, 0.0, 30.0;
        "fluidHorizontalDrag" => fluid_horizontal_drag: f32, 0.0, 1.0;
        "sprintSpeedMultiplier" => sprint_speed_multiplier: f32, 1.0, 3.0;
        "sneakSpeedMultiplier" => sneak_speed_multiplier: f32, 0.05, 1.0;
    );
    Ok(())
}
pub(super) fn apply_sim(
    parts: &mut SimParts,
    fields: &JsonObject,
    warnings: &mut Vec<ConfigWarning>,
) -> Result<(), ConfigError> {
    // Ranges from config.Fields() sim group (config.go:1454+).
    set_group_fields!(fields, "sim", warnings, parts,
        "interactionReach" => interaction_reach: f32, 1.0, 32.0;
        "regenDelayTicks" => regen_delay_ticks: u32, 0.0, 2000.0;
        "regenIntervalTicks" => regen_interval_ticks: u32, 1.0, 600.0;
        "drownDamageIntervalTicks" => drown_damage_interval_ticks: u32, 1.0, 600.0;
        "dropPickupDelayTicks" => drop_pickup_delay_ticks: u8, 0.0, 255.0;
        "playerDropPickupDelayTicks" => player_drop_pickup_delay_ticks: u8, 0.0, 255.0;
        "dropLifetimeTicks" => drop_lifetime_ticks: u32, 1.0, 120_000.0;
        "dropPickupRange" => drop_pickup_range: f32, 0.1, 16.0;
        "spawnRadius" => spawn_radius: i32, 1.0, 64.0;
        "furnaceSmeltTicks" => furnace_smelt_ticks: u8, 1.0, 200.0;
        "furnaceBurnTicks" => furnace_burn_ticks: u16, 1.0, 1600.0;
        "fluidFlowDelayTicks" => fluid_flow_delay_ticks: u32, 0.0, 2000.0;
        "fluidUpdatesPerTick" => fluid_updates_per_tick: u32, 1.0, 65_536.0;
        "fluidRescanCellsPerTick" => fluid_rescan_cells_per_tick: u32, 1.0, 1_048_576.0;
        "randomTicksPerSection" => random_ticks_per_section: u8, 0.0, 64.0;
        "cropGrowthChancePercent" => crop_growth_chance_percent: u8, 0.0, 100.0;
        "starvationDamageIntervalTicks" => starvation_damage_interval_ticks: u32, 1.0, 2000.0;
        "exhaustionThresholdMilli" => exhaustion_threshold_milli: u16, 1000.0, 20_000.0;
        "regenHungerThreshold" => regen_hunger_threshold: u8, 0.0, 20.0;
        "eatingTicks" => eating_ticks: u16, 1.0, 200.0;
    );
    Ok(())
}
pub(crate) fn invalid(field: impl Into<String>, detail: impl Into<String>) -> ConfigError {
    ConfigError::InvalidField {
        field: field.into(),
        detail: detail.into(),
    }
}
/// Go `lookupCaseInsensitive` over a Go map: the exact key wins (last
/// duplicate); otherwise one case-insensitive match. Several case-only
/// matches are refused because Go's map iteration would pick one at random.
pub(crate) fn lookup<'a>(
    obj: &'a JsonObject,
    key: &str,
    parent: &str,
) -> Result<Option<&'a JsonValue>, ConfigError> {
    if let Some(value) = obj.get_exact(key) {
        return Ok(Some(value));
    }
    let mut matches = obj
        .map_entries()
        .filter(|(candidate, _)| go_equal_fold(candidate, key));
    let Some((first_key, first)) = matches.next() else {
        return Ok(None);
    };
    let rest: Vec<String> = matches.map(|(candidate, _)| candidate.to_owned()).collect();
    if rest.is_empty() {
        return Ok(Some(first));
    }
    let mut keys = vec![first_key.to_owned()];
    keys.extend(rest);
    Err(ConfigError::AmbiguousKey {
        field: if parent.is_empty() {
            key.to_owned()
        } else {
            format!("{parent}.{key}")
        },
        keys,
    })
}
/// A `physics`/`sim`/`render` group: object, or `null` treated as present
/// but empty (Go unmarshals it into a nil map).
pub(super) fn group<'a>(
    obj: &'a JsonObject,
    name: &str,
) -> Result<Option<&'a JsonObject>, ConfigError> {
    static EMPTY: std::sync::OnceLock<JsonObject> = std::sync::OnceLock::new();
    match lookup(obj, name, "")? {
        None => Ok(None),
        Some(JsonValue::Null) => Ok(Some(EMPTY.get_or_init(JsonObject::default))),
        Some(JsonValue::Object(fields)) => Ok(Some(fields)),
        Some(other) => Err(invalid(
            name,
            format!("must be an object, got {}", other.kind()),
        )),
    }
}
/// Go `json.Unmarshal` into `int`: integer literal within `int64`; `null`
/// leaves the target unchanged (`None`).
pub(crate) fn go_int(raw: &JsonValue, field: &str) -> Result<Option<i64>, ConfigError> {
    match raw {
        JsonValue::Null => Ok(None),
        JsonValue::Number(number) => number
            .as_go_int()
            .map(Some)
            .ok_or_else(|| invalid(field, "must be an integer literal within int64")),
        other => Err(invalid(
            field,
            format!("must be an integer, got {}", other.kind()),
        )),
    }
}
/// Go `json.Unmarshal` into `bool`; `null` leaves the target unchanged.
pub(super) fn go_bool(raw: &JsonValue, field: &str) -> Result<Option<bool>, ConfigError> {
    match raw {
        JsonValue::Null => Ok(None),
        JsonValue::Bool(value) => Ok(Some(*value)),
        other => Err(invalid(
            field,
            format!("must be a boolean, got {}", other.kind()),
        )),
    }
}
/// Go `json.Unmarshal` into a zeroed `float64`: `null` yields 0.
pub(crate) fn go_f64(raw: &JsonValue, field: &str) -> Result<f64, ConfigError> {
    match raw {
        JsonValue::Null => Ok(0.0),
        JsonValue::Number(number) => number
            .as_go_f64()
            .ok_or_else(|| invalid(field, "must be a number within float64")),
        other => Err(invalid(
            field,
            format!("must be a number, got {}", other.kind()),
        )),
    }
}
/// Clamp like Go `applyGroups` and record the same warning it logs.
pub(crate) fn warn_clamp(
    warnings: &mut Vec<ConfigWarning>,
    field: String,
    value: f64,
    min: f64,
    max: f64,
) -> f64 {
    let clamped = value.clamp(min, max);
    if clamped != value {
        warnings.push(ConfigWarning::Clamped {
            field,
            value,
            clamped,
        });
    }
    clamped
}
/// Go warns about group keys outside `Fields()` (compared lowercase).
pub(super) fn warn_unknown_group_fields(
    fields: &JsonObject,
    group: &str,
    known: &[&str],
    warnings: &mut Vec<ConfigWarning>,
) {
    for (key, _) in fields.map_entries() {
        let lower = go_to_lower(key);
        if !known.iter().any(|name| name.to_ascii_lowercase() == lower) {
            warnings.push(ConfigWarning::UnknownField {
                field: format!("{group}.{key}"),
            });
        }
    }
}
