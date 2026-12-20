use super::{BridgeSession, GODOT_API_MAJOR, GODOT_API_MINOR, GODOT_RUST_VERSION};
use crate::abi::{
    self, ABI_MAJOR, ABI_MINOR, STATUS_ABI_MISMATCH, STATUS_INPUT_REJECTED,
    STATUS_INSUFFICIENT_CAPACITY, STATUS_INTERNAL, STATUS_INVALID_HANDLE, STATUS_INVALID_STATE,
    STATUS_OK,
};
use crate::client_core::{
    ClientHandle, CoreCalls, PullFamily, PullOutcome, encode_step_request, production_core_calls,
};
use crate::feature_negotiation::PILOT_FAMILIES;
use crate::status_decode::{TypedStatus, test_status_record};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn bridge_identity_matches_pinned_dependencies() {
    assert_eq!((i64::from(ABI_MAJOR), i64::from(ABI_MINOR)), (1, 1));
    assert_eq!((GODOT_API_MAJOR, GODOT_API_MINOR), (4, 7));
    assert_eq!(GODOT_RUST_VERSION, "0.5.5");
}

/// The mutable half of the scripted core-call table.
struct ScriptState {
    next_handle_word: u64,
    live: Vec<ClientHandle>,
    retired: Vec<ClientHandle>,
    create_status: u32,
    connect_status: u32,
    poll_result: Result<u32, u32>,
    submit_status: u32,
    step_status: u32,
    pull_outcomes: std::collections::VecDeque<PullOutcome>,
    pull_bytes: Vec<u8>,
    create_requests: Vec<(u32, u32, Vec<u64>)>,
    connect_addresses: Vec<Vec<u8>>,
    submitted_batches: Vec<Vec<u8>>,
    step_requests: Vec<[u8; abi::STEP_REQUEST_BYTES]>,
    destroy_calls: usize,
    pull_calls: usize,
    poll_calls: usize,
    pull_views: Vec<(usize, usize)>,
}

/// A scripted core-call table shared with the test through an `Rc`, so the
/// bridge can own its boxed copy while the test keeps inspecting and
/// scripting the same state. It mirrors the producer's handle vocabulary
/// exactly (live handle, retired tombstone with idempotent destroy,
/// anything else invalid) while each family call is scripted by the test.
#[derive(Clone)]
struct ScriptedCore {
    state: Rc<RefCell<ScriptState>>,
}

impl ScriptedCore {
    fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(ScriptState {
                next_handle_word: 1,
                live: Vec::new(),
                retired: Vec::new(),
                create_status: STATUS_OK,
                connect_status: STATUS_OK,
                poll_result: Ok(1),
                submit_status: STATUS_INVALID_STATE,
                step_status: STATUS_INVALID_STATE,
                pull_outcomes: std::collections::VecDeque::new(),
                pull_bytes: Vec::new(),
                create_requests: Vec::new(),
                connect_addresses: Vec::new(),
                submitted_batches: Vec::new(),
                step_requests: Vec::new(),
                destroy_calls: 0,
                pull_calls: 0,
                poll_calls: 0,
                pull_views: Vec::new(),
            })),
        }
    }

    fn state(&self) -> std::cell::RefMut<'_, ScriptState> {
        self.state.borrow_mut()
    }

    fn script_pulls(&self, outcomes: &[PullOutcome], bytes: &[u8]) {
        let mut state = self.state();
        state.pull_outcomes = outcomes.iter().copied().collect();
        state.pull_bytes = bytes.to_vec();
    }
}

impl CoreCalls for ScriptedCore {
    fn abi_version(&self) -> Option<u64> {
        Some((u64::from(ABI_MAJOR) << 32) | u64::from(ABI_MINOR))
    }

    fn create_session(
        &self,
        abi_major: u32,
        abi_minor: u32,
        requested_families: &[u64],
    ) -> Result<ClientHandle, u32> {
        let mut state = self.state();
        state
            .create_requests
            .push((abi_major, abi_minor, requested_families.to_vec()));
        if state.create_status != STATUS_OK {
            return Err(state.create_status);
        }
        let handle = ClientHandle::from_word(state.next_handle_word);
        state.next_handle_word += 1;
        state.live.push(handle);
        Ok(handle)
    }

