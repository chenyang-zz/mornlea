//! Current v5 configuration merges preserve stored state and publish atomically.
use storage::{
    COMPANION_TASK_RUNNING, CompanionBody, CompanionMergeError, Inventory, PlanStep, PlayerId,
    StorageError, StoredCompanionLifecycle, StoredCompanionQueue, StoredCompanionTask,
    StoredCompanions, merge_companions_v5,
};

fn id(tag: u8) -> PlayerId {
    let mut bytes = [0; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    PlayerId::from_bytes(bytes)
}

fn body(tag: u8) -> CompanionBody {
    CompanionBody {
        id: id(tag),
        dimension: 0,
        position: [f32::from(tag) + 0.5, 65.0, 8.5],
        yaw: 0.25,
        pitch: 0.125,
        inventory: Inventory::default(),
    }
}

fn lifecycle(tag: u8, active: bool) -> StoredCompanionLifecycle {
    StoredCompanionLifecycle {
        id: id(tag),
        active,
        memory_epoch: 7,
        memory_revision: if active { 2 } else { 0 },
        memory_operation_id: if active {
            id(180 + tag)
        } else {
            PlayerId::default()
        },
        summary: if active {
            "retained mirror".into()
        } else {
            String::new()
        },
        tombstone_operation_id: if active {
            PlayerId::default()
        } else {
            id(180 + tag)
        },
    }
}

fn current() -> StoredCompanions {
    StoredCompanions {
        source_schema: 5,
        revision: 9,
        agent_namespace_id: id(240),
        records: vec![body(1)],
        lifecycles: vec![lifecycle(1, true)],
        queues: vec![StoredCompanionQueue {
            id: id(1),
            has_current: true,
            current: StoredCompanionTask {
                command: "walk".into(),
                state: COMPANION_TASK_RUNNING,
                plan_steps: vec![PlanStep::GoTo(domain::BlockPos::new(1, 65, 1))],
                start_tick: 1,
                deadline_ticks: 20,
                ..Default::default()
            },
            pending: vec!["first".into(), "second".into()],
        }],
    }
}

fn generator() -> impl FnMut() -> Result<PlayerId, StorageError> {
    let mut calls = 0;
    move || {
        calls += 1;
        Ok(id(200 + calls))
    }
}

#[test]
fn missing_aggregate_adds_current_companions_and_generates_namespace() {
    let active = [body(1)];
    let (merged, changed) = merge_companions_v5(
        &StoredCompanions::default(),
        &active,
        Some(&mut generator()),
    )
    .unwrap();
    assert!(changed);
    assert_eq!(merged.source_schema, 5);
    assert_eq!(merged.revision, 1);
    assert_eq!(merged.agent_namespace_id, id(201));
    assert_eq!(merged.records, active);
    assert_eq!(
        merged.lifecycles,
        [StoredCompanionLifecycle {
            id: id(1),
            active: true,
            memory_epoch: 1,
            memory_revision: 0,
            memory_operation_id: PlayerId::default(),
            summary: String::new(),
            tombstone_operation_id: PlayerId::default(),
        }]
    );
}

#[test]
fn unchanged_v5_needs_no_entropy_even_at_max_revision() {
    let mut loaded = current();
    loaded.revision = u64::MAX;
    let (merged, changed) =
        merge_companions_v5::<std::convert::Infallible>(&loaded, &[body(1)], None).unwrap();
    assert!(!changed);
    assert_eq!(merged.revision, u64::MAX);
    assert_eq!(merged.queues, loaded.queues);
}

#[test]
fn deactivation_preserves_saved_body_and_drops_task_queue() {
    let loaded = current();
    let saved_body = loaded.records[0].clone();
    let (merged, changed) = merge_companions_v5(&loaded, &[], Some(&mut generator())).unwrap();
    assert!(changed);
    assert_eq!(merged.revision, 10);
    assert_eq!(merged.records, [saved_body]);
    assert!(merged.queues.is_empty());
    assert_eq!(merged.lifecycles[0].memory_epoch, 8);
    assert!(!merged.lifecycles[0].active);
    assert_eq!(merged.lifecycles[0].tombstone_operation_id, id(201));
}

#[test]
fn old_and_future_schemas_are_rejected_before_entropy() {
    for (schema, future) in [(4, false), (6, true)] {
        let mut loaded = current();
        loaded.source_schema = schema;
        let mut calls = 0;
        let mut generate = || {
            calls += 1;
            Ok::<_, StorageError>(id(201))
        };
        let error = merge_companions_v5(&loaded, &[], Some(&mut generate)).unwrap_err();
        assert_eq!(calls, 0);
        assert!(matches!(
            (future, error),
            (
                true,
                CompanionMergeError::Storage(StorageError::FutureVersion(_))
            ) | (
                false,
                CompanionMergeError::Storage(StorageError::Corrupt(_))
            )
        ));
    }
}

#[test]
fn invalid_v5_input_is_rejected_without_entropy() {
    let mut loaded = current();
    loaded.lifecycles.clear();
    let mut calls = 0;
    let mut generate = || {
        calls += 1;
        Ok::<_, StorageError>(id(201))
    };
    assert!(matches!(
        merge_companions_v5(&loaded, &[body(1)], Some(&mut generate)),
        Err(CompanionMergeError::Storage(StorageError::Corrupt(_)))
    ));
    assert_eq!(calls, 0);
}

#[test]
fn identity_failure_keeps_its_error_variant_and_does_not_mutate_input() {
    let loaded = current();
    let before = loaded.clone();
    let mut calls = 0;
    let mut generate = || {
        calls += 1;
        Err::<PlayerId, _>(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    };
    let error = merge_companions_v5(&loaded, &[], Some(&mut generate)).unwrap_err();
    assert!(matches!(error, CompanionMergeError::Identity(_)));
    assert_eq!(calls, 1);
    assert_eq!(loaded, before);
}
