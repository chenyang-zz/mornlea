//! Constants-only mirror of the Mornlea client-core ABI.
//!
//! The single source of truth is the C header at
//! `packages/client/cmd/mornlea-godot-core/include/mornlea_client_core.h`,
//! which the Go c-shared client core and this GDExtension consumer pin
//! independently. This module declares no Godot API usage, no unsafe code, and
//! no FFI loading; the binding surface that calls the produced library lives
//! with the bridge implementation. Unit tests here parse the header text and
//! assert that every Rust constant, struct size, member offset, and alignment
//! equals the header, in both directions, so the two sides cannot drift apart
//! silently.

// This mirror is deliberately ahead of its non-test consumers: the Rust FFI
// and bridge surfaces that read these constants and structs land with the
// later client-core tasks, and until then only the pinning tests below
// reference most items. Allow `dead_code` module-wide so the constants-only
// mirror does not fail `cargo clippy --all-targets -- -D warnings` before
// those consumers exist; remove this allowance once production code consumes
// the module directly.
#![allow(dead_code)]

/// Client-core ABI major version. A new major is required whenever an existing
/// layout or semantic changes; compatible additions raise the minor only.
pub const ABI_MAJOR: u32 = 1;

/// Client-core ABI minor version. Compatible additions (new families, new
/// records, skippable fields) raise this value together with the affected
/// family version.
pub const ABI_MINOR: u32 = 1;

/// Success. No other status writes any output byte, except reporting the
/// required size for the two-phase capacity signal.
pub const STATUS_OK: u32 = 0;

/// Null, misaligned, overlapping, or oversized pointer and length arguments.
pub const STATUS_INVALID_ARGUMENT: u32 = 1;

/// Caller ABI major, magic, or record identity does not match the producer.
pub const STATUS_ABI_MISMATCH: u32 = 2;

/// Syntactically readable buffer whose content violates the family domain;
/// the whole batch is rejected and no state is consumed.
pub const STATUS_INPUT_REJECTED: u32 = 3;

/// Two-phase capacity signal: the output buffer is too small, the required
/// byte count is reported, and nothing is written.
pub const STATUS_INSUFFICIENT_CAPACITY: u32 = 4;

/// Unknown or wrong-type handle.
pub const STATUS_INVALID_HANDLE: u32 = 5;

/// Correct handle in the wrong lifecycle phase or epoch.
pub const STATUS_INVALID_STATE: u32 = 6;

/// The session already reached its terminal disconnect.
pub const STATUS_DISCONNECTED: u32 = 7;

/// Producer-internal failure without a narrower stable classification.
pub const STATUS_INTERNAL: u32 = 8;

/// A recovered panic converted at the ABI boundary; no output is written.
pub const STATUS_PANIC: u32 = 9;

/// Number of defined status codes; new codes append, none is repurposed.
pub const STATUS_COUNT: u32 = 10;

/// Low 16 bits of every magic tag: the ASCII bytes "MC" (client core).
pub const MAGIC_TAG_PREFIX: u32 = 0x434D;

/// High byte of every magic tag: the layout-era digit, ASCII "1" for majors
/// of generation 1. It moves only with a new ABI major.
pub const MAGIC_GENERATION: u32 = 0x31;

/// Magic tag of the identity/lifecycle family; wire bytes read "MCI1".
pub const MAGIC_IDENTITY: u32 = 0x3149434D;

/// Magic tag of the connection family; wire bytes read "MCC1".
pub const MAGIC_CONNECTION: u32 = 0x3143434D;

/// Magic tag of the input family; wire bytes read "MCN1".
pub const MAGIC_INPUT: u32 = 0x314E434D;

/// Magic tag of the step family; wire bytes read "MCS1".
pub const MAGIC_STEP: u32 = 0x3153434D;

/// Magic tag of the world family; wire bytes read "MCW1".
pub const MAGIC_WORLD: u32 = 0x3157434D;

/// Magic tag of the frame family; wire bytes read "MCF1".
pub const MAGIC_FRAME: u32 = 0x3146434D;

/// Magic tag of the status/metrics family; wire bytes read "MCM1".
pub const MAGIC_STATUS: u32 = 0x314D434D;

/// Magic tag of the additive environment projection family; wire bytes read
/// "MCE1" and its payload is tied to a retained frame revision/epoch.
pub const MAGIC_ENVIRONMENT: u32 = 0x3145434D;

