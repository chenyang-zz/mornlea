use super::{
    ABI_ALIGNMENT, ABI_MAJOR, ABI_MINOR, CONNECTION_HEADER_BYTES, CONNECTION_VERSION,
    ConnectionHeader, ENVIRONMENT_BYTES, ENVIRONMENT_VERSION, FAMILY_CONNECTION, FAMILY_COUNT,
    FAMILY_DESCRIPTOR_BYTES, FAMILY_ENVIRONMENT, FAMILY_FRAME, FAMILY_IDENTITY, FAMILY_INPUT,
    FAMILY_STATUS, FAMILY_STEP, FAMILY_WORLD, FRAME_HEADER_BYTES, FRAME_SNAPSHOT_VERSION,
    FRAME_VERSION, FamilyDescriptor, FrameHeader, IDENTITY_HEADER_BYTES, IDENTITY_VERSION,
    INPUT_HEADER_BYTES, INPUT_VERSION, IdentityHeader, InputHeader, MAGIC_CONNECTION,
    MAGIC_ENVIRONMENT, MAGIC_FRAME, MAGIC_GENERATION, MAGIC_IDENTITY, MAGIC_INPUT, MAGIC_STATUS,
    MAGIC_STEP, MAGIC_TAG_PREFIX, MAGIC_WORLD, MAX_CONNECTION_ADDRESS_BYTES, MAX_ENTITY_RECORDS,
    MAX_INPUT_EVENTS, MAX_SECTION_MESH_QUADS, MAX_STATUS_RECORDS, MAX_STEP_MESH_BUDGET,
    MAX_STEP_MESSAGE_BUDGET, MAX_TARGET_NAME_BYTES, MAX_WORLD_BATCH_OPERATIONS,
    MAX_WORLD_BATCH_QUADS, STATUS_ABI_MISMATCH, STATUS_COUNT, STATUS_DISCONNECTED,
    STATUS_HEADER_BYTES, STATUS_INPUT_REJECTED, STATUS_INSUFFICIENT_CAPACITY, STATUS_INTERNAL,
    STATUS_INVALID_ARGUMENT, STATUS_INVALID_HANDLE, STATUS_INVALID_STATE, STATUS_OK, STATUS_PANIC,
    STATUS_VERSION, STEP_REQUEST_BYTES, STEP_VERSION, StatusHeader, StepRequest,
    WORLD_HEADER_BYTES, WORLD_VERSION, WorldHeader,
};
use core::mem::{align_of, offset_of, size_of};
use std::collections::BTreeMap;

const HEADER_TEXT: &str =
    include_str!("../../../../../client/cmd/mornlea-godot-core/include/mornlea_client_core.h");

/// Parse every numeric `#define MORNLEA_CLIENT_*` from the header text.
/// Header defines stay single-line literals (decimal or 0x hex, optional
/// `u` suffix) so both the Go and Rust parsers read them without a C
/// preprocessor. A decimal literal with a redundant leading zero is
/// rejected as ambiguous: the Go parser reads base 0, where a leading
/// zero means octal, so such a literal could pass both set-equality
/// checks while C/Go and Rust disagree on its value.
fn header_defines() -> BTreeMap<String, u32> {
    let mut defines = BTreeMap::new();
    for raw in HEADER_TEXT.lines() {
        let line = raw.trim();
        let Some(rest) = line.strip_prefix("#define ") else {
            continue;
        };
        if !rest.starts_with("MORNLEA_CLIENT_") {
            continue;
        }
        let mut fields = rest.split_whitespace();
        let name = fields.next().expect("define name").to_string();
        if name == "MORNLEA_CLIENT_CORE_H" {
            // The include guard carries no value; skip it.
            continue;
        }
        let value = fields.next().expect("define value");
        let value = value.strip_suffix('u').unwrap_or(value);
        let parsed = if let Some(hex) = value.strip_prefix("0x") {
            u32::from_str_radix(hex, 16).expect("hex define value")
        } else {
            assert!(
                value.len() == 1 || !value.starts_with('0'),
                "ambiguous literal {value}: decimal defines must not carry a leading zero"
            );
            value.parse::<u32>().expect("decimal define value")
        };
        assert!(
            defines.insert(name.clone(), parsed).is_none(),
            "header defines {name} twice"
        );
    }
    assert!(!defines.is_empty(), "header defines were not parsed");
    defines
}