    fn destroy_session(&self, handle: ClientHandle) -> u32 {
        let mut state = self.state();
        state.destroy_calls += 1;
        if let Some(index) = state.live.iter().position(|live| *live == handle) {
            state.live.remove(index);
            state.retired.push(handle);
            return STATUS_OK;
        }
        if state.retired.contains(&handle) {
            return STATUS_OK;
        }
        STATUS_INVALID_HANDLE
    }

    fn connect_begin(&self, handle: ClientHandle, address: &[u8]) -> u32 {
        let mut state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return status;
        }
        state.connect_addresses.push(address.to_vec());
        state.connect_status
    }

    fn connect_poll(&self, handle: ClientHandle) -> Result<u32, u32> {
        let mut state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return Err(status);
        }
        state.poll_calls += 1;
        state.poll_result
    }

    fn disconnect_session(&self, handle: ClientHandle) -> u32 {
        let state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return status;
        }
        STATUS_OK
    }

    fn submit_input(&self, handle: ClientHandle, batch: &[u8]) -> u32 {
        let mut state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return status;
        }
        state.submitted_batches.push(batch.to_vec());
        state.submit_status
    }

    fn step(&self, handle: ClientHandle, request: &[u8; abi::STEP_REQUEST_BYTES]) -> u32 {
        let mut state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return status;
        }
        state.step_requests.push(*request);
        state.step_status
    }

    fn world_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.scripted_pull(handle, buffer)
    }

    fn frame_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.scripted_pull(handle, buffer)
    }

    fn status_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.scripted_pull(handle, buffer)
    }

    fn identity_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        self.scripted_pull(handle, buffer)
    }
}

impl ScriptedCore {
    /// The scripted primitive pull shared by every family: pop the next
    /// scripted outcome, record the caller buffer's address and span (the
    /// reuse-accounting evidence for the buffer tests), and fill the
    /// caller buffer from the scripted bytes on a completed write.
    fn scripted_pull(&self, handle: ClientHandle, buffer: &mut [u8]) -> PullOutcome {
        let mut state = self.state();
        if let Some(status) = require_live(&state, handle) {
            return PullOutcome::Status(status);
        }
        state.pull_calls += 1;
        state
            .pull_views
            .push((buffer.as_ptr() as usize, buffer.len()));
        let outcome = state
            .pull_outcomes
            .pop_front()
            .unwrap_or(PullOutcome::Status(STATUS_INTERNAL));
        if let PullOutcome::Complete { written } = outcome {
            for index in 0..buffer.len().min(written as usize) {
                buffer[index] = state.pull_bytes.get(index).copied().unwrap_or(0);
            }
        }
        outcome
    }
}

/// The producer's handle ruling as a helper: a retired tombstone reports
/// invalid state, an unknown value invalid handle, and a live handle
/// nothing.
fn require_live(state: &ScriptState, handle: ClientHandle) -> Option<u32> {
    if state.retired.contains(&handle) {
        return Some(STATUS_INVALID_STATE);
    }
    if !state.live.contains(&handle) {
        return Some(STATUS_INVALID_HANDLE);
    }
    None
}

/// A bridge session over a scripted table, with the table handle kept for
/// scripting and inspection.
fn scripted_session() -> (BridgeSession, ScriptedCore) {
    let core = ScriptedCore::new();
    let session = BridgeSession::new(Box::new(core.clone()));
    (session, core)
}

#[test]
fn bridge_lifecycle_unavailable_production_table_fails_closed() {
    // The cargo-test production wiring is the fail-closed unavailable
    // table (no test may load the producer library), so creation reports
    // the internal word and no handle ever exists: every later call stays
    // the local invalid state and close stays clean.
    let mut session = BridgeSession::new(production_core_calls());
    assert_eq!(session.create(), STATUS_INTERNAL);
    assert_eq!(session.poll(), (STATUS_INVALID_STATE, 0));
    assert_eq!(session.connect("127.0.0.1:9"), STATUS_INVALID_STATE);
    assert_eq!(session.submit(&[]), STATUS_INVALID_STATE);
    assert_eq!(session.step(0, 0, 0), STATUS_INVALID_STATE);
    assert_eq!(session.pull(PullFamily::World), Err(STATUS_INVALID_STATE));
    assert_eq!(session.status_typed(), Err(STATUS_INVALID_STATE));
    assert_eq!(session.close(), STATUS_OK);
}

