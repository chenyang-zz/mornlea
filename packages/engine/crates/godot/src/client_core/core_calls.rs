use super::*;

/// One pull outcome of a single producer pull call, mapped from the raw
/// status word: the two-phase capacity signal and the completed write carry
/// their sizes, every other word (including out-of-range producer drift)
/// stays a raw word so the consumer-side classification owns the reaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PullOutcome {
    /// `STATUS_OK`; `written` is the byte count the producer committed to the
    /// caller's buffer.
    Complete { written: u32 },
    /// `STATUS_INSUFFICIENT_CAPACITY`; nothing was written and `required`
    /// names the exact byte count of the current record.
    Capacity { required: u32 },
    /// Any other (possibly undefined) status word.
    Status(u32),
}

/// The four pull families of the producer surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PullFamily {
    /// Confirmed Go-derived lighting tied to the retained frame identity.
    Environment,
    /// Consuming drain of the retained world batch.
    World,
    /// Non-consuming per-step frame snapshot.
    Frame,
    /// Non-consuming status and metrics record set.
    Status,
    /// Non-consuming producer identity record.
    Identity,
}

impl PullFamily {
    pub(crate) fn pull(
        self,
        calls: &dyn CoreCalls,
        handle: ClientHandle,
        buffer: &mut [u8],
    ) -> PullOutcome {
        match self {
            Self::Environment => calls.environment_pull(handle, buffer),
            Self::World => calls.world_pull(handle, buffer),
            Self::Frame => calls.frame_pull(handle, buffer),
            Self::Status => calls.status_pull(handle, buffer),
            Self::Identity => calls.identity_pull(handle, buffer),
        }
    }
}

/// The core-call seam: every bridge lifecycle operation goes through this
/// trait with typed, pointer-free arguments, so the bridge never sees a raw
/// pointer or a retained native buffer. Production wires the dynamically
/// resolved producer table; bridge lifecycle tests script the same surface
/// with producer-vocabulary statuses. Every method is panic-free on caller
/// data and returns raw status words (`u32`) so undefined producer words
/// surface unchanged instead of panicking a classification.
pub(crate) trait CoreCalls {
    /// Added environment projection; old scripted cores fail closed by default.
    fn environment_pull(&self, _handle: ClientHandle, _buffer: &mut [u8]) -> PullOutcome {
        PullOutcome::Status(abi::STATUS_INVALID_STATE)
    }
    /// The producer's packed ABI version (`major << 32 | minor`), or `None`
    /// when this table cannot reach a producer at all.
    fn abi_version(&self) -> Option<u64>;

    /// `mornlea_client_core_create` with its request words owned by the
    /// implementation. Each word packs a family identifier in the low 32
    /// bits and the requested family contract version in the high 32 bits.
    fn create_session(
        &self,
        abi_major: u32,
        abi_minor: u32,
        requested_families: &[u64],
    ) -> Result<ClientHandle, u32>;

    /// `mornlea_client_core_destroy`; idempotent for a handle the producer
    /// issued.
    fn destroy_session(&self, handle: ClientHandle) -> u32;

    /// `mornlea_client_core_connect_begin`; the address bytes are copied by
    /// the implementation and never retained.
    fn connect_begin(&self, handle: ClientHandle, address: &[u8]) -> u32;

    /// `mornlea_client_core_connect_poll`; the phase word on success, the
    /// status word otherwise.
    fn connect_poll(&self, handle: ClientHandle) -> Result<u32, u32>;

    /// `mornlea_client_core_disconnect`.
    fn disconnect_session(&self, handle: ClientHandle) -> u32;

    /// `mornlea_client_core_submit_input`; the batch bytes are copied by the
    /// implementation and never retained.
    fn submit_input(&self, handle: ClientHandle, batch: &[u8]) -> u32;

    /// `mornlea_client_core_step`; the frozen request record is copied by the
    /// implementation and never retained.
    fn step(&self, handle: ClientHandle, request: &[u8; abi::STEP_REQUEST_BYTES]) -> u32;

    /// `mornlea_client_core_world_pull`.
    fn world_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome;

    /// `mornlea_client_core_frame_pull`.
    fn frame_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome;

    /// `mornlea_client_core_status_pull`.
    fn status_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome;

    /// `mornlea_client_core_status_identity`.
    fn identity_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome;
}