/// The complete name-to-value map of constants this module must mirror.
fn expected_defines() -> BTreeMap<&'static str, u32> {
    let expected: &[(&str, u32)] = &[
        ("MORNLEA_CLIENT_ABI_MAJOR", ABI_MAJOR),
        ("MORNLEA_CLIENT_ABI_MINOR", ABI_MINOR),
        ("MORNLEA_CLIENT_STATUS_OK", STATUS_OK),
        (
            "MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT",
            STATUS_INVALID_ARGUMENT,
        ),
        ("MORNLEA_CLIENT_STATUS_ABI_MISMATCH", STATUS_ABI_MISMATCH),
        (
            "MORNLEA_CLIENT_STATUS_INPUT_REJECTED",
            STATUS_INPUT_REJECTED,
        ),
        (
            "MORNLEA_CLIENT_STATUS_INSUFFICIENT_CAPACITY",
            STATUS_INSUFFICIENT_CAPACITY,
        ),
        (
            "MORNLEA_CLIENT_STATUS_INVALID_HANDLE",
            STATUS_INVALID_HANDLE,
        ),
        ("MORNLEA_CLIENT_STATUS_INVALID_STATE", STATUS_INVALID_STATE),
        ("MORNLEA_CLIENT_STATUS_DISCONNECTED", STATUS_DISCONNECTED),
        ("MORNLEA_CLIENT_STATUS_INTERNAL", STATUS_INTERNAL),
        ("MORNLEA_CLIENT_STATUS_PANIC", STATUS_PANIC),
        ("MORNLEA_CLIENT_STATUS_COUNT", STATUS_COUNT),
        ("MORNLEA_CLIENT_MAGIC_TAG_PREFIX", MAGIC_TAG_PREFIX),
        ("MORNLEA_CLIENT_MAGIC_GENERATION", MAGIC_GENERATION),
        ("MORNLEA_CLIENT_MAGIC_IDENTITY", MAGIC_IDENTITY),
        ("MORNLEA_CLIENT_MAGIC_CONNECTION", MAGIC_CONNECTION),
        ("MORNLEA_CLIENT_MAGIC_INPUT", MAGIC_INPUT),
        ("MORNLEA_CLIENT_MAGIC_STEP", MAGIC_STEP),
        ("MORNLEA_CLIENT_MAGIC_WORLD", MAGIC_WORLD),
        ("MORNLEA_CLIENT_MAGIC_FRAME", MAGIC_FRAME),
        ("MORNLEA_CLIENT_MAGIC_STATUS", MAGIC_STATUS),
        ("MORNLEA_CLIENT_MAGIC_ENVIRONMENT", MAGIC_ENVIRONMENT),
        ("MORNLEA_CLIENT_ABI_ALIGNMENT", ABI_ALIGNMENT as u32),
        ("MORNLEA_CLIENT_FAMILY_IDENTITY", FAMILY_IDENTITY),
        ("MORNLEA_CLIENT_FAMILY_CONNECTION", FAMILY_CONNECTION),
        ("MORNLEA_CLIENT_FAMILY_INPUT", FAMILY_INPUT),
        ("MORNLEA_CLIENT_FAMILY_STEP", FAMILY_STEP),
        ("MORNLEA_CLIENT_FAMILY_WORLD", FAMILY_WORLD),
        ("MORNLEA_CLIENT_FAMILY_FRAME", FAMILY_FRAME),
        ("MORNLEA_CLIENT_FAMILY_STATUS", FAMILY_STATUS),
        ("MORNLEA_CLIENT_FAMILY_ENVIRONMENT", FAMILY_ENVIRONMENT),
        ("MORNLEA_CLIENT_FAMILY_COUNT", FAMILY_COUNT),
        ("MORNLEA_CLIENT_IDENTITY_VERSION", IDENTITY_VERSION),
        ("MORNLEA_CLIENT_CONNECTION_VERSION", CONNECTION_VERSION),
        ("MORNLEA_CLIENT_INPUT_VERSION", INPUT_VERSION),
        ("MORNLEA_CLIENT_STEP_VERSION", STEP_VERSION),
        ("MORNLEA_CLIENT_WORLD_VERSION", WORLD_VERSION),
        (
            "MORNLEA_CLIENT_SECTION_EDGE_BLOCKS",
            super::SECTION_EDGE_BLOCKS,
        ),
        (
            "MORNLEA_CLIENT_WORLD_Y_BIAS_BLOCKS",
            super::WORLD_Y_BIAS_BLOCKS,
        ),
        ("MORNLEA_CLIENT_FRAME_VERSION", FRAME_VERSION),
        ("MORNLEA_CLIENT_STATUS_VERSION", STATUS_VERSION),
        ("MORNLEA_CLIENT_ENVIRONMENT_VERSION", ENVIRONMENT_VERSION),
        ("MORNLEA_CLIENT_ENVIRONMENT_BYTES", ENVIRONMENT_BYTES as u32),
        ("MORNLEA_CLIENT_MAX_INPUT_EVENTS", MAX_INPUT_EVENTS),
        (
            "MORNLEA_CLIENT_MAX_CONNECTION_ADDRESS_BYTES",
            MAX_CONNECTION_ADDRESS_BYTES,
        ),
        (
            "MORNLEA_CLIENT_MAX_STEP_MESSAGE_BUDGET",
            MAX_STEP_MESSAGE_BUDGET,
        ),
        ("MORNLEA_CLIENT_MAX_STEP_MESH_BUDGET", MAX_STEP_MESH_BUDGET),
        (
            "MORNLEA_CLIENT_MAX_WORLD_BATCH_OPERATIONS",
            MAX_WORLD_BATCH_OPERATIONS,
        ),
        (
            "MORNLEA_CLIENT_MAX_SECTION_MESH_QUADS",
            MAX_SECTION_MESH_QUADS,
        ),
        (
            "MORNLEA_CLIENT_MAX_WORLD_BATCH_QUADS",
            MAX_WORLD_BATCH_QUADS,
        ),
        ("MORNLEA_CLIENT_MAX_ENTITY_RECORDS", MAX_ENTITY_RECORDS),
        (
            "MORNLEA_CLIENT_MAX_TARGET_NAME_BYTES",
            MAX_TARGET_NAME_BYTES,
        ),
        ("MORNLEA_CLIENT_MAX_STATUS_RECORDS", MAX_STATUS_RECORDS),
        (
            "MORNLEA_CLIENT_FRAME_SNAPSHOT_VERSION",
            FRAME_SNAPSHOT_VERSION,
        ),
        (
            "MORNLEA_CLIENT_IDENTITY_HEADER_BYTES",
            IDENTITY_HEADER_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_FAMILY_DESCRIPTOR_BYTES",
            FAMILY_DESCRIPTOR_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_CONNECTION_HEADER_BYTES",
            CONNECTION_HEADER_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_INPUT_HEADER_BYTES",
            INPUT_HEADER_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_STEP_REQUEST_BYTES",
            STEP_REQUEST_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_WORLD_HEADER_BYTES",
            WORLD_HEADER_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_FRAME_HEADER_BYTES",
            FRAME_HEADER_BYTES as u32,
        ),
        (
            "MORNLEA_CLIENT_STATUS_HEADER_BYTES",
            STATUS_HEADER_BYTES as u32,
        ),
    ];
    expected.iter().copied().collect()
}