#[test]
fn bridge_lifecycle_offline_sequence_closes_idempotently() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    // Offline states: a connecting-or-idle session rejects submission and
    // stepping with the producer's invalid-state word.
    assert_eq!(session.poll(), (STATUS_OK, 1));
    assert_eq!(
        session.submit(&[77, 67, 78, 49, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        STATUS_INVALID_STATE
    );
    assert_eq!(session.step(16_666_667, 64, 32), STATUS_INVALID_STATE);
    assert_eq!(session.close(), STATUS_OK);
    assert_eq!(session.close(), STATUS_OK);
    // The second close is a no-op: exactly one producer destroy ran.
    assert_eq!(core.state().destroy_calls, 1);
}

#[test]
fn bridge_lifecycle_drop_after_close_and_drop_live_both_destroy_once() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    assert_eq!(session.close(), STATUS_OK);
    drop(session);
    assert_eq!(core.state().destroy_calls, 1);

    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    drop(session);
    assert_eq!(core.state().destroy_calls, 1);
}

#[test]
fn bridge_lifecycle_failed_create_keeps_no_handle_and_closes_cleanly() {
    let (mut session, core) = scripted_session();
    core.state().create_status = STATUS_ABI_MISMATCH;
    assert_eq!(session.create(), STATUS_ABI_MISMATCH);
    core.state().create_status = STATUS_INPUT_REJECTED;
    assert_eq!(session.create(), STATUS_INPUT_REJECTED);
    // Close after a failed create must not destroy a handle that was never
    // issued.
    assert_eq!(session.close(), STATUS_OK);
    assert_eq!(core.state().destroy_calls, 0);
}

#[test]
fn bridge_lifecycle_second_create_is_rejected_and_keeps_the_first_handle() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let first = core.state().live[0];
    assert_eq!(session.create(), STATUS_INVALID_STATE);
    assert_eq!(core.state().create_requests.len(), 1);
    assert_eq!(core.state().live, vec![first]);
}

#[test]
fn bridge_lifecycle_create_requests_the_pinned_pilot_families() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let requests = core.state().create_requests.clone();
    assert_eq!(requests.len(), 1);
    let (major, minor, words) = &requests[0];
    assert_eq!((*major, *minor), (ABI_MAJOR, ABI_MINOR));
    let pinned: Vec<u64> = PILOT_FAMILIES
        .iter()
        .map(|descriptor| (u64::from(descriptor.version) << 32) | u64::from(descriptor.family))
        .collect();
    assert_eq!(words, &pinned);
}

#[test]
fn bridge_lifecycle_destroyed_and_unknown_handles_follow_the_producer_vocabulary() {
    let core = ScriptedCore::new();
    assert_eq!(
        core.create_session(ABI_MAJOR, ABI_MINOR, &[1]),
        Ok(ClientHandle::from_word(1))
    );
    let issued = core.state().live[0];
    assert_eq!(core.destroy_session(issued), STATUS_OK);
    // Idempotent destroy of the same tombstone.
    assert_eq!(core.destroy_session(issued), STATUS_OK);
    // Every other export rejects the tombstone with invalid state.
    assert_eq!(core.connect_poll(issued), Err(STATUS_INVALID_STATE));
    assert_eq!(
        core.identity_pull(issued, &mut []),
        PullOutcome::Status(STATUS_INVALID_STATE)
    );
    // A never-issued value is invalid everywhere.
    let unknown = ClientHandle::from_word(999);
    assert_eq!(core.destroy_session(unknown), STATUS_INVALID_HANDLE);
    assert_eq!(core.connect_poll(unknown), Err(STATUS_INVALID_HANDLE));
}

