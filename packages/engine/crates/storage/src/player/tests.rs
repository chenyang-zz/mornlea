use super::PlayerSave;

#[test]
fn player_save_defaults_encode_a_well_formed_record() {
    let save = PlayerSave {
        player_id: super::PlayerId::default(),
        revision: 1,
        display_name: "行者".to_owned(),
        current: super::PlayerLocation {
            dimension: 0,
            position: [0.0, 64.0, 0.0],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: super::Inventory::default(),
        health: 20,
        hunger: 20,
        saturation_milli: 5_000,
        exhaustion_milli: 0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [super::ItemStack::default(); 4],
    };
    // The default identity is not a UUIDv4, so encoding must reject it.
    assert!(super::encode(&save).is_err());
}
