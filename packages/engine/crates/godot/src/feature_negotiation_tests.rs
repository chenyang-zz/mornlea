use super::{NegotiationReason, PILOT_FAMILIES, RegistryError, negotiate, validate_registry};
use crate::abi::{ABI_MAJOR, FAMILY_COUNT, FamilyDescriptor};

/// Rebuild the pilot table from the header constants for mutation tests;
/// unlike the pinned literals, this follows a reviewed header bump.
fn pilot_table() -> Vec<FamilyDescriptor> {
    PILOT_FAMILIES.to_vec()
}

#[test]
fn feature_negotiation_pilot_families_match_header_constants() {
    // The pinned literals are the no-silent-change gate: any family ID,
    // contract version, or limit that changes in the header or in this
    // mirror fails here until the pin is consciously updated as part of a
    // reviewed contract-version bump.
    let pinned: [(u32, u32, u32, u32); 7] = [
        (1, 1, 8, 24),
        (2, 1, 256, 0),
        (3, 1, 128, 0),
        (4, 1, 1, 24),
        (5, 1, 4096, 0),
        (6, 1, 7, 0),
        (7, 1, 64, 0),
    ];
    assert_eq!(PILOT_FAMILIES.len(), FAMILY_COUNT as usize);
    for (descriptor, (family, version, record_limit, record_bytes)) in
        PILOT_FAMILIES.iter().zip(pinned)
    {
        assert_eq!(
            (
                descriptor.family,
                descriptor.version,
                descriptor.record_limit,
                descriptor.record_bytes
            ),
            (family, version, record_limit, record_bytes),
            "family {family} descriptor"
        );
        assert_eq!(descriptor.reserved, [0, 0]);
    }
    assert_eq!(validate_registry(&PILOT_FAMILIES), Ok(()));
}

#[test]
fn feature_negotiation_rejects_unknown_family() {
    for unknown in [0, FAMILY_COUNT + 1, 99] {
        let mut table = pilot_table();
        table[0].family = unknown;
        assert_eq!(
            validate_registry(&table),
            Err(RegistryError::UnknownFamily { family: unknown }),
            "table with family {unknown}"
        );
        let decision = negotiate(&PILOT_FAMILIES, unknown, ABI_MAJOR, 1);
        assert!(!decision.accepted);
        assert_eq!(decision.reason, NegotiationReason::UnknownFamily);
    }
}

#[test]
fn feature_negotiation_rejects_duplicate_family_ids() {
    let mut table = pilot_table();
    table.push(table[0]);
    assert_eq!(
        validate_registry(&table),
        Err(RegistryError::DuplicateFamily {
            family: table[0].family
        })
    );
}

#[test]
fn feature_negotiation_rejects_missing_required_family() {
    for dropped in 0..pilot_table().len() {
        let mut table = pilot_table();
        let missing = table[dropped].family;
        table.remove(dropped);
        assert_eq!(
            validate_registry(&table),
            Err(RegistryError::MissingRequiredFamily { family: missing }),
            "table without family {missing}"
        );
    }
}

#[test]
fn feature_negotiation_rejects_zero_contract_version() {
    let mut table = pilot_table();
    table[0].version = 0;
    assert_eq!(
        validate_registry(&table),
        Err(RegistryError::ZeroVersion {
            family: table[0].family
        })
    );
}

#[test]
fn feature_negotiation_accepts_compatible_minor() {
    for descriptor in &PILOT_FAMILIES {
        let mut requested = [descriptor.version, 0];
        if descriptor.version > 1 {
            requested[1] = descriptor.version - 1;
        }
        for minor in requested {
            let decision = negotiate(&PILOT_FAMILIES, descriptor.family, ABI_MAJOR, minor);
            assert!(
                decision.accepted,
                "family {} minor {minor}",
                descriptor.family
            );
            assert_eq!(decision.reason, NegotiationReason::Compatible);
        }
    }
}

#[test]
fn feature_negotiation_rejects_incompatible_major() {
    for descriptor in &PILOT_FAMILIES {
        for major in [ABI_MAJOR + 1, ABI_MAJOR - 1] {
            let decision = negotiate(
                &PILOT_FAMILIES,
                descriptor.family,
                major,
                descriptor.version,
            );
            assert!(
                !decision.accepted,
                "family {} major {major}",
                descriptor.family
            );
            assert_eq!(decision.reason, NegotiationReason::MajorMismatch);
        }
    }
}

#[test]
fn feature_negotiation_rejects_newer_minor_than_registry() {
    for descriptor in &PILOT_FAMILIES {
        let decision = negotiate(
            &PILOT_FAMILIES,
            descriptor.family,
            ABI_MAJOR,
            descriptor.version + 1,
        );
        assert!(!decision.accepted, "family {}", descriptor.family);
        assert_eq!(decision.reason, NegotiationReason::MinorTooNew);
    }
}
