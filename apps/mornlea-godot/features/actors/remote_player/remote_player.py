"""Map typed remote-player snapshots onto a fixed Godot instance pool."""

from __future__ import annotations

from typing import Any

try:
    from py4godot.classes import gdclass
    from py4godot.classes.core import Vector3
    from py4godot.classes.Node import Node
except ImportError:  # pragma: no cover - source-level checks run without Godot

    def gdclass(value: Any) -> Any:  # type: ignore[misc]
        return value

    class Node:  # type: ignore[no-redef]
        pass

    class Vector3:  # type: ignore[no-redef]
        @staticmethod
        def new3(x: float, y: float, z: float) -> tuple[float, float, float]:
            return (x, y, z)


MAX_REMOTE_PLAYERS = 7


class _EntityValue:
    def __init__(
        self,
        player_id: str,
        dimension: int,
        position: tuple[float, float, float],
        yaw: float,
        pitch: float,
    ) -> None:
        self.player_id = player_id
        self.dimension = dimension
        self.position = position
        self.yaw = yaw
        self.pitch = pitch


@gdclass
class remote_player(Node):
    """Apply ordered remote-player updates to the seven-slot presentation pool."""

    _slots: list[Node]
    _player_slots: dict[str, int]
    _epoch: int
    _last_error: str
    _last_callback_units: int

    def _ready(self) -> None:
        self._slots = []
        for index in range(MAX_REMOTE_PLAYERS):
            slot = self.get_node_or_null(f"Player{index}")
            if slot is not None:
                self._slots.append(slot)
        self._player_slots = {}
        self._epoch = 0
        self._last_error = ""
        self._last_callback_units = 0
        self._clear_slots()

    def validate_pool(self) -> str:
        return (
            "" if len(self._slots) == MAX_REMOTE_PLAYERS else "the remote-player pool is incomplete"
        )

    def reset_feature(self, epoch: int) -> None:
        self._clear_slots()
        self._player_slots = {}
        self._epoch = epoch
        self._last_error = ""
        self._last_callback_units = 0

    def deactivate_feature(self) -> None:
        self.reset_feature(0)

    def apply_rust_frame(self, frame: Any) -> str:
        """Apply only the remote-player changes, retaining untouched slots."""
        if len(self._slots) != MAX_REMOTE_PLAYERS:
            return self._fail("the remote-player pool is incomplete")
        if not frame.get("admitted"):
            if self._player_slots:
                self._clear_presentation()
            return ""
        records = frame.get("actors")
        players = set(self._player_slots)
        changed: dict[str, _EntityValue] = {}
        for index in range(records.size()):
            record = records.get(index)
            if record.get("kind") != "RemotePlayer":
                continue
            raw = record.get("id").get("value")
            player_id = f"{raw[:8]}-{raw[8:12]}-{raw[12:16]}-{raw[16:20]}-{raw[20:]}"
            if record.get("header").get("operation") == "Remove":
                players.discard(player_id)
                changed.pop(player_id, None)
                continue
            position = record.get("position")
            yaw, pitch = record.get("yaw"), record.get("pitch")
            if not hasattr(position, "get") or type(yaw) is not float or type(pitch) is not float:
                return self._fail("the remote-player pose is incomplete")
            players.add(player_id)
            if len(players) > MAX_REMOTE_PLAYERS:
                return self._fail("the remote-player updates exceed the pool capacity")
            changed[player_id] = _EntityValue(
                player_id,
                record.get("dimension").get("value"),
                (position.get(0), position.get(1), position.get(2)),
                yaw,
                pitch,
            )
        self._apply_slots(players, list(changed.values()))
        return ""

    def _apply_slots(self, seen: set[str], entities: list[_EntityValue]) -> None:
        next_slots: dict[str, int] = {
            player_id: slot for player_id, slot in self._player_slots.items() if player_id in seen
        }
        free_slots = [
            index for index in range(MAX_REMOTE_PLAYERS) if index not in next_slots.values()
        ]
        for entity in entities:
            if entity.player_id not in next_slots:
                next_slots[entity.player_id] = free_slots.pop(0)
        by_slot = {next_slots[entity.player_id]: entity for entity in entities}
        retired_slots = set(self._player_slots.values()) - set(next_slots.values())
        callback_units = 0
        for slot_index, slot in enumerate(self._slots):
            current = by_slot.get(slot_index)
            if current is None:
                if slot_index in retired_slots:
                    slot.call("set_visible", False)
                    slot.set_meta("mornlea_player_id", "")
                    slot.set_meta("mornlea_dimension", -1)
                    callback_units += 1
                continue
            slot.call("set_position", Vector3.new3(*current.position))
            slot.call("set_rotation", Vector3.new3(current.pitch, current.yaw, 0.0))
            slot.call("set_visible", True)
            slot.set_meta("mornlea_player_id", current.player_id)
            slot.set_meta("mornlea_dimension", current.dimension)
            callback_units += 1
        self._player_slots = next_slots
        self._last_callback_units = callback_units
        self._last_error = ""

    def active_count(self) -> int:
        return len(self._player_slots)

    def last_callback_units(self) -> int:
        return self._last_callback_units

    def last_error(self) -> str:
        return self._last_error

    def _clear_presentation(self) -> None:
        self._clear_slots()
        self._player_slots = {}
        self._last_callback_units = 0

    def _clear_slots(self) -> None:
        for slot in self._slots:
            slot.call("set_visible", False)
            slot.set_meta("mornlea_player_id", "")
            slot.set_meta("mornlea_dimension", -1)

    def _fail(self, message: str) -> str:
        self._last_error = message
        return message
