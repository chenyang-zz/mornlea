use super::*;

/// The thirteen producer exports as resolved function pointers. Field types
/// are pinned against the extern declarations by a source test; the field
/// order follows [`EXPORT_SYMBOLS`].
#[derive(Clone, Copy)]
pub(crate) struct ProducerVTable {
    pub(super) create: unsafe extern "C" fn(u32, u32, *const u64, u32, *mut ClientHandle) -> Status,
    pub(super) destroy: unsafe extern "C" fn(ClientHandle) -> Status,
    pub(super) connect_begin: unsafe extern "C" fn(ClientHandle, *const u8, u32) -> Status,
    pub(super) connect_poll: unsafe extern "C" fn(ClientHandle, *mut u32) -> Status,
    pub(super) disconnect: unsafe extern "C" fn(ClientHandle) -> Status,
    pub(super) submit_input: unsafe extern "C" fn(ClientHandle, *const u8, u32) -> Status,
    pub(super) step: unsafe extern "C" fn(ClientHandle, *const u8, u32) -> Status,
    pub(super) world_pull: unsafe extern "C" fn(ClientHandle, *mut u8, u32, *mut u32) -> Status,
    pub(super) frame_pull: unsafe extern "C" fn(ClientHandle, *mut u8, u32, *mut u32) -> Status,
    pub(super) environment_pull:
        unsafe extern "C" fn(ClientHandle, *mut u8, u32, *mut u32) -> Status,
    pub(super) status_pull: unsafe extern "C" fn(ClientHandle, *mut u8, u32, *mut u32) -> Status,
    pub(super) status_identity:
        unsafe extern "C" fn(ClientHandle, *mut u8, u32, *mut u32) -> Status,
    pub(super) abi_version: unsafe extern "C" fn() -> u64,
}

/// Why the producer table is unavailable. Kept `Copy` so the cached load
/// result can carry the reason without allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProducerLoadFailure {
    /// This extension's own image directory could not be resolved.
    ImageUnknown,
    /// The producer library is not present beside this extension.
    LibraryAbsent,
    /// A producer export symbol is missing from the loaded library.
    SymbolMissing,
    /// The loaded producer carries a different ABI major.
    MajorMismatch { found: u32 },
    /// The cargo-test configuration never loads the producer library.
    TestBinary,
}

impl ProducerLoadFailure {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::ImageUnknown => "extension image directory is unknown",
            Self::LibraryAbsent => "producer library is absent beside the extension",
            Self::SymbolMissing => "producer export symbol is missing",
            Self::MajorMismatch { .. } => "producer ABI major does not match the pinned ABI",
            Self::TestBinary => "test builds never load the producer library",
        }
    }
}

/// The cached one-shot producer load.
#[derive(Clone, Copy)]
enum ProducerTable {
    Ready {
        vtable: ProducerVTable,
        packed_version: u64,
    },
    Failed(ProducerLoadFailure),
}

static PRODUCER_TABLE: OnceLock<ProducerTable> = OnceLock::new();

/// The producer identity for the Godot-visible availability report: the
/// packed version on success, or the load failure reason.
pub(crate) struct ProducerIdentity {
    pub(crate) packed_version: Option<u64>,
    pub(crate) failure: Option<ProducerLoadFailure>,
}

pub(crate) fn producer_identity() -> ProducerIdentity {
    match producer_table() {
        ProducerTable::Ready { packed_version, .. } => ProducerIdentity {
            packed_version: Some(packed_version),
            failure: None,
        },
        ProducerTable::Failed(failure) => ProducerIdentity {
            packed_version: None,
            failure: Some(failure),
        },
    }
}

fn producer_table() -> ProducerTable {
    *PRODUCER_TABLE.get_or_init(load_producer_table)
}