#[test]
fn bridge_lifecycle_post_close_calls_stay_local() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    assert_eq!(session.close(), STATUS_OK);
    let polls = core.state().poll_calls;
    let pulls = core.state().pull_calls;
    assert_eq!(session.poll(), (STATUS_INVALID_STATE, 0));
    assert_eq!(session.pull(PullFamily::World), Err(STATUS_INVALID_STATE));
    assert_eq!(session.status_typed(), Err(STATUS_INVALID_STATE));
    assert_eq!(session.connect("127.0.0.1:9"), STATUS_INVALID_STATE);
    assert_eq!(session.submit(&[]), STATUS_INVALID_STATE);
    assert_eq!(session.step(0, 0, 0), STATUS_INVALID_STATE);
    // No producer call ran after the bridge retired its handle.
    assert_eq!(core.state().poll_calls, polls);
    assert_eq!(core.state().pull_calls, pulls);
}

#[test]
fn bridge_lifecycle_two_phase_pull_queries_then_exact_writes() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let record: Vec<u8> = (0..192u32).map(|byte| (byte % 251) as u8).collect();
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 192 },
            PullOutcome::Complete { written: 192 },
        ],
        &record,
    );
    assert_eq!(session.pull(PullFamily::Identity), Ok(record));
    assert_eq!(core.state().pull_calls, 2);
}

#[test]
fn bridge_lifecycle_pull_no_batch_returns_an_empty_owned_record() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    core.script_pulls(&[PullOutcome::Complete { written: 0 }], &[]);
    assert_eq!(session.pull(PullFamily::World), Ok(Vec::new()));
    core.script_pulls(&[PullOutcome::Complete { written: 0 }], &[]);
    assert_eq!(session.pull(PullFamily::Frame), Ok(Vec::new()));
}

#[test]
fn bridge_lifecycle_pull_retries_one_capacity_signal_then_fails_closed() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let fresh: Vec<u8> = (0..120u32).map(|byte| byte as u8).collect();
    // A batch that grew between the query and the write allows exactly one
    // retry with the fresh required size.
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 100 },
            PullOutcome::Capacity { required: 120 },
            PullOutcome::Complete { written: 120 },
        ],
        &fresh,
    );
    assert_eq!(session.pull(PullFamily::World), Ok(fresh.clone()));
    assert_eq!(core.state().pull_calls, 3);

    // A second capacity signal after the one retry is a producer
    // contradiction and fails closed with the capacity status word.
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 100 },
            PullOutcome::Capacity { required: 120 },
            PullOutcome::Capacity { required: 200 },
        ],
        &[],
    );
    assert_eq!(
        session.pull(PullFamily::World),
        Err(STATUS_INSUFFICIENT_CAPACITY)
    );

    // An error status on the write phase surfaces the raw word.
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 100 },
            PullOutcome::Status(STATUS_INTERNAL),
        ],
        &[],
    );
    assert_eq!(session.pull(PullFamily::World), Err(STATUS_INTERNAL));
}

#[test]
fn bridge_lifecycle_pull_contradictory_query_outcomes_fail_closed() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    // A completed write into a zero-capacity query and a zero required
    // size both contradict the two-phase protocol; the driver fails closed
    // instead of guessing.
    core.script_pulls(&[PullOutcome::Complete { written: 40 }], &[0; 40]);
    assert_eq!(session.pull(PullFamily::World), Err(STATUS_INTERNAL));
    core.script_pulls(&[PullOutcome::Capacity { required: 0 }], &[]);
    assert_eq!(session.pull(PullFamily::World), Err(STATUS_INTERNAL));
}

#[test]
fn bridge_lifecycle_pulled_records_are_owned_copies() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let record = vec![7u8; 64];
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 64 },
            PullOutcome::Complete { written: 64 },
        ],
        &record,
    );
    let mut pulled = session.pull(PullFamily::Frame).expect("record");
    assert_eq!(pulled, record);
    // Mutating the returned buffer must not corrupt the next pull.
    pulled.iter_mut().for_each(|byte| *byte = 0);
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 64 },
            PullOutcome::Complete { written: 64 },
        ],
        &record,
    );
    assert_eq!(session.pull(PullFamily::Frame), Ok(record));
}