#[test]
fn abi_header_defines_match_rust_constants() {
    let expected = expected_defines();
    let parsed = header_defines();
    for (name, want) in &expected {
        let Some(got) = parsed.get(*name) else {
            panic!("header is missing define {name}");
        };
        assert_eq!(got, want, "define {name}");
    }
    for name in parsed.keys() {
        assert!(
            expected.contains_key(name.as_str()),
            "header define {name} has no pinned Rust constant"
        );
    }
}

#[test]
fn abi_identity_pins_major_minor_status_order_and_families() {
    assert_eq!((ABI_MAJOR, ABI_MINOR), (1, 1));
    let statuses = [
        STATUS_OK,
        STATUS_INVALID_ARGUMENT,
        STATUS_ABI_MISMATCH,
        STATUS_INPUT_REJECTED,
        STATUS_INSUFFICIENT_CAPACITY,
        STATUS_INVALID_HANDLE,
        STATUS_INVALID_STATE,
        STATUS_DISCONNECTED,
        STATUS_INTERNAL,
        STATUS_PANIC,
    ];
    for (index, status) in statuses.iter().enumerate() {
        assert_eq!(*status, index as u32, "status {index}");
    }
    assert_eq!(STATUS_COUNT, statuses.len() as u32);

    let families = [
        FAMILY_IDENTITY,
        FAMILY_CONNECTION,
        FAMILY_INPUT,
        FAMILY_STEP,
        FAMILY_WORLD,
        FAMILY_FRAME,
        FAMILY_STATUS,
        FAMILY_ENVIRONMENT,
    ];
    for (index, family) in families.iter().enumerate() {
        assert_eq!(*family, index as u32 + 1, "family {index}");
    }
    assert_eq!(FAMILY_COUNT, families.len() as u32);
    assert_eq!(ABI_ALIGNMENT, 8);

    let versions = [
        IDENTITY_VERSION,
        CONNECTION_VERSION,
        INPUT_VERSION,
        STEP_VERSION,
        WORLD_VERSION,
        FRAME_VERSION,
        STATUS_VERSION,
        ENVIRONMENT_VERSION,
    ];
    assert!(versions.iter().all(|version| *version == 1));
}

