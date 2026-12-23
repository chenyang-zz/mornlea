pub const RUST_PRODUCER_NAME: &str = "rust-client-core";

pub const RUST_PRODUCER_FAMILY_RECORD_LIMIT: u64 =
    ::client::contracts::ClientLimits::MAX_FAMILY_RECORDS as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducerFamilyDescriptor {
    pub logical_name: &'static str,
    pub numeric_id: u16,
    pub major: u16,
    pub minor: u16,
    pub record_limit: u64,
    pub record_bytes: u64,
}

const fn producer_descriptor(
    logical_name: &'static str,
    numeric_id: u16,
) -> ProducerFamilyDescriptor {
    ProducerFamilyDescriptor {
        logical_name,
        numeric_id,
        major: 1,
        minor: 0,
        record_limit: RUST_PRODUCER_FAMILY_RECORD_LIMIT,
        record_bytes: 0,
    }
}

pub const RUST_PRODUCER_FAMILIES: [ProducerFamilyDescriptor; 10] = [
    producer_descriptor("session", 1),
    producer_descriptor("input", 2),
    producer_descriptor("terrain", 3),
    producer_descriptor("actors", 4),
    producer_descriptor("player-view", 5),
    producer_descriptor("inventory-ui", 6),
    producer_descriptor("world-ui", 7),
    producer_descriptor("audio-cues", 8),
    producer_descriptor("lifecycle", 9),
    producer_descriptor("diagnostics", 10),
];