#[test]
fn bridge_lifecycle_pull_without_a_session_reports_invalid_state() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.pull(PullFamily::Status), Err(STATUS_INVALID_STATE));
    assert_eq!(session.status_typed(), Err(STATUS_INVALID_STATE));
    assert_eq!(core.state().pull_calls, 0);
}

#[test]
fn bridge_lifecycle_status_typed_decodes_the_pulled_record_set() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let record = test_status_record(5, 1, 7, 900);
    core.script_pulls(
        &[
            PullOutcome::Capacity {
                required: record.len() as u32,
            },
            PullOutcome::Complete {
                written: record.len() as u32,
            },
        ],
        &record,
    );
    // One two-phase pull, then the pure Rust-side decode: Python would
    // receive the typed dictionary, never these record bytes.
    assert_eq!(
        session.status_typed(),
        Ok(TypedStatus {
            phase: 5,
            terminal_cause: 1,
            steps_completed: 7,
            messages_processed: 900,
        })
    );
    assert_eq!(core.state().pull_calls, 2);
}

#[test]
fn bridge_lifecycle_status_typed_fails_closed_on_drift_and_errors() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);

    // A record set the decoder rejects reports the internal word.
    let mut drifted = test_status_record(5, 1, 7, 900);
    drifted[0..4].copy_from_slice(&abi::MAGIC_FRAME.to_le_bytes());
    core.script_pulls(
        &[
            PullOutcome::Capacity {
                required: drifted.len() as u32,
            },
            PullOutcome::Complete {
                written: drifted.len() as u32,
            },
        ],
        &drifted,
    );
    assert_eq!(session.status_typed(), Err(STATUS_INTERNAL));

    // An empty record (a no-content producer outcome) cannot carry the
    // phase record the family always promises; it fails closed too.
    core.script_pulls(&[PullOutcome::Complete { written: 0 }], &[]);
    assert_eq!(session.status_typed(), Err(STATUS_INTERNAL));

    // A producer error word surfaces unchanged through the typed path.
    core.script_pulls(
        &[
            PullOutcome::Capacity { required: 8 },
            PullOutcome::Status(STATUS_INVALID_STATE),
        ],
        &[],
    );
    assert_eq!(session.status_typed(), Err(STATUS_INVALID_STATE));
}

#[test]
fn bridge_lifecycle_submit_and_step_pass_exact_wire_bytes() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    core.state().submit_status = STATUS_OK;
    core.state().step_status = STATUS_OK;
    let batch: Vec<u8> = (0..16u32).map(|byte| byte as u8).collect();
    assert_eq!(session.submit(&batch), STATUS_OK);
    assert_eq!(core.state().submitted_batches, vec![batch]);

    assert_eq!(session.step(16_666_667, 64, 32), STATUS_OK);
    let request = encode_step_request(16_666_667, 64, 32);
    assert_eq!(core.state().step_requests, vec![request]);
    // The frozen record: magic "MCS1", layout 1, little-endian elapsed and
    // budgets.
    assert_eq!(request[0..4], abi::MAGIC_STEP.to_le_bytes());
    assert_eq!(request[4..8], abi::STEP_VERSION.to_le_bytes());
    assert_eq!(request[8..16], 16_666_667u64.to_le_bytes());
    assert_eq!(request[16..20], 64u32.to_le_bytes());
    assert_eq!(request[20..24], 32u32.to_le_bytes());
}

