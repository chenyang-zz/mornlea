//! Bounded, borrowed projection of settled fields into existing save records.
//!
//! These helpers choose neither persistability nor revision ownership. The
//! caller supplies one actor and its fixed overlays; inputs stay untouched on
//! every refusal. Safe observations, immutable identity and omitted transients
//! remain with their existing owners.

use super::contracts::{
    ActorAux, ActorBody, ActorKey, ActorRecord, ActorRuntime, InventoryRecord, ServerError,
};
use storage::{CompanionBody, HostileMob, Inventory, PassiveMob, PlayerSave, player_encoded_len};

const INVALID: ServerError = ServerError::InvalidInput {
    field: "actor_save",
};

/// Projects current player pose, survival and optional fixed overlays.
///
/// Body identity/name/safe facts remain immutable here. Absent overlays keep
/// stored fallback values; a present runtime with no respawn explicitly clears
/// that value. The caller supplies the durable revision, including its policy.
pub fn project_player(
    actor: &ActorRecord,
    inventory: Option<&InventoryRecord>,
    runtime: Option<&ActorRuntime>,
    revision: u64,
) -> Result<PlayerSave, ServerError> {
    let (ActorKey::Player(_), ActorBody::Player(body)) = (actor.key, &actor.body) else {
        return Err(INVALID);
    };
    if revision == 0 {
        return Err(INVALID);
    }
    let mut output = body.clone();
    output.revision = revision;
    output.current.dimension = i32::from(actor.dimension.get());
    output.current.position = actor.motion.position().get();
    output.yaw = actor.look.yaw();
    output.pitch = actor.look.pitch();
    output.health = actor.survival.health();
    output.hunger = actor.survival.hunger();
    if let Some(inventory) = inventory {
        project_inventory(&mut output.inventory, inventory);
        // Armor is raw slot fidelity in the storage contract, not equipment policy.
        output.armor = inventory.armor;
    }
    if let Some(runtime) = runtime {
        if runtime.key != actor.key {
            return Err(INVALID);
        }
        let ActorAux::Player { respawn, .. } = &runtime.aux else {
            return Err(INVALID);
        };
        output.saturation_milli = u16::try_from(runtime.saturation_milli).map_err(|_| INVALID)?;
        output.exhaustion_milli = u16::try_from(runtime.exhaustion_milli).map_err(|_| INVALID)?;
        if let Some((dimension, position)) = respawn {
            output.respawn_present = true;
            output.respawn_dimension = i32::from(dimension.get());
            // Source respawn conversion stores each integer block coordinate as f32.
            output.respawn_position = [
                position.x() as f32,
                position.y() as f32,
                position.z() as f32,
            ];
        } else {
            output.respawn_present = false;
            output.respawn_dimension = 0;
            output.respawn_position = [0.0; 3];
        }
    }
    player_encoded_len(&output).map_err(|_| INVALID)?;
    Ok(output)
}

/// Projects one companion body without constructing lifecycle/memory aggregates.
/// Only current pose and optional inventory belong to this format; the UUID
/// must already agree with the actor key.
pub fn project_companion(
    actor: &ActorRecord,
    inventory: Option<&InventoryRecord>,
) -> Result<CompanionBody, ServerError> {
    let (ActorKey::Companion(key), ActorBody::Companion(body)) = (actor.key, &actor.body) else {
        return Err(INVALID);
    };
    if key.bytes() != body.id.to_bytes() {
        return Err(INVALID);
    }
    let mut output = body.clone();
    output.dimension = i32::from(actor.dimension.get());
    output.position = actor.motion.position().get();
    output.yaw = actor.look.yaw();
    output.pitch = actor.look.pitch();
    if let Some(inventory) = inventory {
        project_inventory(&mut output.inventory, inventory);
    }
    validate_companion_body(&output)?;
    Ok(output)
}

/// Projects hostile motion and the runtime-owned burn/distance counters.
/// Combat health, attack/hurt, target, repath and kind stay canonical in the
/// body provider; neutral runtime fields must not erase those persisted facts.
pub fn project_hostile(
    actor: &ActorRecord,
    runtime: Option<&ActorRuntime>,
) -> Result<HostileMob, ServerError> {
    let (ActorKey::Hostile(key), ActorBody::Hostile(body)) = (actor.key, &actor.body) else {
        return Err(INVALID);
    };
    if key.get() != body.id {
        return Err(INVALID);
    }
    let mut output = body.clone();
    output.dimension = i32::from(actor.dimension.get());
    output.position = actor.motion.position().get();
    output.velocity = actor.motion.velocity().get();
    output.on_ground = actor.motion.on_ground();
    output.yaw = actor.look.yaw();
    if let Some(runtime) = runtime {
        if runtime.key != actor.key {
            return Err(INVALID);
        }
        let ActorAux::Hostile { distant_ticks, .. } = &runtime.aux else {
            return Err(INVALID);
        };
        output.burn_cooldown = u8::try_from(runtime.burn_cooldown).map_err(|_| INVALID)?;
        output.distant_ticks = *distant_ticks;
    }
    output.validate().map_err(|_| INVALID)?;
    Ok(output)
}

/// Projects passive motion while preserving the damage provider's body health.
/// Lifecycle membership and the runtime-only home/flee/graze lanes stay with
/// the later aggregate owner.
pub fn project_passive(actor: &ActorRecord) -> Result<PassiveMob, ServerError> {
    let (ActorKey::Passive(key), ActorBody::Passive(body)) = (actor.key, &actor.body) else {
        return Err(INVALID);
    };
    if key.get() != body.id {
        return Err(INVALID);
    }
    let mut output = body.clone();
    output.dimension = i32::from(actor.dimension.get());
    output.position = actor.motion.position().get();
    output.velocity = actor.motion.velocity().get();
    output.on_ground = actor.motion.on_ground();
    output.yaw = actor.look.yaw();
    output.validate().map_err(|_| INVALID)?;
    Ok(output)
}

fn project_inventory(output: &mut Inventory, inventory: &InventoryRecord) {
    output.hotbar.slots.copy_from_slice(&inventory.slots[..9]);
    output.backpack.copy_from_slice(&inventory.slots[9..36]);
    output.hotbar.selected = inventory.selected.get();
}

/// Exact mirror of private storage::companion::validate_body. There is
/// no standalone public body codec, and fabricated aggregate state would add
/// unrelated lifecycle/namespace/entropy requirements to this borrowed helper.
fn validate_companion_body(body: &CompanionBody) -> Result<(), ServerError> {
    if !body.id.is_valid()
        || body.dimension != 0
        || !body.position.iter().all(|value| value.is_finite())
        || !body.yaw.is_finite()
        || !body.pitch.is_finite()
        || body.pitch < -std::f32::consts::FRAC_PI_2
        || body.pitch > std::f32::consts::FRAC_PI_2
        || !body.inventory.is_valid()
    {
        return Err(INVALID);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
