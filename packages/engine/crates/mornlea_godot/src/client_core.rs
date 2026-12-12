//! Handwritten Rust FFI declarations for the Go c-shared client core.
//!
//! The producer package `packages/client/cmd/mornlea-godot-core` exports the
//! symbols declared in its `exports.go` from a shared library built by
//! `scripts/godot/build-core.sh`; this module is the Rust-side mirror of that
//! export surface. Constants, record layouts, sizes, and alignments stay in
//! [`crate::abi`] (pinned against `include/mornlea_client_core.h`); this
//! module owns the extern declarations themselves, the typed handle and
//! status wrappers the bridge passes across the boundary, and the diagnostic
//! status-text table.
//!
//! Production wiring: the GDExtension must not link the producer artifact at
//! build time, because the engine workspace builds from a clean checkout
//! before any producer library exists (`make rust`), while the producer is
//! materialized later by `scripts/godot/build-core.sh` beside this extension
//! in `addons/mornlea_bridge/bin/`. Production therefore resolves the thirteen
//! exports dynamically: a one-shot loader locates this extension's own image
//! directory, opens the colocated producer library, verifies its ABI major,
//! and hands the bridge a typed function table. The declared extern block
//! stays the pinned declaration mirror that the parity tests validate in both
//! directions against `exports.go` and the header; the loader's resolved
//! signatures are pinned against those same declarations.
//!
//! Test wiring: bridge lifecycle tests never load the producer library. The
//! [`CoreCalls`] seam is the single call surface the bridge owns, so tests
//! script a table with producer-vocabulary statuses while production wires
//! the dynamic table through the same trait.
//!
//! The FFI boundary covers these declarations, the dynamic loader in
//! `producer` and the buffers in `core_calls`. A source test checks the
//! rest of the crate, allowing the Godot extension impl and test probes.

// The extern declarations and the diagnostic status text stay
// declaration-only pins (production resolves the exports at runtime), and the
// cargo-test configuration never loads the producer library, so parts of this
// module remain unreferenced in some compilation profiles. Allow
// `dead_code` module-wide so the pinned mirror does not fail
// `cargo clippy --all-targets -- -D warnings` in those profiles.
#![allow(dead_code)]

use core::ffi::{c_char, c_int, c_void};
use core::mem::{align_of, size_of};
use std::sync::OnceLock;

use crate::abi;

/// One-line diagnostic text for a defined status word, or `None` for any
/// undefined word so producer drift fails closed instead of aliasing a
/// defined meaning. The texts are the header's documenting comments for the
/// `MORNLEA_CLIENT_STATUS_*` defines, pinned verbatim by the tests below.
pub fn status_text(word: u32) -> Option<&'static str> {
    match word {
        abi::STATUS_OK => Some("The call succeeded and every committed output byte is valid."),
        abi::STATUS_INVALID_ARGUMENT => {
            Some("Null, misaligned, overlapping, or oversized pointer and length arguments.")
        }
        abi::STATUS_ABI_MISMATCH => {
            Some("Caller ABI major, magic, or record identity does not match the producer.")
        }
        abi::STATUS_INPUT_REJECTED => Some(
            "Readable buffer whose content violates the family domain; the whole batch is \
            rejected and no producer state is consumed.",
        ),
        abi::STATUS_INSUFFICIENT_CAPACITY => Some(
            "Two-phase capacity signal: output buffer too small; the required byte count is \
            reported and nothing is written.",
        ),
        abi::STATUS_INVALID_HANDLE => Some("Unknown or wrong-type handle."),
        abi::STATUS_INVALID_STATE => Some("Correct handle in the wrong lifecycle phase or epoch."),
        abi::STATUS_DISCONNECTED => Some("The session already reached its terminal disconnect."),
        abi::STATUS_INTERNAL => {
            Some("Producer-internal failure without a narrower stable classification.")
        }
        abi::STATUS_PANIC => {
            Some("A recovered panic converted at the ABI boundary; no output is written.")
        }
        _ => None,
    }
}

/// The status word every client-core export returns. The wire type is the
/// header's frozen `uint32_t` status code; the newtype keeps status words
/// from mixing with other `u32` values at the later bridge call sites.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(u32);

impl Status {
    /// Decode one raw status word. `None` for any word outside the defined
    /// contiguous range, mirroring the fail-closed classification the status
    /// matrix demands for undefined producer words.
    pub const fn from_word(word: u32) -> Option<Status> {
        if word < abi::STATUS_COUNT {
            Some(Status(word))
        } else {
            None
        }
    }

    /// The raw wire word of this status.
    pub const fn as_word(self) -> u32 {
        self.0
    }