#[test]
fn bridge_lifecycle_semantic_submit_encodes_the_complete_desktop_intent() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    core.state().submit_status = STATUS_OK;
    assert_eq!(
        session.submit_semantic(1, -1, true, true, false, true, false, 0.5, -0.2),
        STATUS_OK
    );
    let batch = &core.state().submitted_batches[0];
    assert_eq!(batch[0..4], abi::MAGIC_INPUT.to_le_bytes());
    assert_eq!(batch[4..8], abi::INPUT_VERSION.to_le_bytes());
    assert_eq!(u32::from_le_bytes(batch[8..12].try_into().unwrap()), 7);
    assert_eq!(u32::from_le_bytes(batch[16..20].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(batch[20..24].try_into().unwrap()), 1);
    assert_eq!(
        u32::from_le_bytes(batch[24..28].try_into().unwrap()),
        u32::MAX
    );
    assert_eq!(u32::from_le_bytes(batch[48..52].try_into().unwrap()), 3);
    assert_eq!(u32::from_le_bytes(batch[52..56].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(batch[64..68].try_into().unwrap()), 4);
    assert_eq!(u32::from_le_bytes(batch[68..72].try_into().unwrap()), 1);
    assert_eq!(
        session.submit_semantic(2, 0, false, false, false, false, false, 0.0, 0.0),
        STATUS_INPUT_REJECTED
    );
}

#[test]
fn bridge_lifecycle_connect_passes_address_bytes_and_requires_a_session() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.connect("127.0.0.1:9"), STATUS_INVALID_STATE);
    assert!(core.state().connect_addresses.is_empty());
    assert_eq!(session.create(), STATUS_OK);
    assert_eq!(session.connect("127.0.0.1:9"), STATUS_OK);
    assert_eq!(
        core.state().connect_addresses,
        vec![b"127.0.0.1:9".to_vec()]
    );
    // A producer refusal (for example a second begin on a begun session)
    // surfaces unchanged.
    core.state().connect_status = STATUS_INVALID_STATE;
    assert_eq!(session.connect("127.0.0.1:10"), STATUS_INVALID_STATE);
}

#[test]
fn bridge_lifecycle_every_status_word_maps_without_panicking() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let words = [
        STATUS_OK,
        1,
        STATUS_ABI_MISMATCH,
        STATUS_INPUT_REJECTED,
        STATUS_INSUFFICIENT_CAPACITY,
        5,
        STATUS_INVALID_STATE,
        7,
        STATUS_INTERNAL,
        9,
        10,
        11,
        100,
        u32::MAX,
    ];
    for word in words {
        core.state().submit_status = word;
        core.state().step_status = word;
        core.state().connect_status = word;
        core.state().poll_result = Err(word);
        core.script_pulls(
            &[
                PullOutcome::Capacity { required: 8 },
                PullOutcome::Status(word),
            ],
            &[],
        );
        assert_eq!(session.submit(&[]), word, "submit word {word}");
        assert_eq!(session.step(1, 1, 1), word, "step word {word}");
        assert_eq!(session.connect("127.0.0.1:9"), word, "connect word {word}");
        assert_eq!(session.poll(), (word, 0), "poll word {word}");
        assert_eq!(
            session.pull(PullFamily::Status),
            Err(word),
            "pull word {word}"
        );
        // The typed surface scripts its own two-phase pair: the query
        // fails with the same word before any decode runs.
        core.script_pulls(
            &[
                PullOutcome::Capacity { required: 8 },
                PullOutcome::Status(word),
            ],
            &[],
        );
        assert_eq!(
            session.status_typed(),
            Err(word),
            "typed status word {word}"
        );
    }
}

#[test]
fn bridge_lifecycle_step_request_encoder_pins_the_wire_record() {
    let request = encode_step_request(u64::MAX, 4096, 4096);
    assert_eq!(
        request,
        [
            0x4D, 0x43, 0x53, 0x31, 0x01, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0xFF, 0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00,
        ]
    );
    assert_eq!(encode_step_request(0, 0, 0)[0..4], [0x4D, 0x43, 0x53, 0x31]);
}