/// Resolve the colocated producer library once and verify its ABI major.
/// The opened image stays loaded for the process lifetime by design: Godot
/// extensions are never unloaded mid-run, `dlclose` would invalidate every
/// vtable pointer still held by live bridge sessions, and a hot-reloaded
/// extension image gets fresh statics and its own `dlopen` reference.
fn load_producer_table() -> ProducerTable {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let Some(directory) = extension_directory() else {
        return ProducerTable::Failed(ProducerLoadFailure::ImageUnknown);
    };
    let mut path_bytes = directory.into_os_string().into_vec();
    path_bytes.push(b'/');
    path_bytes.extend_from_slice(PRODUCER_LIBRARY_NAME.as_bytes());
    path_bytes.push(0);
    let library_path = std::ffi::OsString::from_vec(path_bytes);
    // Safety: `library_path` is NUL-terminated by construction and `dlopen`
    // only reads it.
    let handle = unsafe {
        dlopen(
            library_path.as_bytes().as_ptr().cast::<c_char>(),
            RTLD_NOW | RTLD_LOCAL,
        )
    };
    if handle.is_null() {
        return ProducerTable::Failed(ProducerLoadFailure::LibraryAbsent);
    }
    macro_rules! symbol {
        ($name:literal) => {{
            let bytes = concat!($name, "\0");
            // Safety: the name is a static NUL-terminated string and `handle`
            // is a live `dlopen` result. The transmute reinterprets the
            // resolved address as the function pointer type pinned against
            // the extern declarations.
            let address = unsafe { dlsym(handle, bytes.as_ptr().cast::<c_char>()) };
            if address.is_null() {
                return ProducerTable::Failed(ProducerLoadFailure::SymbolMissing);
            }
            unsafe { core::mem::transmute::<*mut c_void, _>(address) }
        }};
    }
    // The transmute target inside `symbol!` is inferred from the vtable
    // field the result initializes, and the signature pin ties every field
    // to its pinned declaration, so an explicit annotation would only
    // duplicate the type text.
    #[allow(clippy::missing_transmute_annotations)]
    let vtable = ProducerVTable {
        create: symbol!("mornlea_client_core_create"),
        destroy: symbol!("mornlea_client_core_destroy"),
        connect_begin: symbol!("mornlea_client_core_connect_begin"),
        connect_poll: symbol!("mornlea_client_core_connect_poll"),
        disconnect: symbol!("mornlea_client_core_disconnect"),
        submit_input: symbol!("mornlea_client_core_submit_input"),
        step: symbol!("mornlea_client_core_step"),
        world_pull: symbol!("mornlea_client_core_world_pull"),
        frame_pull: symbol!("mornlea_client_core_frame_pull"),
        environment_pull: symbol!("mornlea_client_core_environment_pull"),
        status_pull: symbol!("mornlea_client_core_status_pull"),
        status_identity: symbol!("mornlea_client_core_status_identity"),
        abi_version: symbol!("mornlea_client_core_abi_version"),
    };
    // Safety: the resolved symbol takes no arguments and returns a word.
    let packed_version = unsafe { (vtable.abi_version)() };
    let found_major = (packed_version >> 32) as u32;
    if found_major != abi::ABI_MAJOR {
        return ProducerTable::Failed(ProducerLoadFailure::MajorMismatch { found: found_major });
    }
    ProducerTable::Ready {
        vtable,
        packed_version,
    }
}

/// The directory of this extension's own image, resolved through `dladdr` on
/// a module-local anchor function.
fn extension_directory() -> Option<std::path::PathBuf> {
    let mut info = DlInfo {
        dli_fname: core::ptr::null(),
        dli_fbase: core::ptr::null_mut(),
        dli_sname: core::ptr::null(),
        dli_saddr: core::ptr::null(),
    };
    // Safety: `DlInfo` is the platform `Dl_info` layout and `dladdr` only
    // writes into it for a valid in-image address.
    let found = unsafe { dladdr(extension_image_anchor as *const c_void, &mut info) };
    if found == 0 || info.dli_fname.is_null() {
        return None;
    }
    // Safety: `dli_fname` is a NUL-terminated path owned by the loader for
    // the lifetime of the image.
    let file_name = unsafe { core::ffi::CStr::from_ptr(info.dli_fname) };
    use std::os::unix::ffi::OsStrExt;
    let path = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(file_name.to_bytes()));
    path.parent().map(std::path::Path::to_path_buf)
}

/// The production [`CoreCalls`] table over the dynamically resolved producer
/// exports. Every method owns its aligned input buffers and copies pull
/// results out of the aligned scratch before returning.
pub(crate) struct ProducerCore {
    pub(super) vtable: ProducerVTable,
}

/// The [`CoreCalls`] table used when no producer library could be loaded:
/// every call reports the internal status word (the obligation baseline for
/// a producer-side failure with no narrower classification), so a session
/// never retains partial state behind an absent producer.
struct UnavailableCore {
    failure: ProducerLoadFailure,
}

impl CoreCalls for ProducerCore {
    fn abi_version(&self) -> Option<u64> {
        // Safety: the resolved symbol takes no arguments and returns a word.
        Some(unsafe { (self.vtable.abi_version)() })
    }

