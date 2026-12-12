use super::decode_frame_record;
use crate::abi;
use crate::pull_buffers::test_frame_record;

#[test]
fn frame_decode_rejects_unconfirmed_hud_and_environment_payloads() {
    let fixed = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8 + 16 + 8;
    let mut valid = vec![0u8; fixed];
    valid[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    valid[4..8].copy_from_slice(&abi::FRAME_VERSION.to_le_bytes());
    valid[8..12].copy_from_slice(&abi::FRAME_SNAPSHOT_VERSION.to_le_bytes());
    assert!(decode_frame_record(&valid).is_ok());
    for offset in [
        80, 84, 88, 92, 96, 100, 104, 112, 120, 124, 128, 132, 136, 140,
    ] {
        let mut bad = valid.clone();
        bad[offset..offset + 4].copy_from_slice(&99999u32.to_le_bytes());
        assert!(decode_frame_record(&bad).is_err(), "offset {offset}");
    }
    let hud = 80;
    valid[hud..hud + 4].copy_from_slice(&1u32.to_le_bytes());
    valid[hud + 4..hud + 8].copy_from_slice(&20u32.to_le_bytes());
    valid[hud + 12..hud + 16].copy_from_slice(&300u32.to_le_bytes());
    assert!(decode_frame_record(&valid).is_ok());
    valid[hud + 12..hud + 16].copy_from_slice(&301u32.to_le_bytes());
    assert!(decode_frame_record(&valid).is_err());
}

#[test]
fn frame_decode_rejects_the_existing_zero_fixture_until_ready_fields_are_valid() {
    let record = test_frame_record(2, 3);
    assert!(decode_frame_record(&record).is_err());
}

#[test]
fn frame_decode_accepts_a_ready_camera_and_visible_target() {
    let fixed = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8 + 16 + 8;
    let name = b"Stone";
    let mut record = vec![0u8; fixed + name.len()];
    record[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    record[4..8].copy_from_slice(&abi::FRAME_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&abi::FRAME_SNAPSHOT_VERSION.to_le_bytes());
    record[12..16].copy_from_slice(&0u32.to_le_bytes());
    record[16..20].copy_from_slice(&(name.len() as u32).to_le_bytes());
    record[24..32].copy_from_slice(&3u64.to_le_bytes());
    record[32..40].copy_from_slice(&2u64.to_le_bytes());
    let camera = abi::FRAME_HEADER_BYTES;
    record[camera..camera + 4].copy_from_slice(&1u32.to_le_bytes());
    for (offset, value) in [
        (4, 1.0f32),
        (8, 65.0),
        (12, -2.0),
        (16, 0.5),
        (20, -0.2),
        (24, 1.2),
        (28, 16.0 / 9.0),
        (32, 0.1),
        (36, 1000.0),
    ] {
        record[camera + offset..camera + offset + 4]
            .copy_from_slice(&value.to_bits().to_le_bytes());
    }
    let target = camera + 40 + 16 + 48 + 8;
    record[target..target + 4].copy_from_slice(&1u32.to_le_bytes());
    record[target + 4..target + 8].copy_from_slice(&4i32.to_le_bytes());
    record[target + 8..target + 12].copy_from_slice(&65i32.to_le_bytes());
    record[target + 12..target + 16].copy_from_slice(&(-2i32).to_le_bytes());
    record[target + 16 + 8..].copy_from_slice(name);
    let decoded = decode_frame_record(&record).expect("typed frame");
    assert_eq!(decoded.revision, 3);
    assert_eq!(decoded.epoch, 2);
    assert_eq!(decoded.position, [1.0, 65.0, -2.0]);
    assert_eq!(decoded.target_name, "Stone");
}

#[test]
fn frame_decode_rejects_hidden_target_payload_and_invalid_camera() {
    let mut record = test_frame_record(1, 1);
    let target = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8;
    record[target + 4..target + 8].copy_from_slice(&1i32.to_le_bytes());
    assert!(decode_frame_record(&record).is_err());
    let camera = abi::FRAME_HEADER_BYTES;
    record[target + 4..target + 8].fill(0);
    record[camera..camera + 4].copy_from_slice(&1u32.to_le_bytes());
    record[camera + 20..camera + 24].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    assert!(decode_frame_record(&record).is_err());
}

#[test]
fn frame_decode_rejects_target_height_and_terminal_error_drift() {
    let mut record = test_frame_record(1, 1);
    let target = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8;
    record[target..target + 4].copy_from_slice(&1u32.to_le_bytes());
    record[16..20].copy_from_slice(&4u32.to_le_bytes());
    record[target + 8..target + 12].copy_from_slice(&320i32.to_le_bytes());
    record.extend_from_slice(b"test");
    assert!(decode_frame_record(&record).is_err());

    let mut terminal = test_frame_record(1, 1);
    terminal[target + 16..target + 20].copy_from_slice(&5u32.to_le_bytes());
    assert!(decode_frame_record(&terminal).is_err());
}

#[test]
fn camera_mapping_domain_is_fail_closed() {
    let mut record = test_frame_record(1, 1);
    let camera = abi::FRAME_HEADER_BYTES;
    record[camera..camera + 4].copy_from_slice(&1u32.to_le_bytes());
    record[camera + 20..camera + 24]
        .copy_from_slice(&core::f32::consts::FRAC_PI_2.to_bits().to_le_bytes());
    assert!(decode_frame_record(&record).is_err());
}

#[test]
fn entity_snapshot_decode_exposes_typed_remote_players() {
    let record = frame_record_with_entities(2);
    let decoded = decode_frame_record(&record).expect("typed entity frame");
    assert_eq!(decoded.entity_server_tick, 42);
    assert_eq!(decoded.entities.len(), 2);
    assert_eq!(decoded.entities[0].kind, 1);
    assert_eq!(decoded.entities[0].player_id[0], 1);
    assert_eq!(decoded.entities[0].dimension, 0);
    assert_eq!(decoded.entities[0].position, [1.0, 65.0, -2.0]);
    assert_eq!(decoded.entities[0].yaw, 0.25);
    assert_eq!(decoded.entities[0].pitch, -0.125);
}

#[test]
fn entity_snapshot_decode_rejects_duplicate_identity_and_capacity_overflow() {
    let mut duplicate = frame_record_with_entities(2);
    let entities = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8;
    let first_id = duplicate[entities + 8..entities + 24].to_vec();
    duplicate[entities + 48 + 8..entities + 48 + 24].copy_from_slice(&first_id);
    assert!(decode_frame_record(&duplicate).is_err());
    assert!(decode_frame_record(&frame_record_with_entities(8)).is_err());
}

fn frame_record_with_entities(count: usize) -> Vec<u8> {
    let fixed = abi::FRAME_HEADER_BYTES + 40 + 16 + 48 + 8 + 16 + 8;
    let mut record = vec![0u8; fixed + count * 48];
    record[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    record[4..8].copy_from_slice(&abi::FRAME_VERSION.to_le_bytes());
    record[8..12].copy_from_slice(&abi::FRAME_SNAPSHOT_VERSION.to_le_bytes());
    record[12..16].copy_from_slice(&(count as u32).to_le_bytes());
    record[24..32].copy_from_slice(&3u64.to_le_bytes());
    record[32..40].copy_from_slice(&2u64.to_le_bytes());
    let tick = abi::FRAME_HEADER_BYTES + 40 + 16 + 48;
    record[tick..tick + 8].copy_from_slice(&42u64.to_le_bytes());
    let entities = tick + 8;
    for index in 0..count {
        let offset = entities + index * 48;
        record[offset..offset + 4].copy_from_slice(&1u32.to_le_bytes());
        record[offset + 8] = (index + 1) as u8;
        record[offset + 14] = 0x40;
        record[offset + 16] = 0x80;
        record[offset + 28..offset + 32]
            .copy_from_slice(&(index as f32 + 1.0).to_bits().to_le_bytes());
        record[offset + 32..offset + 36].copy_from_slice(&65.0f32.to_bits().to_le_bytes());
        record[offset + 36..offset + 40].copy_from_slice(&(-2.0f32).to_bits().to_le_bytes());
        record[offset + 40..offset + 44].copy_from_slice(&0.25f32.to_bits().to_le_bytes());
        record[offset + 44..offset + 48].copy_from_slice(&(-0.125f32).to_bits().to_le_bytes());
    }
    record
}