#[test]
fn bridge_lifecycle_pull_buffers_reuse_one_backing_across_session_pulls() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let record: Vec<u8> = (0..192u32).map(|byte| (byte % 251) as u8).collect();
    for _ in 0..3 {
        core.script_pulls(
            &[
                PullOutcome::Capacity { required: 192 },
                PullOutcome::Complete { written: 192 },
            ],
            &record,
        );
        // The Python-facing value stays an owned copy: mutating it cannot
        // corrupt the next pull even though the FFI-side backing is
        // shared across pulls.
        let mut pulled = session.pull(PullFamily::Identity).expect("record");
        assert_eq!(pulled, record);
        pulled.iter_mut().for_each(|byte| *byte = 0);
    }
    // Three two-phase pulls made six producer calls, and the three exact
    // writes landed at one stable FFI-side backing address: no per-pull
    // buffer allocation in the steady state.
    let views = core.state().pull_views.clone();
    assert_eq!(views.len(), 6);
    let writes: Vec<(usize, usize)> = views
        .iter()
        .copied()
        .filter(|(_, length)| *length > 0)
        .collect();
    assert_eq!(writes.len(), 3);
    assert!(
        writes.iter().all(|view| view.0 == writes[0].0),
        "the session reuses one FFI backing address"
    );
}

#[test]
fn bridge_lifecycle_pull_buffers_reset_identities_on_session_recreate() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let first = crate::pull_buffers::test_world_record(9, 1, 1, 0);
    core.script_pulls(
        &[
            PullOutcome::Capacity {
                required: first.len() as u32,
            },
            PullOutcome::Complete {
                written: first.len() as u32,
            },
        ],
        &first,
    );
    assert_eq!(session.pull(PullFamily::World), Ok(first));

    // Close and create again: wire epochs are per producer session, so a
    // fresh session's epoch space legitimately restarts below the old
    // one and must not be refused as stale.
    assert_eq!(session.close(), STATUS_OK);
    assert_eq!(session.create(), STATUS_OK);
    let second = crate::pull_buffers::test_world_record(1, 1, 1, 0);
    core.script_pulls(
        &[
            PullOutcome::Capacity {
                required: second.len() as u32,
            },
            PullOutcome::Complete {
                written: second.len() as u32,
            },
        ],
        &second,
    );
    assert_eq!(session.pull(PullFamily::World), Ok(second));
}

use crate::mesh_worker::SectionId;
use crate::quad_decode::TestQuad;
use crate::terrain_bridge::test_records::{frame_record_with_camera, world_record};
use crate::terrain_bridge::{BridgeTerrain, TerrainInputs};
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::render_script::ScriptedBackend;
use std::thread;
use std::time::{Duration, Instant};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