    fn create_session(
        &self,
        abi_major: u32,
        abi_minor: u32,
        requested_families: &[u64],
    ) -> Result<ClientHandle, u32> {
        let count = u32::try_from(requested_families.len()).unwrap_or(u32::MAX);
        let requested = if requested_families.is_empty() {
            // The bridge always requests the full pilot family set, so this
            // branch is a defensive guard making the empty-slice case total.
            // An empty slice owns no allocation, and `as_ptr` would yield a
            // dangling aligned address (8) — the same Go stack-scan hazard as
            // the pull path (see `pull_via`): the producer's cgo boundary
            // stores the pointer in Go pointer-typed stack variables, and the
            // Go runtime aborts on addresses below its minimum legal pointer
            // (4096). The producer rejects a zero count before reading the
            // pointer, so null preserves the outcome.
            core::ptr::null()
        } else {
            requested_families.as_ptr()
        };
        let mut out_handle = ClientHandle::from_word(0);
        // Safety: `requested_families` is a live u64 slice for the duration
        // of the synchronous call, and `out_handle` is a live out-parameter.
        let status = unsafe {
            (self.vtable.create)(abi_major, abi_minor, requested, count, &mut out_handle)
        };
        if status.is_ok() {
            Ok(out_handle)
        } else {
            Err(status.as_word())
        }
    }

    fn destroy_session(&self, handle: ClientHandle) -> u32 {
        // Safety: the handle value is a plain word passed by copy.
        unsafe { (self.vtable.destroy)(handle).as_word() }
    }

    fn connect_begin(&self, handle: ClientHandle, address: &[u8]) -> u32 {
        if address.is_empty() {
            // The producer rejects a zero-length address on its length before
            // reading any pointer, but its cgo boundary still stores the
            // pointer in Go pointer-typed stack variables, and an empty
            // `AlignedBytes` owns no allocation, so `as_mut_ptr` would cross
            // the dangling aligned address (8) — the same Go stack-scan
            // hazard as the pull path (see `pull_via`), where the runtime
            // aborts on addresses below its minimum legal pointer (4096).
            // Null is the one placeholder the boundary always tolerates.
            return unsafe { (self.vtable.connect_begin)(handle, core::ptr::null(), 0).as_word() };
        }
        let mut buffer = AlignedBytes::from_bytes(address);
        // Safety: the aligned buffer is live for the synchronous call and the
        // producer copies the bytes without retaining the pointer.
        unsafe { (self.vtable.connect_begin)(handle, buffer.as_mut_ptr(), buffer.len()).as_word() }
    }

    fn connect_poll(&self, handle: ClientHandle) -> Result<u32, u32> {
        let mut phase = 0u32;
        // Safety: `phase` is a live out-parameter for the synchronous call.
        let status = unsafe { (self.vtable.connect_poll)(handle, &mut phase) };
        if status.is_ok() {
            Ok(phase)
        } else {
            Err(status.as_word())
        }
    }

    fn disconnect_session(&self, handle: ClientHandle) -> u32 {
        // Safety: the handle value is a plain word passed by copy.
        unsafe { (self.vtable.disconnect)(handle).as_word() }
    }

    fn submit_input(&self, handle: ClientHandle, batch: &[u8]) -> u32 {
        if batch.is_empty() {
            // The producer rejects a zero-length batch on its length before
            // reading any pointer, but its cgo boundary still stores the
            // pointer in Go pointer-typed stack variables, and an empty
            // `AlignedBytes` owns no allocation, so `as_mut_ptr` would cross
            // the dangling aligned address (8) — the same Go stack-scan
            // hazard as the pull path (see `pull_via`), where the runtime
            // aborts on addresses below its minimum legal pointer (4096).
            // Null is the one placeholder the boundary always tolerates.
            return unsafe { (self.vtable.submit_input)(handle, core::ptr::null(), 0).as_word() };
        }
        let mut buffer = AlignedBytes::from_bytes(batch);
        // Safety: the aligned buffer is live for the synchronous call and the
        // producer copies the batch without retaining the pointer.
        unsafe { (self.vtable.submit_input)(handle, buffer.as_mut_ptr(), buffer.len()).as_word() }
    }

    fn step(&self, handle: ClientHandle, request: &[u8; abi::STEP_REQUEST_BYTES]) -> u32 {
        let mut buffer = AlignedBytes::from_bytes(request);
        // Safety: the aligned buffer is live for the synchronous call and the
        // producer copies the record without retaining the pointer.
        unsafe { (self.vtable.step)(handle, buffer.as_mut_ptr(), buffer.len()).as_word() }
    }

    fn world_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.pull_via(
            // Safety: the resolved export copies synchronously through the
            // pointers `pull_via` owns for the call's duration.
            |core, out, capacity, required| unsafe {
                (core.vtable.world_pull)(handle, out, capacity, required)
            },
            buffer,
        )
    }

    fn frame_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.pull_via(
            // Safety: see `world_pull`.
            |core, out, capacity, required| unsafe {
                (core.vtable.frame_pull)(handle, out, capacity, required)
            },
            buffer,
        )
    }

    fn environment_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.pull_via(
            // Safety: `pull_via` owns valid aligned buffers and the size word
            // for this synchronous call, including null for capacity queries.
            |core, out, capacity, required| unsafe {
                (core.vtable.environment_pull)(handle, out, capacity, required)
            },
            buffer,
        )
    }

    fn status_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.pull_via(
            // Safety: see `world_pull`.
            |core, out, capacity, required| unsafe {
                (core.vtable.status_pull)(handle, out, capacity, required)
            },
            buffer,
        )
    }

    fn identity_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.pull_via(
            // Safety: see `world_pull`.
            |core, out, capacity, required| unsafe {
                (core.vtable.status_identity)(handle, out, capacity, required)
            },
            buffer,
        )
    }
}