#[test]
fn abi_magic_tags_compose_from_prefix_family_and_generation() {
    let tags = [
        (MAGIC_IDENTITY, b'I'),
        (MAGIC_CONNECTION, b'C'),
        (MAGIC_INPUT, b'N'),
        (MAGIC_STEP, b'S'),
        (MAGIC_WORLD, b'W'),
        (MAGIC_FRAME, b'F'),
        (MAGIC_STATUS, b'M'),
    ];
    let mut seen = std::collections::BTreeSet::new();
    for (magic, family_char) in tags {
        let want = MAGIC_TAG_PREFIX | u32::from(family_char) << 16 | MAGIC_GENERATION << 24;
        assert_eq!(magic, want, "magic for family char {}", family_char);
        assert!(seen.insert(magic), "magic {magic:#x} is reused");
    }
    // The generation digit is tied to the ABI major: generation "1"
    // covers every major-1 layout era and moves only with a new major.
    assert_eq!(MAGIC_GENERATION, u32::from(b'0') + ABI_MAJOR);
}

#[test]
fn abi_limits_pin_the_frozen_contract_values() {
    // Limits mirrored from frozen Go constants keep their exact values
    // here as a second, language-independent pin: world batch operations
    // and the step mesh budget come from the presentation world batch
    // bound, the step message budget from the runtime step drain bound,
    // section quads from the mesher worst case, batch quads from the
    // 4 MiB packed payload bound, entity records from the remote-player
    // batch capacity, and the snapshot version from the frame aggregate.
    assert_eq!(MAX_WORLD_BATCH_OPERATIONS, 4096);
    assert_eq!(MAX_STEP_MESH_BUDGET, 4096);
    assert_eq!(MAX_STEP_MESSAGE_BUDGET, 4096);
    assert_eq!(MAX_SECTION_MESH_QUADS, 6 * 4096);
    assert_eq!(MAX_WORLD_BATCH_QUADS, 4 * 1024 * 1024 / 8);
    assert_eq!(MAX_ENTITY_RECORDS, 7);
    assert_eq!(FRAME_SNAPSHOT_VERSION, 1);
    // Pilot-only bounds without a frozen Go counterpart stay explicit so
    // any later change is a reviewed contract decision.
    assert_eq!(MAX_INPUT_EVENTS, 128);
    assert_eq!(MAX_CONNECTION_ADDRESS_BYTES, 256);
    assert_eq!(MAX_TARGET_NAME_BYTES, 64);
    assert_eq!(MAX_STATUS_RECORDS, 64);
}

