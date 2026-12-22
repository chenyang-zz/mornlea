//! Canonical player save construction and storage-bound validation.
use super::*;

pub(super) fn canonical_player(
    player_id: PlayerId,
    display_name: &str,
) -> Result<PlayerSave, ServerError> {
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(player_id.bytes()),
        revision: 1,
        display_name: display_name.to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.0, 64.0, 0.0],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: domain::survival::MAX_HEALTH,
        hunger: domain::survival::MAX_HUNGER,
        saturation: domain::survival::INITIAL_SATURATION,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0, 0.0, 0.0],
        respawn_dimension: 0,
        armor: [storage::ItemStack::default(); 4],
    };
    storage::player_encoded_len(&save)
        .map_err(|_| ServerError::InvalidInput { field: "player" })?;
    Ok(save)
}

pub(super) fn checked_player_save(save: PlayerSave) -> Result<PlayerSave, ServerError> {
    storage::player_encoded_len(&save)
        .map_err(|_| ServerError::InvalidInput { field: "player" })?;
    Ok(save)
}