/// Byte alignment of every record buffer and size granularity of every fixed
/// header, so concatenated header-plus-payload sequences stay aligned.
pub const ABI_ALIGNMENT: usize = 8;

/// Stable identifier of the identity/lifecycle family.
pub const FAMILY_IDENTITY: u32 = 1;

/// Stable identifier of the connection family.
pub const FAMILY_CONNECTION: u32 = 2;

/// Stable identifier of the input family.
pub const FAMILY_INPUT: u32 = 3;

/// Stable identifier of the step family.
pub const FAMILY_STEP: u32 = 4;

/// Stable identifier of the world family.
pub const FAMILY_WORLD: u32 = 5;

/// Stable identifier of the frame family.
pub const FAMILY_FRAME: u32 = 6;

/// Stable identifier of the status/metrics family.
pub const FAMILY_STATUS: u32 = 7;

/// Number of feature families defined by the pilot contract.
pub const FAMILY_COUNT: u32 = 8;
/// Stable identifier of the additive environment projection family.
pub const FAMILY_ENVIRONMENT: u32 = 8;
/// Contract version of the environment projection family.
pub const ENVIRONMENT_VERSION: u32 = 1;
/// Fixed byte size of one environment projection record.
pub const ENVIRONMENT_BYTES: usize = 48;

/// Contract version of the identity/lifecycle family.
pub const IDENTITY_VERSION: u32 = 1;

/// Contract version of the connection family.
pub const CONNECTION_VERSION: u32 = 1;

/// Contract version of the input family.
pub const INPUT_VERSION: u32 = 1;

/// Contract version of the step family.
pub const STEP_VERSION: u32 = 1;

/// Contract version of the world family.
pub const WORLD_VERSION: u32 = 1;

/// Existing world records use zero-based storage indices for section Y.
pub const SECTION_EDGE_BLOCKS: u32 = 16;
/// Subtract this bias after converting a storage index into blocks.
pub const WORLD_Y_BIAS_BLOCKS: u32 = 64;

/// Contract version of the frame family.
pub const FRAME_VERSION: u32 = 1;

/// Contract version of the status/metrics family.
pub const STATUS_VERSION: u32 = 1;

/// Maximum device events in one input batch; a larger batch is rejected whole.
pub const MAX_INPUT_EVENTS: u32 = 128;

/// Maximum UTF-8 bytes of one "host:port" connection address.
pub const MAX_CONNECTION_ADDRESS_BYTES: u32 = 256;

/// Maximum receiver polls in one step, mirroring the runtime step budget.
pub const MAX_STEP_MESSAGE_BUDGET: u32 = 4096;

/// Maximum ready sections drained in one step, mirroring the world batch
/// operation limit.
pub const MAX_STEP_MESH_BUDGET: u32 = 4096;

/// Maximum upsert plus drop operations in one world batch.
pub const MAX_WORLD_BATCH_OPERATIONS: u32 = 4096;

/// Maximum packed quads in one section mesh payload.
pub const MAX_SECTION_MESH_QUADS: u32 = 24576;

/// Maximum packed quads in one whole world batch.
pub const MAX_WORLD_BATCH_QUADS: u32 = 524288;

/// Maximum entity records in one frame snapshot.
pub const MAX_ENTITY_RECORDS: u32 = 7;

/// Maximum UTF-8 bytes of the frame target-name payload.
pub const MAX_TARGET_NAME_BYTES: u32 = 64;

/// Maximum records in one status/metrics pull.
pub const MAX_STATUS_RECORDS: u32 = 64;

/// Version of the frame snapshot aggregate layout carried inside frame
/// records; equal to the frame family version for the pilot generation.
pub const FRAME_SNAPSHOT_VERSION: u32 = 1;

/// Wire size of `MornleaClientIdentityHeader`.
pub const IDENTITY_HEADER_BYTES: usize = 24;

/// Wire size of `MornleaClientFamilyDescriptor`.
pub const FAMILY_DESCRIPTOR_BYTES: usize = 24;

/// Wire size of `MornleaClientConnectionHeader`.
pub const CONNECTION_HEADER_BYTES: usize = 16;

/// Wire size of `MornleaClientInputHeader`.
pub const INPUT_HEADER_BYTES: usize = 16;