/// Encode the frozen step-family request record (wire bytes read "MCS1"):
/// magic, layout version, little-endian elapsed nanoseconds, and the two
/// little-endian budgets. The producer owns every domain check; this encoder
/// only lays out the pinned record.
pub(crate) fn encode_step_request(
    elapsed_ns: u64,
    message_budget: u32,
    mesh_budget: u32,
) -> [u8; abi::STEP_REQUEST_BYTES] {
    let mut record = [0u8; abi::STEP_REQUEST_BYTES];
    record[0..4].copy_from_slice(&abi::MAGIC_STEP.to_le_bytes());
    record[4..8].copy_from_slice(&abi::STEP_VERSION.to_le_bytes());
    record[8..16].copy_from_slice(&elapsed_ns.to_le_bytes());
    record[16..20].copy_from_slice(&message_budget.to_le_bytes());
    record[20..24].copy_from_slice(&mesh_budget.to_le_bytes());
    record
}

/// An 8-byte-aligned byte buffer backed by `u64` words: every record buffer
/// handed to the producer must carry the ABI alignment, and `Vec<u8>` does
/// not guarantee it. The default value holds no allocation; callers either
/// fill it from bytes (input paths) or grow it to a declared span (the
/// reusable pull buffers of `crate::pull_buffers`).
#[derive(Default)]
pub(crate) struct AlignedBytes {
    words: Vec<u64>,
    length: usize,
}

impl AlignedBytes {
    pub(in crate::client_core) fn from_bytes(bytes: &[u8]) -> Self {
        let mut words = vec![0u64; bytes.len().div_ceil(size_of::<u64>())];
        // Safety: `words` is a live `u64` allocation of at least `bytes.len()`
        // bytes, and only this module constructs the aligned view.
        let view = unsafe {
            core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), bytes.len())
        };
        view.copy_from_slice(bytes);
        Self {
            words,
            length: bytes.len(),
        }
    }

    pub(in crate::client_core) fn as_mut_ptr(&mut self) -> *mut u8 {
        self.words.as_mut_ptr().cast::<u8>()
    }

    pub(in crate::client_core) fn len(&self) -> u32 {
        u32::try_from(self.length).unwrap_or(u32::MAX)
    }

    /// Copy out the first `length` bytes as an owned vector, leaving no view
    /// into the aligned backing alive.
    pub(crate) fn to_owned_prefix(&self, length: usize) -> Vec<u8> {
        let count = length.min(self.length);
        let mut result = vec![0u8; count];
        // Safety: read-only access inside the live `words` allocation.
        let view =
            unsafe { core::slice::from_raw_parts(self.words.as_ptr().cast::<u8>(), self.length) };
        result.copy_from_slice(&view[..count]);
        result
    }

    /// Set the exact-write span to `required` bytes, growing the backing to
    /// the requirement at word granularity when capacity is insufficient and
    /// never shrinking it (the largest span ever served defines the
    /// steady-state footprint). Returns whether the backing grew.
    pub(crate) fn reserve_span(&mut self, required: usize) -> bool {
        let needed_words = required.div_ceil(size_of::<u64>());
        if needed_words > self.words.len() {
            self.words.resize(needed_words, 0);
            self.length = required;
            true
        } else {
            self.length = required;
            false
        }
    }

    /// Run `call` with the writable byte view of the current span. The view
    /// exists only inside the call, so no aliasing outlives the producer's
    /// synchronous copy.
    pub(crate) fn with_span_view<R>(&mut self, call: impl FnOnce(&mut [u8]) -> R) -> R {
        debug_assert!(self.length <= self.words.len() * size_of::<u64>());
        // Safety: the view stays inside the live `words` allocation, the
        // span invariant is maintained by `reserve_span` and `from_bytes`,
        // and the confined view cannot outlive this call.
        let view = unsafe { core::slice::from_raw_parts_mut(self.as_mut_ptr(), self.length) };
        call(view)
    }

    /// Read one little-endian `u64` at byte `offset` of the current span
    /// without constructing a view; the header decoders read a handful of
    /// fixed offsets only.
    pub(crate) fn le_u64_at(&self, offset: usize) -> u64 {
        debug_assert!(offset + size_of::<u64>() <= self.length);
        let mut value = 0u64;
        for index in 0..size_of::<u64>() {
            let byte_index = offset + index;
            let word = self.words[byte_index / size_of::<u64>()];
            let shift = (byte_index % size_of::<u64>()) * 8;
            value |= u64::from((word >> shift) as u8) << (index * 8);
        }
        value
    }

    /// Test-only byte capacity of the backing (word granularity).
    #[cfg(test)]
    pub(crate) fn capacity_bytes(&self) -> usize {
        self.words.len() * size_of::<u64>()
    }
}