#[test]
fn abi_layout_mirrors_match_declared_sizes_offsets_and_alignment() {
    let sizes: [(&str, usize, usize); 8] = [
        (
            "identity header",
            size_of::<IdentityHeader>(),
            IDENTITY_HEADER_BYTES,
        ),
        (
            "family descriptor",
            size_of::<FamilyDescriptor>(),
            FAMILY_DESCRIPTOR_BYTES,
        ),
        (
            "connection header",
            size_of::<ConnectionHeader>(),
            CONNECTION_HEADER_BYTES,
        ),
        ("input header", size_of::<InputHeader>(), INPUT_HEADER_BYTES),
        ("step request", size_of::<StepRequest>(), STEP_REQUEST_BYTES),
        ("world header", size_of::<WorldHeader>(), WORLD_HEADER_BYTES),
        ("frame header", size_of::<FrameHeader>(), FRAME_HEADER_BYTES),
        (
            "status header",
            size_of::<StatusHeader>(),
            STATUS_HEADER_BYTES,
        ),
    ];
    for (name, size, declared) in sizes {
        assert_eq!(size, declared, "{name} size");
        assert_eq!(
            size % ABI_ALIGNMENT,
            0,
            "{name} size is not a multiple of the ABI alignment"
        );
    }

    assert_eq!(align_of::<IdentityHeader>(), 4);
    assert_eq!(align_of::<FamilyDescriptor>(), 4);
    assert_eq!(align_of::<ConnectionHeader>(), 4);
    assert_eq!(align_of::<InputHeader>(), 4);
    assert_eq!(align_of::<StepRequest>(), 8);
    assert_eq!(align_of::<WorldHeader>(), 8);
    assert_eq!(align_of::<FrameHeader>(), 8);
    assert_eq!(align_of::<StatusHeader>(), 4);

    let offsets: [(&str, usize); 14] = [
        ("identity abi_major", offset_of!(IdentityHeader, abi_major)),
        (
            "identity family_count",
            offset_of!(IdentityHeader, family_count),
        ),
        (
            "descriptor record_limit",
            offset_of!(FamilyDescriptor, record_limit),
        ),
        (
            "connection address_len",
            offset_of!(ConnectionHeader, address_len),
        ),
        ("input event_count", offset_of!(InputHeader, event_count)),
        ("step elapsed_ns", offset_of!(StepRequest, elapsed_ns)),
        (
            "step message_budget",
            offset_of!(StepRequest, message_budget),
        ),
        ("world epoch", offset_of!(WorldHeader, epoch)),
        (
            "world atlas_revision",
            offset_of!(WorldHeader, atlas_revision),
        ),
        (
            "frame frame_version",
            offset_of!(FrameHeader, frame_version),
        ),
        ("frame name_len", offset_of!(FrameHeader, name_len)),
        ("frame revision", offset_of!(FrameHeader, revision)),
        ("frame epoch", offset_of!(FrameHeader, epoch)),
        (
            "status record_count",
            offset_of!(StatusHeader, record_count),
        ),
    ];
    let expected_offsets: [usize; 14] = [8, 16, 8, 8, 8, 8, 16, 16, 24, 8, 16, 24, 32, 8];
    for ((name, offset), want) in offsets.iter().zip(expected_offsets) {
        assert_eq!(*offset, want, "{name} offset");
    }

    // 64-bit members appear only at 8-byte offsets so a naturally aligned
    // buffer keeps them aligned in any header-plus-payload sequence.
    for offset in [
        offset_of!(StepRequest, elapsed_ns),
        offset_of!(WorldHeader, epoch),
        offset_of!(WorldHeader, atlas_revision),
        offset_of!(FrameHeader, revision),
        offset_of!(FrameHeader, epoch),
    ] {
        assert_eq!(offset % ABI_ALIGNMENT, 0, "u64 offset {offset}");
    }
}
