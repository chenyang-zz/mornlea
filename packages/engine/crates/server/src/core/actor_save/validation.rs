use super::*;

// Validate before canonical sorting or mutation. Envelope normalization affects
// semantic comparison alone; no source field or queue/plan order is discarded.
pub(super) fn canonical(mut value: SaveValue) -> Result<(Key, u64, SaveValue, usize), ServerError> {
    let (key, revision, estimate) = match &value {
        SaveValue::Player(player) => (
            Key::Player(
                PlayerId::try_from_bytes(player.player_id.to_bytes())
                    .map_err(|_| INVALID)?
                    .bytes(),
            ),
            player.revision,
            player_encoded_len(player).map_err(|_| INVALID)?,
        ),
        SaveValue::Companions(value) => (
            Key::Companions,
            value.revision,
            companions_encoded_len(value).map_err(|_| INVALID)?,
        ),
        SaveValue::Hostiles(value) => (
            Key::Hostiles,
            value.revision,
            hostile_mobs_encoded_len(value).map_err(|_| INVALID)?,
        ),
        SaveValue::Passives(value) => (
            Key::Passives,
            value.revision,
            passive_mobs_encoded_len(value).map_err(|_| INVALID)?,
        ),
        _ => return Err(INVALID),
    };
    match &mut value {
        SaveValue::Companions(value) => {
            value.records.sort_by_key(|record| record.id.to_bytes());
            value.lifecycles.sort_by_key(|record| record.id.to_bytes());
            value.queues.sort_by_key(|record| record.id.to_bytes());
        }
        SaveValue::Hostiles(value) => value.records.sort_by_key(|record| record.id),
        SaveValue::Passives(value) => value.records.sort_by_key(|record| record.id),
        _ => {}
    }
    stamp(&mut value, 1);
    Ok((key, revision, value, estimate))
}

pub(super) fn stamp(value: &mut SaveValue, revision: u64) {
    match value {
        SaveValue::Player(value) => value.revision = revision,
        SaveValue::Companions(value) => value.revision = revision,
        SaveValue::Hostiles(value) => value.revision = revision,
        SaveValue::Passives(value) => value.revision = revision,
        _ => unreachable!("validated actor save value"),
    }
}

// Derived PartialEq is the source semantic comparator, not immutable identity:
// signed zero differs in encoded bodies, and valid absent respawn NaN is nonreflexive.
pub(super) fn exact_value(left: &SaveValue, right: &SaveValue) -> bool {
    match (left, right) {
        (SaveValue::Player(a), SaveValue::Player(b)) => {
            a.player_id == b.player_id
                && a.revision == b.revision
                && a.display_name == b.display_name
                && exact_location(&a.current, &b.current)
                && a.yaw.to_bits() == b.yaw.to_bits()
                && a.pitch.to_bits() == b.pitch.to_bits()
                && match (&a.safe, &b.safe) {
                    (Some(a), Some(b)) => exact_location(a, b),
                    (None, None) => true,
                    _ => false,
                }
                && a.inventory == b.inventory
                && a.health.to_bits() == b.health.to_bits()
                && a.hunger == b.hunger
                && a.saturation.to_bits() == b.saturation.to_bits()
                && a.exhaustion.to_bits() == b.exhaustion.to_bits()
                && a.respawn_present == b.respawn_present
                && exact_vector(&a.respawn_position, &b.respawn_position)
                && a.respawn_dimension == b.respawn_dimension
                && a.armor == b.armor
        }
        (SaveValue::Companions(a), SaveValue::Companions(b)) => {
            a == b
                && a.records.iter().zip(&b.records).all(|(a, b)| {
                    exact_vector(&a.position, &b.position)
                        && a.yaw.to_bits() == b.yaw.to_bits()
                        && a.pitch.to_bits() == b.pitch.to_bits()
                })
        }
        (SaveValue::Hostiles(a), SaveValue::Hostiles(b)) => {
            a == b
                && a.records.iter().zip(&b.records).all(|(a, b)| {
                    exact_vector(&a.position, &b.position)
                        && exact_vector(&a.velocity, &b.velocity)
                        && a.yaw.to_bits() == b.yaw.to_bits()
                })
        }
        (SaveValue::Passives(a), SaveValue::Passives(b)) => {
            a == b
                && a.records.iter().zip(&b.records).all(|(a, b)| {
                    exact_vector(&a.position, &b.position)
                        && exact_vector(&a.velocity, &b.velocity)
                        && a.yaw.to_bits() == b.yaw.to_bits()
                })
        }
        _ => false,
    }
}

fn exact_location(a: &storage::PlayerLocation, b: &storage::PlayerLocation) -> bool {
    a.dimension == b.dimension && exact_vector(&a.position, &b.position)
}

fn exact_vector<const N: usize>(a: &[f32; N], b: &[f32; N]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
}