/// Wire size of `MornleaClientStepRequest`.
pub const STEP_REQUEST_BYTES: usize = 24;

/// Wire size of `MornleaClientWorldHeader`.
pub const WORLD_HEADER_BYTES: usize = 32;

/// Wire size of `MornleaClientFrameHeader`.
pub const FRAME_HEADER_BYTES: usize = 40;

/// Wire size of `MornleaClientStatusHeader`.
pub const STATUS_HEADER_BYTES: usize = 16;

/// Fixed header of the identity/lifecycle family: the producer reports its ABI
/// identity followed by `family_count` descriptor records.
///
/// Wire layout (little-endian): magic u32, layout u32, abi_major u32,
/// abi_minor u32, family_count u32, reserved u32.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IdentityHeader {
    pub magic: u32,
    pub layout: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    pub family_count: u32,
    pub reserved: u32,
}

/// One feature-family descriptor record: stable family identifier, its
/// contract version, the bounded record limit (0 when unbounded or not
/// applicable), the fixed per-record wire size (0 for variable-length
/// records), and reserved zero padding.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FamilyDescriptor {
    pub family: u32,
    pub version: u32,
    pub record_limit: u32,
    pub record_bytes: u32,
    pub reserved: [u32; 2],
}

/// Fixed header of the connection family: a begin-connect request whose
/// variable payload is `address_len` UTF-8 "host:port" bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ConnectionHeader {
    pub magic: u32,
    pub layout: u32,
    pub address_len: u32,
    pub reserved: u32,
}

/// Fixed header of the input family: one per-frame event batch whose record
/// count is bounded by [`MAX_INPUT_EVENTS`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InputHeader {
    pub magic: u32,
    pub layout: u32,
    pub event_count: u32,
    pub reserved: u32,
}

/// Fixed request record of the step family: one bounded step driven only by
/// the explicit elapsed nanoseconds and the two budgets. No implicit wall
/// clock and no network or GPU wait participates in a step.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StepRequest {
    pub magic: u32,
    pub layout: u32,
    pub elapsed_ns: u64,
    pub message_budget: u32,
    pub mesh_budget: u32,
}

/// Fixed header of the world family: one all-or-nothing section batch with
/// monotonic epoch and atlas revision, bounded operation and packed-quad
/// counts, published through the two-phase capacity protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WorldHeader {
    pub magic: u32,
    pub layout: u32,
    pub operation_count: u32,
    pub quad_count: u32,
    pub epoch: u64,
    pub atlas_revision: u64,
}

/// Fixed header of the frame family: the per-step semantic snapshot identity,
/// entity record count, and target-name length, followed by the family
/// payload records.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameHeader {
    pub magic: u32,
    pub layout: u32,
    pub frame_version: u32,
    pub entity_count: u32,
    pub name_len: u32,
    pub reserved: u32,
    pub revision: u64,
    pub epoch: u64,
}

/// Fixed header of the status/metrics family: a bounded pull of stable error,
/// counter, and timing-sample records.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StatusHeader {
    pub magic: u32,
    pub layout: u32,
    pub record_count: u32,
    pub reserved: u32,
}

/// The rust-producer boundary layer: the engine-independent checked value
/// model, the canonical text and hex codecs, the private core-token value,
/// the closed failure envelope, and the decode/render routines that turn
/// host-owned boundary values into real C1/C2 checked values and back.
///
/// Nothing in this section names a Godot type. The bridge marshals native
/// dictionaries into [`BoundaryValue`] copies and calls the routines here,
/// so the engine-free adapter tests exercise exactly the code the exported
/// Godot methods run; a test-specific second implementation is structurally
/// impossible because both sides share these declarations.
///
/// Boundary rules frozen by the facade contract:
/// - every `u64` is canonical decimal text (no sign, no leading zero, `"0"`
///   for zero, at most twenty digits, at most `u64::MAX`);
/// - UUID identities are exactly 32 lowercase hex digits and digests are
///   fixed-length lowercase hex;
/// - typed leaves never coerce: a boolean field rejects an integer, a float
///   must be finite, and every struct field set is exact (no extra, no
///   missing);
/// - family/type tags are closed and case-sensitive.
#[path = "abi/boundary.rs"]
pub mod boundary;

#[cfg(test)]
#[path = "abi/tests.rs"]
mod tests;
