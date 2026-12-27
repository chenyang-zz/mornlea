//! Save-to-actor login staging.

use domain::{
    CraftingSize, Dimension, FiniteVec3, HotbarSlot, LookAngles, MotionState, MotionStateParts,
    SurvivalState, SurvivalStateParts,
};
use storage::{BACKPACK_SLOTS, HOTBAR_SLOTS, ItemStack, PlayerSave};

use super::contracts::{
    ActorBody, ActorKey, ActorLifecycle, ActorRecord, InventoryRecord, ServerError, SessionKey,
};

const FULL_HEALTH: u8 = 20;

const FULL_OXYGEN: u16 = 300;

/// Seeded tick state for one login: the initial actor plus its inventory.
/// Cooldown, mining, eating, and bow lanes stay unstaged; their zeroed
/// initial condition is the absence of a record, and providers derive
/// first-tick transients from the actor body instead.
pub struct SeededPlayer {
    pub actor: ActorRecord,
    pub inventory: InventoryRecord,
}

/// Maps one save body to its initial Active actor and unified inventory with
/// zeroed velocity, false ground state, full default health, and an empty personal grid.
pub fn seed_player(session: SessionKey, save: &PlayerSave) -> Result<SeededPlayer, ServerError> {
    let dimension = Dimension::new(
        u8::try_from(save.current.dimension)
            .map_err(|_| ServerError::InvalidInput { field: "dimension" })?,
    )
    .map_err(|_| ServerError::InvalidInput { field: "dimension" })?;
    let position = FiniteVec3::try_new(save.current.position)
        .map_err(|_| ServerError::InvalidInput { field: "position" })?;
    let velocity = FiniteVec3::try_new([0.0; 3])
        .map_err(|_| ServerError::InvalidInput { field: "velocity" })?;
    let look = LookAngles::try_new(save.yaw, save.pitch)
        .map_err(|_| ServerError::InvalidInput { field: "look" })?;
    let health = if save.health <= 0.0 {
        f32::from(FULL_HEALTH)
    } else {
        save.health
    };
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: domain::survival::health_to_wire(health),
        oxygen: FULL_OXYGEN,
        hunger: save.hunger,
        saturation_zero: save.saturation == 0.0,
        armor_points: crate::rules::inventory::armor_points(&save.armor),
        attack_ticker: domain::combat::MAX_ATTACK_TICKER,
        freeze_ticks: 0,
    })
    .map_err(|_| ServerError::InvalidInput { field: "survival" })?;
    let actor = ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        dimension,
        MotionState::new(MotionStateParts {
            position,
            velocity,
            on_ground: false,
        }),
        look,
        survival,
        ActorBody::Player(save.clone()),
    )?;
    let mut slots = [ItemStack::default(); 36];
    slots[0..HOTBAR_SLOTS].copy_from_slice(&save.inventory.hotbar.slots);
    slots[HOTBAR_SLOTS..HOTBAR_SLOTS + BACKPACK_SLOTS].copy_from_slice(&save.inventory.backpack);
    let selected = HotbarSlot::new(save.inventory.hotbar.selected)
        .map_err(|_| ServerError::InvalidInput { field: "inventory" })?;
    let inventory = InventoryRecord::try_new(
        slots,
        selected,
        save.armor,
        [ItemStack::default(); 9],
        CraftingSize::Personal,
    )?;
    Ok(SeededPlayer { actor, inventory })
}