impl ProducerCore {
    /// One pull call with the size out-parameter owned here. A zero-capacity
    /// query passes a null `out` pointer: the producer's pointer discipline
    /// only requires `out` for a positive capacity, and null is the one
    /// placeholder its Go runtime always tolerates (see the empty-buffer
    /// branch below).
    pub(super) fn pull_via(
        &self,
        call: impl FnOnce(&Self, *mut u8, u32, *mut u32) -> Status,
        buffer: &mut [u8],
    ) -> PullOutcome {
        let mut required = 0u32;
        let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let out = if buffer.is_empty() {
            // A zero-capacity query reads no buffer byte, but the producer's
            // cgo boundary still stores `out` in Go pointer-typed stack
            // variables while the call runs, and the Go runtime's stack scan
            // aborts the whole process when a pointer-typed slot holds any
            // address below its minimum legal pointer (4096) — even one the
            // call never dereferences. A non-null placeholder such as
            // `NonNull::<u8>::dangling()` (address 1) is therefore a latent
            // crash; null is accepted by every pull export at capacity zero.
            core::ptr::null_mut()
        } else {
            buffer.as_mut_ptr()
        };
        let status = call(self, out, capacity, &mut required);
        if status.is_ok() {
            PullOutcome::Complete { written: capacity }
        } else if status.as_word() == abi::STATUS_INSUFFICIENT_CAPACITY {
            PullOutcome::Capacity { required }
        } else {
            PullOutcome::Status(status.as_word())
        }
    }
}

impl CoreCalls for UnavailableCore {
    fn abi_version(&self) -> Option<u64> {
        None
    }

    fn create_session(
        &self,
        _abi_major: u32,
        _abi_minor: u32,
        _requested_families: &[u64],
    ) -> Result<ClientHandle, u32> {
        Err(abi::STATUS_INTERNAL)
    }

    fn destroy_session(&self, _handle: ClientHandle) -> u32 {
        abi::STATUS_INTERNAL
    }

    fn connect_begin(&self, _handle: ClientHandle, _address: &[u8]) -> u32 {
        abi::STATUS_INTERNAL
    }

    fn connect_poll(&self, _handle: ClientHandle) -> Result<u32, u32> {
        Err(abi::STATUS_INTERNAL)
    }

    fn disconnect_session(&self, _handle: ClientHandle) -> u32 {
        abi::STATUS_INTERNAL
    }

    fn submit_input(&self, _handle: ClientHandle, _batch: &[u8]) -> u32 {
        abi::STATUS_INTERNAL
    }

    fn step(&self, _handle: ClientHandle, _request: &[u8; abi::STEP_REQUEST_BYTES]) -> u32 {
        abi::STATUS_INTERNAL
    }

    fn world_pull(&self, _handle: ClientHandle, _buffer: &mut [u8]) -> PullOutcome {
        PullOutcome::Status(abi::STATUS_INTERNAL)
    }

    fn frame_pull(&self, _handle: ClientHandle, _buffer: &mut [u8]) -> PullOutcome {
        PullOutcome::Status(abi::STATUS_INTERNAL)
    }

    fn status_pull(&self, _handle: ClientHandle, _buffer: &mut [u8]) -> PullOutcome {
        PullOutcome::Status(abi::STATUS_INTERNAL)
    }

    fn identity_pull(&self, _handle: ClientHandle, _buffer: &mut [u8]) -> PullOutcome {
        PullOutcome::Status(abi::STATUS_INTERNAL)
    }
}

/// The production core-call table for new bridge sessions. Outside tests it
/// wires the dynamically resolved producer exports (or the fail-closed
/// unavailable table when the library could not be loaded); in cargo tests it
/// stays the unavailable table because no test may load the producer
/// artifact.
#[cfg(not(test))]
pub(crate) fn production_core_calls() -> Box<dyn CoreCalls> {
    match producer_table() {
        ProducerTable::Ready { vtable, .. } => Box::new(ProducerCore { vtable }),
        ProducerTable::Failed(failure) => Box::new(UnavailableCore { failure }),
    }
}

#[cfg(test)]
pub(crate) fn production_core_calls() -> Box<dyn CoreCalls> {
    Box::new(UnavailableCore {
        failure: ProducerLoadFailure::TestBinary,
    })
}
