//! Producer-scoped semantic family registry and symbolic negotiation for
//! `rust-client-core`.

/// Stable classification of one negotiation outcome.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NegotiationReason {
    Compatible,
    UnknownFamily,
    MajorMismatch,
    MinorTooNew,
}

/// Outcome of one feature-family version check.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NegotiationDecision {
    pub accepted: bool,
    pub reason: NegotiationReason,
}

pub const RUST_PRODUCER_NAME: &str = "rust-client-core";

pub const RUST_PRODUCER_FAMILY_RECORD_LIMIT: u64 =
    ::client::contracts::ClientLimits::MAX_FAMILY_RECORDS as u64;

/// Producer-scoped semantic family descriptor resolved by symbolic logical name.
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

/// Frozen `rust-client-core` semantic family table in contract order.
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

/// Why a producer descriptor list is not a valid registry table.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProducerRegistryError {
    UnknownFamilyKey { logical_name: &'static str },
    UnknownFamilyId { numeric_id: u16 },
    DuplicateFamilyKey { logical_name: &'static str },
    DuplicateFamilyId { numeric_id: u16 },
    MissingRequiredFamily { logical_name: &'static str },
}

/// Validate a producer-reported descriptor table: every entry must name a
/// known key with a numeric ID in `1..=10`, keys and IDs must be unique, and
/// all ten families are required. Unknown identities fail before presence
/// checks, and key checks precede ID checks.
#[allow(dead_code)]
pub fn validate_producer_registry(
    descriptors: &[ProducerFamilyDescriptor],
) -> Result<(), ProducerRegistryError> {
    let id_space = RUST_PRODUCER_FAMILIES.len() as u16;
    for descriptor in descriptors {
        if !RUST_PRODUCER_FAMILIES
            .iter()
            .any(|known| known.logical_name == descriptor.logical_name)
        {
            return Err(ProducerRegistryError::UnknownFamilyKey {
                logical_name: descriptor.logical_name,
            });
        }
        if descriptor.numeric_id == 0 || descriptor.numeric_id > id_space {
            return Err(ProducerRegistryError::UnknownFamilyId {
                numeric_id: descriptor.numeric_id,
            });
        }
    }
    for known in RUST_PRODUCER_FAMILIES {
        let mut seen = 0;
        for descriptor in descriptors {
            if descriptor.logical_name == known.logical_name {
                seen += 1;
            }
        }
        if seen > 1 {
            return Err(ProducerRegistryError::DuplicateFamilyKey {
                logical_name: known.logical_name,
            });
        }
        if seen == 0 {
            return Err(ProducerRegistryError::MissingRequiredFamily {
                logical_name: known.logical_name,
            });
        }
    }
    for id in 1..=id_space {
        let mut seen = 0;
        for descriptor in descriptors {
            if descriptor.numeric_id == id {
                seen += 1;
            }
        }
        if seen > 1 {
            return Err(ProducerRegistryError::DuplicateFamilyId { numeric_id: id });
        }
    }
    Ok(())
}

/// Decide whether the consumer may resolve `logical_name` at `(major, minor)`
/// against a validated producer table.
#[allow(dead_code)]
pub fn negotiate_producer(
    descriptors: &[ProducerFamilyDescriptor],
    logical_name: &str,
    major: u16,
    minor: u16,
) -> NegotiationDecision {
    let Some(descriptor) = descriptors
        .iter()
        .find(|descriptor| descriptor.logical_name == logical_name)
    else {
        return NegotiationDecision {
            accepted: false,
            reason: NegotiationReason::UnknownFamily,
        };
    };
    if major != descriptor.major {
        return NegotiationDecision {
            accepted: false,
            reason: NegotiationReason::MajorMismatch,
        };
    }
    if minor > descriptor.minor {
        return NegotiationDecision {
            accepted: false,
            reason: NegotiationReason::MinorTooNew,
        };
    }
    NegotiationDecision {
        accepted: true,
        reason: NegotiationReason::Compatible,
    }
}
