"""Schema bootstrap and integrity verification for SQLiteMemoryStore."""

from __future__ import annotations

from typing import TYPE_CHECKING

from harness.domain.memory import StorageCorruption
from harness.persistence.sqlite_schema import (
    _EXPECTED_COLUMNS,
    _SCHEMA_DDL,
    _SCHEMA_VERSION,
    _normalize_sql,
)
from harness.store.memory_receipts import _validate_current_memory_receipts

if TYPE_CHECKING:
    from harness.store.sqlite_memory import SQLiteMemoryStore

_EXPECTED_FOREIGN_KEYS: dict[str, list[tuple[object, ...]]] = {
    "agent_schema": [],
    "namespace_lease_history": [],
    "namespace_leases": [
        (
            0,
            0,
            "namespace_lease_history",
            "lease_id",
            "lease_id",
            "NO ACTION",
            "NO ACTION",
            "NONE",
        )
    ],
    "companion_memory": [],
    "memory_operations": [
        (
            0,
            0,
            "namespace_lease_history",
            "commit_lease_id",
            "lease_id",
            "NO ACTION",
            "NO ACTION",
            "NONE",
        )
    ],
}


async def bootstrap_new_schema(store: SQLiteMemoryStore) -> None:
    """Create the canonical schema when the SQLite file did not previously exist."""

    async with store._write_transaction():
        objects = await store._fetchall(
            """
            SELECT type, name, tbl_name, sql FROM sqlite_master
            WHERE name NOT LIKE 'sqlite_%'
            """
        )
        user_version = await store._pragma_uint("PRAGMA user_version")
        if not objects and user_version == 0:
            for statement in _SCHEMA_DDL.values():
                await store._execute_statement(statement)
            await store._execute_statement(
                "INSERT INTO agent_schema (singleton, schema_version) VALUES (1, ?)",
                (_SCHEMA_VERSION,),
            )
            await store._execute_statement(f"PRAGMA user_version = {_SCHEMA_VERSION}")
        await validate_schema(store)


async def validate_schema(store: SQLiteMemoryStore) -> None:
    """Validate SQLite schema tables, columns, foreign keys, and memory receipts."""

    store._ensure_open()
    if await store._pragma_uint("PRAGMA foreign_keys") != 1:
        raise StorageCorruption
    if await store._pragma_uint("PRAGMA user_version") != _SCHEMA_VERSION:
        raise StorageCorruption

    objects = await store._fetchall(
        """
        SELECT type, name, tbl_name, sql FROM sqlite_master
        WHERE name NOT LIKE 'sqlite_%'
        ORDER BY type, name
        """
    )
    if len(objects) != len(_SCHEMA_DDL):
        raise StorageCorruption
    for row in objects:
        name = store._decode_text(row["name"])
        if (
            row["type"] != "table"
            or row["tbl_name"] != name
            or name not in _SCHEMA_DDL
            or not isinstance(row["sql"], str)
            or _normalize_sql(row["sql"]) != _normalize_sql(_SCHEMA_DDL[name])
        ):
            raise StorageCorruption

    for table, expected in _EXPECTED_COLUMNS.items():
        columns = await store._fetchall(f"PRAGMA table_xinfo({table})")
        if {store._decode_text(column["name"]) for column in columns} != expected or any(
            column["hidden"] != 0 for column in columns
        ):
            raise StorageCorruption

    table_rows = await store._fetchall("PRAGMA table_list")
    table_shapes = {
        store._decode_text(row["name"]): (row["type"], row["wr"], row["strict"])
        for row in table_rows
        if row["name"] in _EXPECTED_COLUMNS
    }
    if table_shapes != {table: ("table", 1, 1) for table in _EXPECTED_COLUMNS}:
        raise StorageCorruption

    version_rows = await store._fetchall("SELECT singleton, schema_version FROM agent_schema")
    if [tuple(row) for row in version_rows] != [(1, _SCHEMA_VERSION)]:
        raise StorageCorruption

    for table, foreign_key_rows_expected in _EXPECTED_FOREIGN_KEYS.items():
        rows = await store._fetchall(f"PRAGMA foreign_key_list({table})")
        if [tuple(row) for row in rows] != foreign_key_rows_expected:
            raise StorageCorruption
    if await store._fetchall("PRAGMA foreign_key_check"):
        raise StorageCorruption
    check = await store._fetchall("PRAGMA quick_check")
    if len(check) != 1 or tuple(check[0]) != ("ok",):
        raise StorageCorruption
    await _validate_current_memory_receipts(store)