    /// Whether this word is `STATUS_OK`, the only status that ever commits
    /// output bytes.
    pub const fn is_ok(self) -> bool {
        self.0 == abi::STATUS_OK
    }
}

/// An opaque session handle issued by `mornlea_client_core_create` and
/// consumed by every other export. The producer packs a table slot and a
/// generation into the 64-bit value; the zero value is never issued because
/// generations start at one, and a destroyed handle value is never reissued.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientHandle(u64);

impl ClientHandle {
    /// Wrap one raw handle word exactly as the producer issued it.
    pub const fn from_word(word: u64) -> ClientHandle {
        ClientHandle(word)
    }

    /// The raw wire word of this handle.
    pub const fn as_word(self) -> u64 {
        self.0
    }
}

// The newtype widths are contract facts, not implementation details: the
// producer's C surface passes the status word as uint32_t and the handle as
// uint64_t, so any width or alignment change here is an ABI break.
const _: () = assert!(size_of::<Status>() == 4 && align_of::<Status>() == 4);
const _: () = assert!(size_of::<ClientHandle>() == 8 && align_of::<ClientHandle>() == 8);

/// The symbol names of every producer export, in `exports.go` declaration
/// order. The parity tests below assert this list equals both the `//export`
/// directives of `exports.go` and the declarations of the extern block in
/// this file, in both directions, so no side can gain or reorder an export
/// silently.
pub const EXPORT_SYMBOLS: [&str; 13] = [
    "mornlea_client_core_create",
    "mornlea_client_core_destroy",
    "mornlea_client_core_connect_begin",
    "mornlea_client_core_connect_poll",
    "mornlea_client_core_disconnect",
    "mornlea_client_core_submit_input",
    "mornlea_client_core_step",
    "mornlea_client_core_world_pull",
    "mornlea_client_core_frame_pull",
    "mornlea_client_core_environment_pull",
    "mornlea_client_core_status_pull",
    "mornlea_client_core_status_identity",
    "mornlea_client_core_abi_version",
];

