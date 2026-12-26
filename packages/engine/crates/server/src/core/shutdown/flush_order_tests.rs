use super::{FLUSH_ORDER, family_keys, flush_phase};
use crate::core::contracts::{ChunkKey, SaveKey, ShutdownPhase};
use domain::{ChunkPos, Dimension, PlayerId};

fn position(phase: ShutdownPhase) -> usize {
    ShutdownPhase::successors()
        .iter()
        .position(|candidate| *candidate == phase)
        .unwrap()
}

#[test]
fn flush_order_is_the_fixed_family_subsequence() {
    let flushes: Vec<ShutdownPhase> = ShutdownPhase::successors()
        .iter()
        .copied()
        .filter(|phase| FLUSH_ORDER.contains(phase))
        .collect();
    assert_eq!(
        FLUSH_ORDER,
        [
            ShutdownPhase::FlushPlayers,
            ShutdownPhase::FlushCompanions,
            ShutdownPhase::FlushHostiles,
            ShutdownPhase::FlushPassives,
            ShutdownPhase::FlushWorld,
            ShutdownPhase::FlushMetadata,
        ]
    );
    assert_eq!(flushes, FLUSH_ORDER);
    assert_eq!(
        position(ShutdownPhase::StopAdmission) + 1,
        position(ShutdownPhase::FlushPlayers)
    );
    assert_eq!(
        position(ShutdownPhase::FlushPlayers) + 1,
        position(ShutdownPhase::FinalTick)
    );
    let first = position(ShutdownPhase::FlushCompanions);
    for (offset, phase) in FLUSH_ORDER[1..].iter().enumerate() {
        assert_eq!(position(*phase), first + offset);
    }
    assert_eq!(position(ShutdownPhase::FinalizeMemory) + 1, first);
    assert_eq!(
        position(ShutdownPhase::StoreSync),
        first + FLUSH_ORDER.len() - 1
    );
}

#[test]
fn shutdown_phase_sequence_preserves_barrier_order() {
    let ordered = [
        ShutdownPhase::StopAdmission,
        ShutdownPhase::FlushPlayers,
        ShutdownPhase::FinalTick,
        ShutdownPhase::FinalizeMemory,
        ShutdownPhase::FlushCompanions,
        ShutdownPhase::FlushHostiles,
        ShutdownPhase::FlushPassives,
        ShutdownPhase::FlushWorld,
        ShutdownPhase::FlushMetadata,
        ShutdownPhase::StoreSync,
        ShutdownPhase::ReleaseAgent,
        ShutdownPhase::StoreClose,
    ];
    for pair in ordered.windows(2) {
        assert!(
            position(pair[0]) < position(pair[1]),
            "{:?} must precede {:?}",
            pair[0],
            pair[1]
        );
    }
}

fn player(tag: u8) -> SaveKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    SaveKey::Player(PlayerId::try_from_bytes(bytes).unwrap())
}

fn chunk(x: i32) -> SaveKey {
    SaveKey::Chunk(ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    })
}

#[test]
fn family_keys_selects_each_family_only() {
    let pending = vec![
        chunk(2),
        player(1),
        SaveKey::Hostiles,
        chunk(1),
        player(2),
        SaveKey::Companions,
    ];
    let before = pending.clone();
    assert_eq!(
        family_keys(ShutdownPhase::FlushPlayers, &pending),
        vec![player(1), player(2)]
    );
    assert_eq!(
        family_keys(ShutdownPhase::FlushWorld, &pending),
        vec![chunk(2), chunk(1)]
    );
    // Aggregate families and metadata are visited once whether or not
    // they are pending, like the unconditional Go Flush calls.
    for (phase, key) in [
        (ShutdownPhase::FlushCompanions, SaveKey::Companions),
        (ShutdownPhase::FlushHostiles, SaveKey::Hostiles),
        (ShutdownPhase::FlushPassives, SaveKey::Passives),
        (ShutdownPhase::FlushMetadata, SaveKey::Metadata),
    ] {
        assert_eq!(family_keys(phase, &pending), vec![key.clone()]);
        assert_eq!(family_keys(phase, &[]), vec![key]);
    }
    for phase in ShutdownPhase::successors() {
        if !FLUSH_ORDER.contains(phase) {
            assert!(family_keys(*phase, &pending).is_empty(), "{phase:?}");
        }
    }
    for key in &pending {
        assert!(family_keys(flush_phase(key), &pending).contains(key));
    }
    assert_eq!(
        flush_phase(&SaveKey::Metadata),
        ShutdownPhase::FlushMetadata
    );
    assert_eq!(
        flush_phase(&SaveKey::Passives),
        ShutdownPhase::FlushPassives
    );
    // Pure: the same input gives the same answer and is left untouched.
    assert_eq!(
        family_keys(ShutdownPhase::FlushWorld, &pending),
        family_keys(ShutdownPhase::FlushWorld, &pending)
    );
    assert_eq!(pending, before);
}
