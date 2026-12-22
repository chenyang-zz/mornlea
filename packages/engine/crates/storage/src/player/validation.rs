use super::*;

pub(super) fn validate_save(dto: &PlayerSave) -> StorageResult<()> {
    if !dto.player_id.is_valid() {
        return Err(corrupt("player ID", "not a UUIDv4"));
    }
    if dto.revision == 0 {
        return Err(corrupt("player revision", "zero revision"));
    }
    let normalized = normalize_display_name(&dto.display_name)
        .map_err(|detail| corrupt("player display name", detail))?;
    if normalized != dto.display_name {
        return Err(corrupt("player display name", "is not normalized"));
    }
    validate_location(&dto.current).map_err(|detail| corrupt("player current location", detail))?;
    if !dto.yaw.is_finite() {
        return Err(corrupt("player yaw", "non-finite"));
    }
    if !dto.pitch.is_finite()
        || dto.pitch < -std::f32::consts::FRAC_PI_2
        || dto.pitch > std::f32::consts::FRAC_PI_2
    {
        return Err(corrupt("player pitch", "outside the closed range"));
    }
    if let Some(safe) = &dto.safe {
        validate_location(safe).map_err(|detail| corrupt("player safe location", detail))?;
    }
    if !dto.inventory.is_valid() {
        return Err(corrupt("player inventory", "not canonical"));
    }
    for (slot, stack) in dto.armor.iter().enumerate() {
        if *stack == ItemStack::default() {
            continue;
        }
        if !stack.is_valid()
            || domain::armor_slot_for_item(stack.item).is_none_or(|(expected, _)| expected != slot)
        {
            return Err(corrupt("player armor", format!("slot {slot} is invalid")));
        }
    }
    if !dto.health.is_finite() || dto.health < 0.0 || dto.health > MAX_HEALTH {
        return Err(corrupt(
            "player health",
            format!("{} out of range", dto.health),
        ));
    }
    if dto.hunger > MAX_HUNGER {
        return Err(corrupt(
            "player hunger",
            format!("{} out of range", dto.hunger),
        ));
    }
    if !dto.saturation.is_finite() || dto.saturation < 0.0 || dto.saturation > f32::from(dto.hunger)
    {
        return Err(corrupt("player saturation", "out of range for hunger"));
    }
    if !dto.exhaustion.is_finite() || dto.exhaustion < 0.0 || dto.exhaustion > MAX_EXHAUSTION {
        return Err(corrupt(
            "player exhaustion",
            format!("{} out of range", dto.exhaustion),
        ));
    }
    if dto.respawn_present {
        validate_location(&PlayerLocation {
            dimension: dto.respawn_dimension,
            position: dto.respawn_position,
        })
        .map_err(|detail| corrupt("player respawn point", detail))?;
    }
    Ok(())
}

fn validate_location(location: &PlayerLocation) -> Result<(), String> {
    // Player positions share the value range with chunk snapshots: overworld
    // and depths are allowed, anything at or above 2 is rejected.
    if location.dimension != OVERWORLD && location.dimension != DEPTHS {
        return Err(format!(
            "unsupported player dimension {}",
            location.dimension
        ));
    }
    for value in location.position {
        if !value.is_finite() {
            return Err("non-finite player position".to_owned());
        }
    }
    Ok(())
}

/// Normalizes a display name: trimmed, 1..32 runes, at most 128 bytes, and no
/// control characters.
fn normalize_display_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("length is outside 1..32".to_owned());
    }
    if trimmed.chars().count() > 32 || trimmed.len() > 128 {
        return Err("length is outside 1..32".to_owned());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("contains a control character".to_owned());
    }
    Ok(trimmed)
}