// Calling a declaration is unsafe because the producer trusts the caller for the
// pointer disciplines documented per export below (the bridge module owns
// upholding them). No test references these items as values, so the test
// binary never needs the produced shared library at link time.
unsafe extern "C" {
    /// Mirrors the `mornlea_client_core_create` wrapper over `coreCreate`:
    /// `requested_families` addresses `family_count` little-endian 64-bit
    /// words, each packing a feature-family identifier in the low 32 bits and
    /// the requested family contract version in the high 32 bits; a positive
    /// count needs a non-null, 8-byte-aligned array, and `out_handle` must be
    /// non-null. Only full success writes the out handle.
    fn mornlea_client_core_create(
        abi_major: u32,
        abi_minor: u32,
        requested_families: *const u64,
        family_count: u32,
        out_handle: *mut ClientHandle,
    ) -> Status;

    /// Mirrors `mornlea_client_core_destroy` over `coreDestroy`: releasing a
    /// handle this producer issued is idempotent, so destroying an already
    /// destroyed handle reports success again and any never-issued or stale
    /// value reports an invalid-handle status. The invalid-state answer a
    /// destroyed handle earns on every other export never applies to the
    /// tombstone's own idempotent client.
    fn mornlea_client_core_destroy(handle: ClientHandle) -> Status;

    /// Mirrors `mornlea_client_core_connect_begin` over `coreConnectBegin`:
    /// `address` is `address_len` UTF-8 "host:port" bytes, non-empty, at most
    /// the header's connection-address bound, non-null, and 8-byte aligned;
    /// the buffer is copied and never retained after the call returns.
    fn mornlea_client_core_connect_begin(
        handle: ClientHandle,
        address: *const u8,
        address_len: u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_connect_poll` over `coreConnectPoll`:
    /// `out_phase` must be non-null and receives the connection phase word on
    /// success; a terminally disconnected session writes no output byte.
    fn mornlea_client_core_connect_poll(handle: ClientHandle, out_phase: *mut u32) -> Status;

    /// Mirrors `mornlea_client_core_disconnect` over `coreDisconnect`:
    /// idempotent teardown of one live session's connection.
    fn mornlea_client_core_disconnect(handle: ClientHandle) -> Status;

    /// Mirrors `mornlea_client_core_submit_input` over `coreSubmitInput`:
    /// `buffer` is one complete input-family batch of exactly `length` bytes
    /// (at least the input header size, at most the batch bound), non-null
    /// and 8-byte aligned for a positive length; the batch is copied and
    /// never retained after the call returns.
    fn mornlea_client_core_submit_input(
        handle: ClientHandle,
        buffer: *const u8,
        length: u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_step` over `coreStep`: `request` is
    /// exactly one step-request record of the fixed wire size pinned by
    /// [`abi::STEP_REQUEST_BYTES`], non-null and 8-byte aligned; the record
    /// is copied and never retained after the call returns.
    fn mornlea_client_core_step(handle: ClientHandle, request: *const u8, length: u32) -> Status;

    /// Mirrors `mornlea_client_core_world_pull` over `coreWorldPull`: the
    /// two-phase capacity protocol; `required_out` must be non-null because
    /// every call may report a size, and a positive `capacity` needs a
    /// non-null, 8-byte-aligned `out` buffer whose declared span does not
    /// contain the size word. The pull drains one retained world batch.
    fn mornlea_client_core_world_pull(
        handle: ClientHandle,
        out: *mut u8,
        capacity: u32,
        required_out: *mut u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_frame_pull` over `coreFramePull` with
    /// the same pointer discipline as the world pull; the pull is
    /// non-consuming and serves the retained per-step frame snapshot.
    fn mornlea_client_core_frame_pull(
        handle: ClientHandle,
        out: *mut u8,
        capacity: u32,
        required_out: *mut u32,
    ) -> Status;

    /// Same aligned, non-overlapping, two-phase discipline as frame pulls.
    /// This additive family never mutates or consumes the retained frame.
    fn mornlea_client_core_environment_pull(
        handle: ClientHandle,
        out: *mut u8,
        capacity: u32,
        required_out: *mut u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_status_pull` over `coreStatusPull` with
    /// the same pointer discipline as the world pull; the pull is
    /// non-consuming and serves bounded status and metrics records.
    fn mornlea_client_core_status_pull(
        handle: ClientHandle,
        out: *mut u8,
        capacity: u32,
        required_out: *mut u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_status_identity` over
    /// `coreStatusIdentity` with the same pointer discipline as the world
    /// pull; the pull is non-consuming and serves the producer identity
    /// record (identity header plus family descriptors).
    fn mornlea_client_core_status_identity(
        handle: ClientHandle,
        out: *mut u8,
        capacity: u32,
        required_out: *mut u32,
    ) -> Status;

    /// Mirrors `mornlea_client_core_abi_version` over `coreAbiVersion`: the
    /// packed producer identity with the ABI major in the high 32 bits and
    /// the minor in the low 32 bits; it takes no pointer arguments and
    /// cannot fail.
    fn mornlea_client_core_abi_version() -> u64;

    // Dynamic-loader entry points of the platform runtime library (libSystem
    // on macOS, libc on Linux resolve them without an explicit link
    // attribute). They serve only the production table below: the extension
    // resolves the colocated producer library at runtime instead of linking
    // it at build time, because the workspace builds from a clean checkout
    // before any producer library exists. A Windows distribution would need
    // its own loader entry points; the pilot distributes macOS and Linux.
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;
}

/// The `dladdr` result record of the platform dynamic loader, mirroring the
/// system `<dlfcn.h>` layout; only `dli_fname` (the containing image's path)
/// is consumed.
#[repr(C)]
struct DlInfo {
    dli_fname: *const c_char,
    dli_fbase: *mut c_void,
    dli_sname: *const c_char,
    dli_saddr: *const c_void,
}

/// `RTLD_NOW | RTLD_LOCAL` for the producer load: resolve every producer
/// reference eagerly (a missing engine dependency fails the load instead of a
/// later call) and keep the producer's symbols out of the global namespace so
/// they cannot collide with Godot or Py4Godot symbols. `RTLD_LOCAL` differs
/// between the supported POSIX platforms.
const RTLD_NOW: c_int = 0x2;
#[cfg(target_os = "macos")]
const RTLD_LOCAL: c_int = 0x4;
#[cfg(target_os = "linux")]
const RTLD_LOCAL: c_int = 0;

/// The file name of the producer library as materialized beside this
/// extension by `scripts/godot/build-core.sh`.
#[cfg(target_os = "macos")]
const PRODUCER_LIBRARY_NAME: &str = "libmornlea_client_core.dylib";
#[cfg(target_os = "linux")]
const PRODUCER_LIBRARY_NAME: &str = "libmornlea_client_core.so";

/// A function whose address anchors `dladdr` to this extension image so the
/// producer library can be resolved relative to the extension's own
/// directory (the colocated-distribution contract). Never called.
#[inline(never)]
fn extension_image_anchor() {}

#[path = "client_core/rust_core.rs"]
pub mod rust_core;

#[path = "client_core/core_calls.rs"]
mod core_calls;
pub(crate) use core_calls::*;

#[path = "client_core/producer.rs"]
mod producer;
#[cfg(test)]
pub(super) use producer::{ProducerCore, ProducerVTable};
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use producer::{ProducerLoadFailure, producer_identity, production_core_calls};

#[cfg(test)]
#[path = "client_core/tests.rs"]
mod tests;
