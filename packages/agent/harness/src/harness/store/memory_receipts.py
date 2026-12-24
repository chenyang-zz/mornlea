"""Idempotent operation receipts and row mutations for SQLite memory."""

from __future__ import annotations

import sqlite3
from typing import TYPE_CHECKING

from harness.domain.common import UINT64_MAX
from harness.domain.memory import (
    AgentDomainFailure,
    LeaseIdentity,
    MemoryCommit,
    MemoryConflict,
    MemoryRecord,
    MemoryStateNonzero,
    MemoryStateZero,
    StorageCorruption,
)
from harness.store.memory_codec import (
    _active_state_fingerprint,
    _commit_payload_fingerprint,
    _decode_record,
    _decode_uint64,
    _decode_uuid,
    _encode_summary,
    _encode_uint64,
    _fingerprint,
    _text_bytes,
    _tombstone_state_fingerprint,
)

if TYPE_CHECKING:
    from harness.store.sqlite_memory import SQLiteMemoryStore


async def _validate_current_memory_receipts(store: SQLiteMemoryStore) -> None:
    rows = await store._fetchall(
        "SELECT * FROM companion_memory ORDER BY namespace_id, companion_id"
    )
    for row in rows:
        try:
            record = _decode_record(store, row)
            await _claim_reconcile_operation(store, record, require_existing=True)
        except StorageCorruption:
            raise
        except MemoryConflict:
            raise StorageCorruption from None


async def _replace_memory(
    store: SQLiteMemoryStore,
    record: MemoryRecord,
    *,
    tombstone_old_epoch: int | None,
) -> None:
    if record.active:
        if record.memory is None:
            raise StorageCorruption
        revision: bytes | None = _encode_uint64(record.memory.revision)
        operation_id = record.memory.operation_id
        summary: bytes | None = _encode_summary(record.memory.summary)
        tombstone = None
        old_epoch = None
    else:
        revision = None
        operation_id = None
        summary = None
        tombstone = record.tombstone_operation_id
        old_epoch = None if tombstone_old_epoch is None else _encode_uint64(tombstone_old_epoch)
    await store._execute_statement(
        """
        INSERT INTO companion_memory (
            namespace_id, companion_id, memory_epoch, active,
            revision, operation_id, summary,
            tombstone_operation_id, tombstone_old_epoch
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(namespace_id, companion_id) DO UPDATE SET
            memory_epoch = excluded.memory_epoch,
            active = excluded.active,
            revision = excluded.revision,
            operation_id = excluded.operation_id,
            summary = excluded.summary,
            tombstone_operation_id = excluded.tombstone_operation_id,
            tombstone_old_epoch = excluded.tombstone_old_epoch
        """,
        (
            record.namespace_id,
            record.companion_id,
            _encode_uint64(record.memory_epoch),
            1 if record.active else 0,
            revision,
            operation_id,
            summary,
            tombstone,
            old_epoch,
        ),
    )


async def _operation_row(
    store: SQLiteMemoryStore,
    namespace_id: str,
    companion_id: str,
    operation_id: str,
) -> sqlite3.Row | None:
    return await store._fetchone(
        """
        SELECT operation_kind, commit_lease_id, payload_fingerprint,
               state_fingerprint, result_epoch, result_revision
        FROM memory_operations
        WHERE namespace_id = ? AND companion_id = ? AND operation_id = ?
        """,
        (namespace_id, companion_id, operation_id),
    )


