"""Compact MemoryState operations (reconcile, load, commit, delete) over SQLite."""

from __future__ import annotations

from typing import TYPE_CHECKING

from harness.domain.common import UINT64_MAX
from harness.domain.memory import (
    LeaseIdentity,
    MemoryCommit,
    MemoryCommitResult,
    MemoryConflict,
    MemoryDelete,
    MemoryLookup,
    MemoryReconcile,
    MemoryRecord,
    MemoryStateNonzero,
    MemoryStateZero,
    RevisionOverflow,
    StorageCorruption,
)
from harness.store.memory_codec import (
    _decode_record,
    _decode_uint64,
    _encode_summary,
    _encode_uint64,
    _record_from_reconcile,
    _require_namespace,
)
from harness.store.memory_receipts import (
    _claim_reconcile_operation,
    _claim_tombstone_operation,
    _existing_commit_result,
    _insert_commit_operation,
    _replace_memory,
    _validate_seen_reconcile_operation,
)
from harness.store.memory_receipts import (
    _validate_current_memory_receipts as _validate_current_memory_receipts,
)

if TYPE_CHECKING:
    from harness.store.sqlite_memory import SQLiteMemoryStore


async def reconcile(
    self: SQLiteMemoryStore,
    identity: LeaseIdentity,
    desired: MemoryReconcile,
) -> MemoryRecord:
    async with self._write_transaction():
        now = self._now_ms()
        await self._assert_current_in_transaction(identity, now)
        _require_namespace(identity, desired.namespace_id)
        row = await self._memory_row(desired.namespace_id, desired.companion_id)
        if row is None:
            record = _record_from_reconcile(desired)
            await _claim_reconcile_operation(self, record, require_existing=False)
            await _replace_memory(self, record, tombstone_old_epoch=None)
            return record

        current = _decode_record(self, row)
        if desired.memory_epoch > current.memory_epoch:
            record = _record_from_reconcile(desired)
            await _claim_reconcile_operation(self, record, require_existing=False)
            await _replace_memory(self, record, tombstone_old_epoch=None)
            return record
        if desired.memory_epoch < current.memory_epoch:
            raise MemoryConflict
        if desired.active != current.active:
            raise MemoryConflict
        if not desired.active:
            if desired.tombstone_operation_id != current.tombstone_operation_id:
                raise MemoryConflict
            await _claim_reconcile_operation(self, current, require_existing=True)
            return current

        if desired.mirror is None or current.memory is None:
            raise StorageCorruption
        if desired.mirror.revision > current.memory.revision:
            record = _record_from_reconcile(desired)
            await _claim_reconcile_operation(self, record, require_existing=False)
            await _replace_memory(self, record, tombstone_old_epoch=None)
            return record
        if desired.mirror.revision < current.memory.revision:
            await _claim_reconcile_operation(self, current, require_existing=True)
            await _validate_seen_reconcile_operation(self, _record_from_reconcile(desired))
            return current
        if desired.mirror.operation_id != current.memory.operation_id or _encode_summary(
            desired.mirror.summary
        ) != _encode_summary(current.memory.summary):
            raise MemoryConflict
        await _claim_reconcile_operation(self, current, require_existing=True)
        return current


async def load(
    self: SQLiteMemoryStore,
    identity: LeaseIdentity,
    lookup: MemoryLookup,
) -> MemoryStateZero | MemoryStateNonzero:
    """Read the authoritative Python runtime memory summary."""

    async with self._write_transaction():
        now = self._now_ms()
        await self._assert_current_in_transaction(identity, now)
        _require_namespace(identity, lookup.namespace_id)
        row = await self._memory_row(lookup.namespace_id, lookup.companion_id)
        if row is None:
            raise MemoryConflict
        current = _decode_record(self, row)
        if (
            not current.active
            or current.memory_epoch != lookup.memory_epoch
            or current.memory is None
        ):
            raise MemoryConflict
        return current.memory


async def commit(
    self: SQLiteMemoryStore,
    identity: LeaseIdentity,
    command: MemoryCommit,
) -> MemoryCommitResult:
    async with self._write_transaction():
        now = self._now_ms()
        await self._assert_current_in_transaction(identity, now)
        _require_namespace(identity, command.namespace_id)
        summary = _encode_summary(command.summary)
        row = await self._memory_row(command.namespace_id, command.companion_id)
        if row is None:
            raise MemoryConflict
        current = _decode_record(self, row)
        if not current.active or current.memory_epoch != command.memory_epoch:
            raise MemoryConflict
        if current.memory is None:
            raise StorageCorruption

        existing_revision = await _existing_commit_result(self, identity, command, summary)
        if existing_revision is not None:
            return MemoryCommitResult(
                namespace_id=command.namespace_id,
                companion_id=command.companion_id,
                memory_epoch=command.memory_epoch,
                operation_id=command.operation_id,
                committed_revision=existing_revision,
            )
        if current.memory.operation_id == command.operation_id:
            raise StorageCorruption
        if command.base_revision != current.memory.revision:
            raise MemoryConflict
        if current.memory.revision == UINT64_MAX:
            raise RevisionOverflow

        committed_revision = current.memory.revision + 1
        encoded_committed = _encode_uint64(committed_revision)
        await self._execute_statement(
            """
            UPDATE companion_memory SET
                revision = ?, operation_id = ?, summary = ?
            WHERE namespace_id = ? AND companion_id = ?
            """,
            (
                encoded_committed,
                command.operation_id,
                summary,
                command.namespace_id,
                command.companion_id,
            ),
        )
        await _insert_commit_operation(
            self,
            identity,
            command,
            summary,
            committed_revision,
        )
        return MemoryCommitResult(
            namespace_id=command.namespace_id,
            companion_id=command.companion_id,
            memory_epoch=command.memory_epoch,
            operation_id=command.operation_id,
            committed_revision=committed_revision,
        )


async def delete(
    self: SQLiteMemoryStore,
    identity: LeaseIdentity,
    command: MemoryDelete,
) -> MemoryRecord:
    async with self._write_transaction():
        now = self._now_ms()
        await self._assert_current_in_transaction(identity, now)
        _require_namespace(identity, command.namespace_id)
        if command.old_memory_epoch == UINT64_MAX:
            raise RevisionOverflow
        if command.new_memory_epoch != command.old_memory_epoch + 1:
            raise MemoryConflict
        row = await self._memory_row(command.namespace_id, command.companion_id)
        desired = MemoryRecord(
            namespace_id=command.namespace_id,
            companion_id=command.companion_id,
            memory_epoch=command.new_memory_epoch,
            active=False,
            tombstone_operation_id=command.tombstone_operation_id,
            memory=None,
        )
        if row is None:
            await _claim_tombstone_operation(self, desired, require_existing=False)
            await _replace_memory(
                self,
                desired,
                tombstone_old_epoch=command.old_memory_epoch,
            )
            return desired
        current = _decode_record(self, row)
        if current.memory_epoch > command.new_memory_epoch:
            raise MemoryConflict
        if current.memory_epoch == command.new_memory_epoch:
            stored_old = row["tombstone_old_epoch"]
            if (
                current.active
                or current.tombstone_operation_id != command.tombstone_operation_id
                or (
                    stored_old is not None
                    and _decode_uint64(stored_old) != command.old_memory_epoch
                )
            ):
                raise MemoryConflict
            await _claim_tombstone_operation(self, current, require_existing=True)
            return current
        await _claim_tombstone_operation(self, desired, require_existing=False)
        await _replace_memory(
            self,
            desired,
            tombstone_old_epoch=command.old_memory_epoch,
        )
        return desired