fn attached_session() -> (BridgeSession, ScriptedCore) {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let (renderer, _render_script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    let inputs = TerrainInputs {
        opaque: "res://test/opaque.tres".into(),
        cutout: "res://test/cutout.tres".into(),
        water: "res://test/water.tres".into(),
        scenario: "/root/ScenarioNode".into(),
    };
    session.attach_terrain(BridgeTerrain::assemble(stage, inputs));
    (session, core)
}

fn section(x: i32, y: i32, z: i32, revision: u64) -> SectionId {
    SectionId {
        dimension: 0,
        x,
        y,
        z,
        revision,
    }
}

/// Serve one world record through the scripted two-phase pull.
fn script_world(core: &ScriptedCore, record: &[u8]) {
    core.script_pulls(
        &[
            PullOutcome::Capacity {
                required: record.len() as u32,
            },
            PullOutcome::Complete {
                written: record.len() as u32,
            },
        ],
        record,
    );
}

#[test]
fn bridge_terrain_surface_ingests_frames_and_resets_on_close() {
    let (mut session, core) = attached_session();

    // One world batch through the real pull path: an upsert plus a
    // producer drop of an absent section.
    let record = world_record(
        1,
        1,
        &[(section(0, 0, 0, 1), vec![TestQuad::default().pack()])],
        &[section(4, 0, 0, 1)],
    );
    script_world(&core, &record);
    let summary = session
        .terrain_ingest()
        .expect("ingest through the pull path");
    assert_eq!(summary.operations, 2);
    assert_eq!(summary.upserts_submitted, 1);
    assert_eq!(summary.drops_applied, 1);

    // Drive frames until the section is live; each frame pull serves
    // the same non-consuming frame record.
    let frame = frame_record_with_camera(true, [8.0, -32.0, 8.0]);
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        script_world(&core, &frame);
        session.terrain_frame().expect("frame drives");
        if session
            .terrain_summary()
            .expect("summary")
            .contains("\"live_sections\":1")
        {
            break;
        }
        assert!(Instant::now() < deadline, "the section never went live");
        thread::sleep(POLL_STEP);
    }
    let summary = session.terrain_summary().expect("summary");
    assert!(summary.contains("\"revision\":1"));
    assert!(summary.contains("\"x\":0"));
    assert!(summary.contains("\"z\":0"));

    // Close rides the terrain reset: strictly monotonic epoch, no live
    // section, and the deferred remainder cleared.
    assert_eq!(session.close(), STATUS_OK);
    let json = session.terrain_summary().expect("summary survives close");
    assert!(json.contains("\"live_sections\":0"));
    assert!(json.contains("\"resets\":1"));
    assert!(json.contains("\"epoch\":2"));

    // After close the pull fails first, so the ingest reports the local
    // invalid-state word without touching the stage.
    assert_eq!(session.terrain_ingest(), Err(STATUS_INVALID_STATE));
    assert_eq!(session.terrain_frame(), Err(STATUS_INVALID_STATE));

    // Re-entry: a fresh producer session under the same stage ingests a
    // lower revision legally because the reset RID table holds nothing.
    assert_eq!(session.create(), STATUS_OK);
    let reentry = world_record(
        1,
        1,
        &[(section(0, 0, 0, 1), vec![TestQuad::default().pack()])],
        &[],
    );
    script_world(&core, &reentry);
    let summary = session.terrain_ingest().expect("re-entry ingest");
    assert_eq!(summary.upserts_submitted, 1);
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        script_world(&core, &frame);
        session.terrain_frame().expect("re-entry frame drives");
        if session
            .terrain_summary()
            .expect("summary")
            .contains("\"live_sections\":1")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the re-entry section never went live"
        );
        thread::sleep(POLL_STEP);
    }
    assert_eq!(session.close(), STATUS_OK);
}

#[test]
fn bridge_terrain_surface_requires_attachment_before_pulling() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    // Without an attached pipeline both typed paths fail with the local
    // invalid-state word and consume no batch: the scripted pull queue
    // below stays untouched.
    assert_eq!(session.terrain_ingest(), Err(STATUS_INVALID_STATE));
    assert_eq!(session.terrain_frame(), Err(STATUS_INVALID_STATE));
    assert_eq!(core.state().pull_calls, 0);
    assert_eq!(session.close(), STATUS_OK);
}

#[test]
fn bridge_session_detach_terrain_frees_live_sections_and_clears_attachment() {
    let (mut session, core) = scripted_session();
    assert_eq!(session.create(), STATUS_OK);
    let (renderer, render_script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    let inputs = TerrainInputs {
        opaque: "res://test/opaque.tres".into(),
        cutout: "res://test/cutout.tres".into(),
        water: "res://test/water.tres".into(),
        scenario: "/root/ScenarioNode".into(),
    };
    session.attach_terrain(BridgeTerrain::assemble(stage, inputs));

    let record = world_record(
        1,
        1,
        &[(section(0, 0, 0, 1), vec![TestQuad::default().pack()])],
        &[],
    );
    script_world(&core, &record);
    session.terrain_ingest().expect("ingest");
    let frame = frame_record_with_camera(true, [8.0, -32.0, 8.0]);
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        script_world(&core, &frame);
        session.terrain_frame().expect("frame");
        if session
            .terrain_summary()
            .expect("summary")
            .contains("\"live_sections\":1")
        {
            break;
        }
        assert!(Instant::now() < deadline, "the section never went live");
        thread::sleep(POLL_STEP);
    }
    assert!(!render_script.live_ids().is_empty());

    session.detach_terrain();
    assert!(session.terrain_inputs().is_none());
    assert_eq!(session.terrain_summary(), Err(STATUS_INVALID_STATE));
    assert!(render_script.live_ids().is_empty());
    assert!(!render_script.allocated().is_empty());

    session.detach_terrain();
    assert_eq!(session.close(), STATUS_OK);
    drop(session);
    assert!(render_script.live_ids().is_empty());
}