async def _insert_operation(
    store: SQLiteMemoryStore,
    namespace_id: str,
    companion_id: str,
    operation_id: str,
    *,
    kind: str,
    commit_lease_id: str | None,
    payload_fingerprint: bytes,
    state_fingerprint: bytes,
    result_epoch: int,
    result_revision: int | None,
) -> None:
    await store._execute_statement(
        """
        INSERT INTO memory_operations (
            namespace_id, companion_id, operation_id, operation_kind,
            commit_lease_id, payload_fingerprint, state_fingerprint,
            result_epoch, result_revision
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (
            namespace_id,
            companion_id,
            operation_id,
            kind,
            commit_lease_id,
            payload_fingerprint,
            state_fingerprint,
            _encode_uint64(result_epoch),
            None if result_revision is None else _encode_uint64(result_revision),
        ),
    )


def _receipt_values(
    row: sqlite3.Row,
) -> tuple[str, str | None, bytes, bytes, int, int | None]:
    try:
        kind = row["operation_kind"]
        commit_lease_raw = row["commit_lease_id"]
        payload = row["payload_fingerprint"]
        state = row["state_fingerprint"]
        epoch = _decode_uint64(row["result_epoch"])
        revision_raw = row["result_revision"]
        revision = None if revision_raw is None else _decode_uint64(revision_raw)
        if (
            kind not in {"commit", "active_mirror", "tombstone"}
            or not isinstance(payload, bytes)
            or len(payload) != 32
            or not isinstance(state, bytes)
            or len(state) != 32
        ):
            raise StorageCorruption
        if kind == "commit":
            commit_lease_id = _decode_uuid(commit_lease_raw)
            if revision is None:
                raise StorageCorruption
        else:
            if commit_lease_raw is not None:
                raise StorageCorruption
            commit_lease_id = None
            if (kind == "tombstone") != (revision is None):
                raise StorageCorruption
        return kind, commit_lease_id, payload, state, epoch, revision
    except AgentDomainFailure:
        raise
    except (IndexError, KeyError, TypeError):
        raise StorageCorruption from None


async def _claim_active_operation(
    store: SQLiteMemoryStore,
    record: MemoryRecord,
    *,
    require_existing: bool,
) -> None:
    if not record.active or not isinstance(record.memory, MemoryStateNonzero):
        raise StorageCorruption
    summary = _encode_summary(record.memory.summary)
    payload = _fingerprint(
        b"active-mirror",
        _text_bytes(record.namespace_id),
        _text_bytes(record.companion_id),
        _encode_uint64(record.memory_epoch),
        _encode_uint64(record.memory.revision),
        _text_bytes(record.memory.operation_id),
        summary,
    )
    state = _active_state_fingerprint(
        record.namespace_id,
        record.companion_id,
        record.memory_epoch,
        record.memory.revision,
        record.memory.operation_id,
        summary,
    )
    row = await _operation_row(
        store,
        record.namespace_id,
        record.companion_id,
        record.memory.operation_id,
    )
    if row is None:
        if require_existing:
            raise StorageCorruption
        await _insert_operation(
            store,
            record.namespace_id,
            record.companion_id,
            record.memory.operation_id,
            kind="active_mirror",
            commit_lease_id=None,
            payload_fingerprint=payload,
            state_fingerprint=state,
            result_epoch=record.memory_epoch,
            result_revision=record.memory.revision,
        )
        return
    (
        kind,
        commit_lease_id,
        stored_payload,
        stored_state,
        epoch,
        revision,
    ) = _receipt_values(row)
    expected_payload = payload
    if kind == "commit":
        if commit_lease_id is None or record.memory.revision == 0:
            raise StorageCorruption
        expected_payload = _commit_payload_fingerprint(
            record.namespace_id,
            record.companion_id,
            record.memory.operation_id,
            commit_lease_id,
            record.memory_epoch,
            record.memory.revision - 1,
            summary,
        )
    if (
        kind not in {"commit", "active_mirror"}
        or stored_payload != expected_payload
        or stored_state != state
        or epoch != record.memory_epoch
        or revision != record.memory.revision
    ):
        raise MemoryConflict


async def _claim_reconcile_operation(
    store: SQLiteMemoryStore,
    record: MemoryRecord,
    *,
    require_existing: bool,
) -> None:
    if record.active:
        if isinstance(record.memory, MemoryStateZero):
            return
        await _claim_active_operation(store, record, require_existing=require_existing)
        return
    await _claim_tombstone_operation(store, record, require_existing=require_existing)


async def _validate_seen_reconcile_operation(
    store: SQLiteMemoryStore, record: MemoryRecord
) -> None:
    if record.active:
        if not isinstance(record.memory, MemoryStateNonzero):
            return
        operation_id = record.memory.operation_id
    else:
        if record.tombstone_operation_id is None:
            raise StorageCorruption
        operation_id = record.tombstone_operation_id
    if (
        await _operation_row(
            store,
            record.namespace_id,
            record.companion_id,
            operation_id,
        )
        is not None
    ):
        await _claim_reconcile_operation(store, record, require_existing=True)


async def _claim_tombstone_operation(
    store: SQLiteMemoryStore,
    record: MemoryRecord,
    *,
    require_existing: bool,
) -> None:
    if record.active or record.tombstone_operation_id is None:
        raise StorageCorruption
    payload = _fingerprint(
        b"tombstone",
        _text_bytes(record.namespace_id),
        _text_bytes(record.companion_id),
        _encode_uint64(record.memory_epoch),
        _text_bytes(record.tombstone_operation_id),
    )
    state = _tombstone_state_fingerprint(
        record.namespace_id,
        record.companion_id,
        record.memory_epoch,
        record.tombstone_operation_id,
    )
    row = await _operation_row(
        store,
        record.namespace_id,
        record.companion_id,
        record.tombstone_operation_id,
    )
    if row is None:
        if require_existing:
            raise StorageCorruption
        await _insert_operation(
            store,
            record.namespace_id,
            record.companion_id,
            record.tombstone_operation_id,
            kind="tombstone",
            commit_lease_id=None,
            payload_fingerprint=payload,
            state_fingerprint=state,
            result_epoch=record.memory_epoch,
            result_revision=None,
        )
        return
    (
        kind,
        _commit_lease_id,
        stored_payload,
        stored_state,
        epoch,
        revision,
    ) = _receipt_values(row)
    if (
        kind != "tombstone"
        or stored_payload != payload
        or stored_state != state
        or epoch != record.memory_epoch
        or revision is not None
    ):
        raise MemoryConflict


async def _existing_commit_result(
    store: SQLiteMemoryStore,
    identity: LeaseIdentity,
    command: MemoryCommit,
    summary: bytes,
) -> int | None:
    row = await _operation_row(
        store,
        command.namespace_id,
        command.companion_id,
        command.operation_id,
    )
    if row is None:
        return None
    if command.base_revision == UINT64_MAX:
        raise MemoryConflict
    committed_revision = command.base_revision + 1
    payload = _commit_payload_fingerprint(
        command.namespace_id,
        command.companion_id,
        command.operation_id,
        identity.lease_id,
        command.memory_epoch,
        command.base_revision,
        summary,
    )
    state = _active_state_fingerprint(
        command.namespace_id,
        command.companion_id,
        command.memory_epoch,
        committed_revision,
        command.operation_id,
        summary,
    )
    (
        kind,
        commit_lease_id,
        stored_payload,
        stored_state,
        epoch,
        revision,
    ) = _receipt_values(row)
    if (
        kind != "commit"
        or commit_lease_id != identity.lease_id
        or stored_payload != payload
        or stored_state != state
        or epoch != command.memory_epoch
        or revision != committed_revision
    ):
        raise MemoryConflict
    return committed_revision


async def _insert_commit_operation(
    store: SQLiteMemoryStore,
    identity: LeaseIdentity,
    command: MemoryCommit,
    summary: bytes,
    committed_revision: int,
) -> None:
    await _insert_operation(
        store,
        command.namespace_id,
        command.companion_id,
        command.operation_id,
        kind="commit",
        commit_lease_id=identity.lease_id,
        payload_fingerprint=_commit_payload_fingerprint(
            command.namespace_id,
            command.companion_id,
            command.operation_id,
            identity.lease_id,
            command.memory_epoch,
            command.base_revision,
            summary,
        ),
        state_fingerprint=_active_state_fingerprint(
            command.namespace_id,
            command.companion_id,
            command.memory_epoch,
            committed_revision,
            command.operation_id,
            summary,
        ),
        result_epoch=command.memory_epoch,
        result_revision=committed_revision,
    )
