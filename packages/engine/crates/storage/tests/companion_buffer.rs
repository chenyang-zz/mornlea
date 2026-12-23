//! Companion length preflight matches `encode_companions` without allocating bytes.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use storage::{
    BorrowedCompanionQueue, BorrowedCompanionTask, COMPANION_MAX_FIFO_ENTRIES,
    COMPANION_MAX_FILE_LENGTH, COMPANION_MAX_PLAN_STEPS, COMPANION_MAX_STORED,
    COMPANION_MAX_SUMMARY_BYTES, COMPANION_MAX_TASK_COMMAND_BYTES, COMPANION_TASK_FAIL_NONE,
    COMPANION_TASK_QUEUED, COMPANION_TASK_RUNNING, CompanionBody, CompanionSave, Inventory,
    ItemStack, PlanStep, PlayerId, StorageError, StoredCompanionLifecycle, StoredCompanionQueue,
    StoredCompanionTask, companions_encoded_len, companions_encoded_len_borrowed,
    decode_companions, encode_companions, encode_companions_into,
};

struct MeasuredAllocator;

thread_local! {
    static MEASURE_ALLOCATIONS: Cell<bool> = const { Cell::new(false) };
    static LARGEST_ALLOCATION: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOCATOR: MeasuredAllocator = MeasuredAllocator;

unsafe impl GlobalAlloc for MeasuredAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = MEASURE_ALLOCATIONS.try_with(|enabled| {
            if enabled.get() {
                let _ = LARGEST_ALLOCATION
                    .try_with(|largest| largest.set(largest.get().max(layout.size())));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn largest_allocation_during(f: impl FnOnce()) -> usize {
    LARGEST_ALLOCATION.with(|largest| largest.set(0));
    MEASURE_ALLOCATIONS.with(|enabled| enabled.set(true));
    f();
    MEASURE_ALLOCATIONS.with(|enabled| enabled.set(false));
    LARGEST_ALLOCATION.with(Cell::get)
}

fn companion_id(last: u8) -> PlayerId {
    PlayerId::from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        last,
    ])
}

fn agent_id(last: u8) -> PlayerId {
    PlayerId::from_bytes([
        0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x46, 0x17, 0x88, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e,
        last,
    ])
}

fn body(last: u8) -> CompanionBody {
    let mut body = CompanionBody {
        id: companion_id(last),
        dimension: 0,
        position: [-12.5, 70.0, 3.25],
        yaw: 1.25,
        pitch: -0.5,
        inventory: Inventory::default(),
    };
    body.inventory.hotbar.selected = 4;
    body.inventory.hotbar.slots[0] = ItemStack {
        item: 1,
        count: 64,
        durability: 0,
    };
    body
}

fn lifecycle(id: PlayerId, active: bool, epoch: u64) -> StoredCompanionLifecycle {
    let mut lifecycle = StoredCompanionLifecycle {
        id,
        active,
        memory_epoch: epoch,
        memory_revision: 0,
        memory_operation_id: PlayerId::default(),
        summary: String::new(),
        tombstone_operation_id: PlayerId::default(),
    };
    if !active {
        lifecycle.tombstone_operation_id = agent_id(id.to_bytes()[15].wrapping_add(0x40));
    }
    lifecycle
}

fn save(
    records: Vec<CompanionBody>,
    lifecycles: Vec<StoredCompanionLifecycle>,
    queues: Vec<StoredCompanionQueue>,
) -> CompanionSave {
    CompanionSave {
        revision: 1,
        agent_namespace_id: agent_id(0x70),
        records,
        lifecycles,
        queues,
    }
}

fn inactive_pair(count: usize) -> CompanionSave {
    let records: Vec<_> = (1..=count).map(|index| body(index as u8)).collect();
    let lifecycles = records
        .iter()
        .enumerate()
        .map(|(index, body)| lifecycle(body.id, false, (index as u64) + 1))
        .collect();
    save(records, lifecycles, Vec::new())
}

fn assert_preflight_matches_encode(save: &CompanionSave) {
    let encoded = encode_companions(save).expect("encode");
    assert_eq!(
        companions_encoded_len(save).expect("preflight length"),
        encoded.len()
    );
}

fn assert_preflight_corrupt(save: &CompanionSave, needle: &str) {
    match companions_encoded_len(save) {
        Err(StorageError::Corrupt(detail)) => {
            assert!(
                detail.contains(needle),
                "corrupt detail {detail:?} does not contain {needle:?}"
            );
        }
        other => panic!("expected corrupt containing {needle:?}, got {other:?}"),
    }
}

#[test]
fn preflight_zero_one_and_four_active_body_shapes_match_encode() {
    assert_preflight_matches_encode(&inactive_pair(0));

    let one = body(1);
    let one_save = save(
        vec![one.clone()],
        vec![lifecycle(one.id, false, 1)],
        Vec::new(),
    );
    assert_preflight_matches_encode(&one_save);

    let records: Vec<_> = (1..=4).map(body).collect();
    let lifecycles = records
        .iter()
        .map(|body| lifecycle(body.id, true, 1))
        .collect();
    let queues = records
        .iter()
        .map(|body| StoredCompanionQueue {
            id: body.id,
            pending: vec!["跟我来".to_owned()],
            ..StoredCompanionQueue::default()
        })
        .collect();
    assert_preflight_matches_encode(&save(records, lifecycles, queues));
}

#[test]
fn preflight_sixty_four_inactive_bodies_match_encode() {
    assert_preflight_matches_encode(&inactive_pair(COMPANION_MAX_STORED));
}

#[test]
fn preflight_rejects_oversized_and_invalid_membership_without_cloning_payloads() {
    let mut oversized = inactive_pair(COMPANION_MAX_STORED + 1);
    oversized.records[0].dimension = 9;
    assert_preflight_corrupt(&oversized, "companion count");

    let records: Vec<_> = (1..=5).map(body).collect();
    let lifecycles = records
        .iter()
        .map(|body| lifecycle(body.id, true, 1))
        .collect();
    assert_preflight_corrupt(&save(records, lifecycles, Vec::new()), "active");

    let one = body(1);
    assert_preflight_corrupt(
        &save(vec![one.clone()], Vec::new(), Vec::new()),
        "lifecycle",
    );
    assert_preflight_corrupt(
        &save(
            vec![one.clone(), one.clone()],
            vec![lifecycle(one.id, true, 1), lifecycle(one.id, true, 1)],
            Vec::new(),
        ),
        "duplicate",
    );
    assert_preflight_corrupt(
        &save(
            vec![one.clone()],
            vec![lifecycle(one.id, true, 1)],
            vec![StoredCompanionQueue {
                id: companion_id(9),
                pending: vec!["跟我来".to_owned()],
                ..StoredCompanionQueue::default()
            }],
        ),
        "queue",
    );
    assert_preflight_corrupt(
        &save(
            vec![one.clone()],
            vec![lifecycle(one.id, false, 1)],
            vec![StoredCompanionQueue {
                id: one.id,
                pending: vec!["跟我来".to_owned()],
                ..StoredCompanionQueue::default()
            }],
        ),
        "inactive",
    );

    let fifo = save(
        vec![one.clone()],
        vec![lifecycle(one.id, true, 1)],
        vec![StoredCompanionQueue {
            id: one.id,
            pending: vec!["排队".to_owned(); COMPANION_MAX_FIFO_ENTRIES + 1],
            ..StoredCompanionQueue::default()
        }],
    );
    assert_preflight_corrupt(&fifo, "FIFO");

    let mut steps = vec![
        PlanStep::Place {
            target: domain::BlockPos::new(0, 64, 0),
            block: 18
        };
        COMPANION_MAX_PLAN_STEPS
    ];
    steps.push(PlanStep::Follow(agent_id(0x05)));
    assert_preflight_corrupt(
        &save(
            vec![one.clone()],
            vec![lifecycle(one.id, true, 1)],
            vec![StoredCompanionQueue {
                id: one.id,
                has_current: true,
                current: StoredCompanionTask {
                    command: "走".to_owned(),
                    plan_steps: steps,
                    step_index: 0,
                    state: COMPANION_TASK_RUNNING,
                    start_tick: 1,
                    fail_reason: COMPANION_TASK_FAIL_NONE,
                    ..StoredCompanionTask::default()
                },
                ..StoredCompanionQueue::default()
            }],
        ),
        "plan steps",
    );

    let oversized_command = save(
        vec![one.clone()],
        vec![lifecycle(one.id, true, 1)],
        vec![StoredCompanionQueue {
            id: one.id,
            has_current: true,
            current: StoredCompanionTask {
                command: "c".repeat(COMPANION_MAX_TASK_COMMAND_BYTES + 1),
                state: COMPANION_TASK_RUNNING,
                plan_steps: vec![PlanStep::Place {
                    target: domain::BlockPos::new(0, 64, 0),
                    block: 18,
                }],
                step_index: 0,
                start_tick: 1,
                ..StoredCompanionTask::default()
            },
            ..StoredCompanionQueue::default()
        }],
    );
    let largest_command = largest_allocation_during(|| {
        assert_preflight_corrupt(&oversized_command, "command");
    });
    assert!(
        largest_command <= COMPANION_MAX_TASK_COMMAND_BYTES,
        "preflight allocated {largest_command} bytes for oversized command"
    );

    let mut summary_lifecycle = lifecycle(one.id, true, 1);
    summary_lifecycle.memory_revision = 1;
    summary_lifecycle.memory_operation_id = agent_id(0x81);
    summary_lifecycle.summary = "s".repeat(COMPANION_MAX_SUMMARY_BYTES + 1);
    let oversized_summary = save(vec![one], vec![summary_lifecycle], Vec::new());
    let largest_summary = largest_allocation_during(|| {
        assert_preflight_corrupt(&oversized_summary, "summary");
    });
    assert!(
        largest_summary <= COMPANION_MAX_SUMMARY_BYTES,
        "preflight allocated {largest_summary} bytes for oversized summary"
    );
}

#[test]
fn preflight_maximum_legal_shape_matches_file_ceiling() {
    let records: Vec<_> = (1..=COMPANION_MAX_STORED)
        .map(|index| body(index as u8))
        .collect();
    let mut lifecycles = Vec::with_capacity(records.len());
    let mut queues = Vec::with_capacity(4);
    for (index, body) in records.iter().enumerate() {
        let active = index < 4;
        let mut lifecycle = lifecycle(body.id, active, (index as u64) + 1);
        if active {
            lifecycle.memory_revision = (index as u64) + 1;
            lifecycle.memory_operation_id = agent_id(0x80 + index as u8);
            lifecycle.summary = "s".repeat(COMPANION_MAX_SUMMARY_BYTES);
            let mut steps = Vec::with_capacity(COMPANION_MAX_PLAN_STEPS);
            for step in 0..COMPANION_MAX_PLAN_STEPS - 1 {
                steps.push(PlanStep::Place {
                    target: domain::BlockPos::new(step as i32, 64, -(step as i32)),
                    block: 18,
                });
            }
            steps.push(PlanStep::Follow(agent_id(0x05)));
            queues.push(StoredCompanionQueue {
                id: body.id,
                has_current: true,
                current: StoredCompanionTask {
                    command: "c".repeat(COMPANION_MAX_TASK_COMMAND_BYTES),
                    plan_steps: steps,
                    step_index: (COMPANION_MAX_PLAN_STEPS - 1) as i32,
                    state: COMPANION_TASK_RUNNING,
                    start_tick: 1,
                    ..StoredCompanionTask::default()
                },
                pending: vec![
                    "p".repeat(COMPANION_MAX_TASK_COMMAND_BYTES);
                    COMPANION_MAX_FIFO_ENTRIES
                ],
            });
        }
        lifecycles.push(lifecycle);
    }
    let input = save(records, lifecycles, queues);
    let length = companions_encoded_len(&input).expect("maximum legal preflight");
    assert_eq!(length, COMPANION_MAX_FILE_LENGTH);
    assert_preflight_matches_encode(&input);
}

#[test]
fn preflight_unsorted_valid_save_matches_canonical_encode_without_mutation() {
    let first = body(2);
    let second = body(1);
    let input = save(
        vec![first.clone(), second.clone()],
        vec![
            lifecycle(first.id, false, 2),
            lifecycle(second.id, false, 1),
        ],
        Vec::new(),
    );
    let before = input.clone();
    let length = companions_encoded_len(&input).expect("unsorted preflight");
    let encoded = encode_companions(&input).expect("encode");
    assert_eq!(length, encoded.len());
    assert_eq!(input, before);
}

fn assert_writer_matches_encode(save: &CompanionSave) {
    let expected = encode_companions(save).expect("encode");
    let n = companions_encoded_len(save).expect("length");
    let mut buf = vec![0u8; n];
    let written = encode_companions_into(save, &mut buf).expect("encode_into");
    assert_eq!(written, n);
    assert_eq!(buf, expected);
}

#[test]
fn writer_unsorted_records_lifecycles_and_queues_stay_canonical_without_mutation() {
    let active = body(3);
    let first = body(2);
    let second = body(1);
    let input = save(
        vec![first.clone(), active.clone(), second.clone()],
        vec![
            lifecycle(first.id, false, 2),
            lifecycle(active.id, true, 3),
            lifecycle(second.id, false, 1),
        ],
        vec![StoredCompanionQueue {
            id: active.id,
            pending: vec!["b".to_owned(), "a".to_owned()],
            ..StoredCompanionQueue::default()
        }],
    );
    let before = input.clone();
    assert_writer_matches_encode(&input);
    assert_eq!(input, before);
}

#[test]
fn writer_valid_empty_queue_is_omitted() {
    let active = body(1);
    let without_queue = save(
        vec![active.clone()],
        vec![lifecycle(active.id, true, 1)],
        Vec::new(),
    );
    assert_writer_matches_encode(&without_queue);
}

#[test]
fn writer_buffer_canaries_respect_capacity() {
    let input = inactive_pair(2);
    let n = companions_encoded_len(&input).expect("length");
    let expected = encode_companions(&input).expect("encode");

    let mut short = vec![0xA5; n - 1];
    assert_eq!(
        encode_companions_into(&input, &mut short),
        Err(StorageError::OutputTooSmall {
            needed: n,
            available: n - 1,
        })
    );
    assert!(short.iter().all(|&b| b == 0xA5));

    let mut exact = vec![0xA5; n];
    assert_eq!(
        encode_companions_into(&input, &mut exact).expect("exact"),
        n
    );
    assert_eq!(&exact, expected.as_slice());

    let mut larger = vec![0xA5; n + 7];
    assert_eq!(
        encode_companions_into(&input, &mut larger).expect("larger"),
        n
    );
    assert_eq!(&larger[..n], expected.as_slice());
    assert!(larger[n..].iter().all(|&b| b == 0xA5));
}

#[test]
fn writer_invalid_input_and_short_buffer_reports_corruption_without_write() {
    let one = body(1);
    let valid = save(
        vec![one.clone()],
        vec![lifecycle(one.id, false, 1)],
        Vec::new(),
    );
    let n = companions_encoded_len(&valid).expect("length");
    let mut invalid = valid.clone();
    invalid.revision = 0;
    let mut buf = vec![0xA5; n - 1];
    assert!(matches!(
        encode_companions_into(&invalid, &mut buf),
        Err(StorageError::Corrupt { .. })
    ));
    assert!(buf.iter().all(|&b| b == 0xA5));
}

#[test]
fn writer_pins_current_task_step_discriminants_and_lifecycle_alternatives() {
    let active = body(1);
    let inactive = body(2);
    let mut active_lifecycle = lifecycle(active.id, true, 9);
    active_lifecycle.memory_revision = 4;
    active_lifecycle.memory_operation_id = agent_id(0x81);
    active_lifecycle.summary = "mirror".to_owned();
    let inactive_lifecycle = lifecycle(inactive.id, false, 2);
    let task = StoredCompanionTask {
        command: "dig-and-build".to_owned(),
        plan_steps: vec![
            PlanStep::GoTo(domain::BlockPos::new(1, 64, -1)),
            PlanStep::Mine(domain::BlockPos::new(2, 63, -2)),
            PlanStep::Place {
                target: domain::BlockPos::new(3, 62, -3),
                block: 18,
            },
            PlanStep::Follow(agent_id(0x05)),
        ],
        step_index: 3,
        state: COMPANION_TASK_RUNNING,
        start_tick: 11,
        deadline_ticks: 0,
        fail_reason: COMPANION_TASK_FAIL_NONE,
    };
    let input = save(
        vec![inactive.clone(), active.clone()],
        vec![inactive_lifecycle, active_lifecycle],
        vec![StoredCompanionQueue {
            id: active.id,
            has_current: true,
            current: task,
            pending: vec!["first".to_owned(), "second".to_owned()],
        }],
    );
    let encoded = encode_companions(&input).expect("encode");
    let decoded = decode_companions(&encoded).expect("decode");
    assert_eq!(decoded.records.len(), 2);
    assert_eq!(decoded.records[0].id, active.id);
    assert_eq!(decoded.records[1].id, inactive.id);
    let active_decoded = decoded
        .lifecycles
        .iter()
        .find(|lifecycle| lifecycle.id == active.id)
        .expect("active lifecycle");
    assert!(active_decoded.active);
    assert_eq!(active_decoded.summary, "mirror");
    let inactive_decoded = decoded
        .lifecycles
        .iter()
        .find(|lifecycle| lifecycle.id == inactive.id)
        .expect("inactive lifecycle");
    assert!(!inactive_decoded.active);
    let queue = decoded
        .queues
        .iter()
        .find(|queue| queue.id == active.id)
        .expect("queue");
    assert_eq!(queue.pending, vec!["first".to_owned(), "second".to_owned()]);
    assert_eq!(queue.current.plan_steps.len(), 4);
    assert_writer_matches_encode(&input);
}

#[test]
fn writer_after_rejected_oversized_request_valid_call_matches_encode() {
    let oversized = inactive_pair(COMPANION_MAX_STORED + 1);
    assert!(encode_companions_into(&oversized, &mut vec![0u8; COMPANION_MAX_FILE_LENGTH]).is_err());
    let valid = inactive_pair(1);
    assert_writer_matches_encode(&valid);
}

#[test]
fn borrowed_encoded_len_matches_owned_without_allocating() {
    let active_a = body(1);
    let active_b = body(2);
    let inactive = body(3);
    let mut life_a = lifecycle(active_a.id, true, 2);
    life_a.memory_revision = 3;
    life_a.memory_operation_id = agent_id(0x21);
    life_a.summary = "steady".to_owned();
    let life_b = lifecycle(active_b.id, true, 1);
    let life_inactive = lifecycle(inactive.id, false, 4);

    let running = StoredCompanionTask {
        command: "挖石头".to_owned(),
        plan_steps: vec![
            PlanStep::GoTo(domain::BlockPos::new(1, 64, 2)),
            PlanStep::Mine(domain::BlockPos::new(2, 64, 2)),
            PlanStep::Place {
                target: domain::BlockPos::new(3, 64, 2),
                block: 2,
            },
            PlanStep::Follow(agent_id(0x90)),
        ],
        step_index: 1,
        state: COMPANION_TASK_RUNNING,
        start_tick: 12,
        deadline_ticks: 0,
        fail_reason: COMPANION_TASK_FAIL_NONE,
    };
    let queued = StoredCompanionTask {
        command: "去东边".to_owned(),
        state: COMPANION_TASK_QUEUED,
        ..Default::default()
    };
    let owned_save = save(
        vec![active_a.clone(), active_b.clone(), inactive.clone()],
        vec![life_a.clone(), life_b.clone(), life_inactive.clone()],
        vec![
            StoredCompanionQueue {
                id: active_a.id,
                has_current: true,
                current: running.clone(),
                pending: vec!["下一步".to_owned(), "回来".to_owned()],
            },
            StoredCompanionQueue {
                id: active_b.id,
                has_current: true,
                current: queued,
                pending: Vec::new(),
            },
        ],
    );
    let expected = companions_encoded_len(&owned_save).expect("owned len");
    let empty_queues_save = save(
        owned_save.records.clone(),
        owned_save.lifecycles.clone(),
        Vec::new(),
    );
    let pending_a = ["下一步", "回来"];
    let borrowed = [
        BorrowedCompanionQueue {
            id: active_a.id,
            current: Some(BorrowedCompanionTask::Running(&running)),
            pending: &pending_a,
        },
        BorrowedCompanionQueue {
            id: active_b.id,
            current: Some(BorrowedCompanionTask::Queued("去东边")),
            pending: &[],
        },
    ];

    let mut measured = 0usize;
    let largest = largest_allocation_during(|| {
        measured =
            companions_encoded_len_borrowed(&empty_queues_save, &borrowed).expect("borrowed len");
    });
    assert_eq!(measured, expected);
    assert_eq!(largest, 0, "borrowed length preflight must not allocate");

    let inactive_queue = [BorrowedCompanionQueue {
        id: inactive.id,
        current: Some(BorrowedCompanionTask::Queued("invalid")),
        pending: &[],
    }];
    assert!(companions_encoded_len_borrowed(&empty_queues_save, &inactive_queue).is_err());
}
