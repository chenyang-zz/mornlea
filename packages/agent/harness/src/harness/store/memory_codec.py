"""Binary field codecs, operation fingerprints, and record decoders for SQLite memory."""

from __future__ import annotations

import hashlib
import sqlite3
from typing import TYPE_CHECKING

from pydantic import TypeAdapter, ValidationError

from harness.domain.common import UINT64_MAX, UUIDv4
from harness.domain.memory import (
    AgentDomainFailure,
    LeaseIdentity,
    MemoryConflict,
    MemoryReconcile,
    MemoryRecord,
    MemoryStateNonzero,
    MemoryStateZero,
    StorageCorruption,
)

if TYPE_CHECKING:
    from harness.store.sqlite_memory import SQLiteMemoryStore

_UUID_ADAPTER = TypeAdapter(UUIDv4)


def _encode_uint64(value: int) -> bytes:
    if type(value) is not int or not 0 <= value <= UINT64_MAX:
        raise MemoryConflict
    return value.to_bytes(8, byteorder="big", signed=False)


def _decode_uint64(value: object) -> int:
    if not isinstance(value, bytes) or len(value) != 8:
        raise StorageCorruption
    return int.from_bytes(value, byteorder="big", signed=False)


def _encode_summary(value: str) -> bytes:
    try:
        encoded = value.encode("utf-8", errors="strict")
    except UnicodeEncodeError as error:
        raise MemoryConflict from error
    if len(encoded) > 2048 or b"\x00" in encoded:
        raise MemoryConflict
    return encoded


def _decode_summary(value: object) -> str:
    if not isinstance(value, bytes) or len(value) > 2048 or b"\x00" in value:
        raise StorageCorruption
    try:
        return value.decode("utf-8", errors="strict")
    except UnicodeDecodeError as error:
        raise StorageCorruption from error


def _fingerprint(domain: bytes, *fields: bytes) -> bytes:
    digest = hashlib.sha256()
    for field in (b"mornlea-memory-operation-v1", domain, *fields):
        digest.update(len(field).to_bytes(8, byteorder="big", signed=False))
        digest.update(field)
    return digest.digest()


def _text_bytes(value: str) -> bytes:
    try:
        return value.encode("ascii", errors="strict")
    except UnicodeEncodeError as error:
        raise MemoryConflict from error


def _decode_uuid(value: object) -> str:
    try:
        return _UUID_ADAPTER.validate_python(value)
    except ValidationError as error:
        raise StorageCorruption from error


def _commit_payload_fingerprint(
    namespace_id: str,
    companion_id: str,
    operation_id: str,
    lease_id: str,
    memory_epoch: int,
    base_revision: int,
    summary: bytes,
) -> bytes:
    return _fingerprint(
        b"commit",
        _text_bytes(namespace_id),
        _text_bytes(companion_id),
        _text_bytes(operation_id),
        _text_bytes(lease_id),
        _encode_uint64(memory_epoch),
        _encode_uint64(base_revision),
        summary,
    )


def _active_state_fingerprint(
    namespace_id: str,
    companion_id: str,
    memory_epoch: int,
    revision: int,
    operation_id: str,
    summary: bytes,
) -> bytes:
    return _fingerprint(
        b"active-state",
        _text_bytes(namespace_id),
        _text_bytes(companion_id),
        _encode_uint64(memory_epoch),
        _encode_uint64(revision),
        _text_bytes(operation_id),
        summary,
    )


def _tombstone_state_fingerprint(
    namespace_id: str,
    companion_id: str,
    memory_epoch: int,
    operation_id: str,
) -> bytes:
    return _fingerprint(
        b"tombstone-state",
        _text_bytes(namespace_id),
        _text_bytes(companion_id),
        _encode_uint64(memory_epoch),
        _text_bytes(operation_id),
    )


def _decode_record(store: SQLiteMemoryStore, row: sqlite3.Row) -> MemoryRecord:
    try:
        namespace_id = store._decode_text(row["namespace_id"])
        companion_id = store._decode_text(row["companion_id"])
        epoch = _decode_uint64(row["memory_epoch"])
        active_raw = row["active"]
        if type(active_raw) is not int or active_raw not in (0, 1):
            raise StorageCorruption
        if active_raw == 1:
            revision = _decode_uint64(row["revision"])
            summary = _decode_summary(row["summary"])
            operation_id = row["operation_id"]
            memory = (
                MemoryStateZero(revision=0, operation_id=None, summary="")
                if revision == 0
                else MemoryStateNonzero(
                    revision=revision,
                    operation_id=operation_id,
                    summary=summary,
                )
            )
            return MemoryRecord(
                namespace_id=namespace_id,
                companion_id=companion_id,
                memory_epoch=epoch,
                active=True,
                tombstone_operation_id=None,
                memory=memory,
            )
        old_epoch_raw = row["tombstone_old_epoch"]
        if old_epoch_raw is not None:
            old_epoch = _decode_uint64(old_epoch_raw)
            if old_epoch == UINT64_MAX or old_epoch + 1 != epoch:
                raise StorageCorruption
        return MemoryRecord(
            namespace_id=namespace_id,
            companion_id=companion_id,
            memory_epoch=epoch,
            active=False,
            tombstone_operation_id=row["tombstone_operation_id"],
            memory=None,
        )
    except AgentDomainFailure:
        raise
    except (KeyError, TypeError, ValidationError, ValueError):
        raise StorageCorruption from None


def _record_from_reconcile(desired: MemoryReconcile) -> MemoryRecord:
    return MemoryRecord(
        namespace_id=desired.namespace_id,
        companion_id=desired.companion_id,
        memory_epoch=desired.memory_epoch,
        active=desired.active,
        tombstone_operation_id=desired.tombstone_operation_id,
        memory=desired.mirror,
    )


def _require_namespace(identity: LeaseIdentity, namespace_id: str) -> None:
    if identity.namespace_id != namespace_id:
        raise MemoryConflict
