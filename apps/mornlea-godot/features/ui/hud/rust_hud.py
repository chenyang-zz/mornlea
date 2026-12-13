"""Translate admitted Rust observations to the HUD presentation contract."""

from __future__ import annotations

from typing import Any

from py4godot.classes import gdclass
from py4godot.classes.Control import Control
from py4godot.classes.core import Dictionary
from py4godot.classes.Node import Node
from py4godot.utils.smart_cast import register_cast_function  # type: ignore[import-not-found]

register_cast_function("MornleaHud", lambda canvas: Node.cast(canvas))


@gdclass
class rust_hud(Control):
    """Own feature lifecycle and input routing, independently of the canvas."""

    def _ready(self) -> None:
        self._canvas = self.get_node("Canvas")
        self._active = False
        self._admitted = False
        self._blocked = False
        self._container_open = False
        self._host: Node | None = None

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "ui" else "unexpected HUD feature ID"

    def bind_host(self, _services_path: str) -> str:
        self._host = self.get_node("..")
        if not self._host.has_method("select_hotbar"):
            return "HUD selection handler unavailable"
        if not self._canvas.call("assets_ready"):
            return "HUD atlas unavailable"
        return ""

    def activate_feature(self, epoch: int) -> str:
        self.reset_feature(epoch)
        self._active = True
        return ""

    def reset_feature(self, _epoch: int) -> None:
        self._blocked = False
        self._clear()

    def deactivate_feature(self) -> None:
        self._active = False
        self._clear()
        self._host = None

    def _clear(self) -> None:
        self._admitted = False
        self._container_open = False
        self._canvas.call("clear_hud")

    def set_ui_blocked(self, blocked: bool) -> None:
        """A menu, chat prompt or another modal surface owns input."""
        self._blocked = blocked
        self._canvas.call("set_ui_blocked", blocked or self._container_open)

    def request_slot(self, slot: int) -> None:
        queued = (
            self._active
            and self._admitted
            and not self._blocked
            and not self._container_open
            and self._host is not None
            and self._host.call("select_hotbar", slot)
        )
        if not queued:
            # Defer the response until the emitting Rust borrow is released.
            self._canvas.call_deferred("reject_slot", slot)

    def apply_typed_frame(self, frame: Any) -> None:
        """Only forward changed views. No transport token or full frame reaches the canvas."""
        if not self._active:
            return
        admitted = False
        container = self._container_open
        patch = None
        families = frame.get("families")
        for index in range(families.size()):
            family = families.get(index)
            name = family.get("key").get("logical_name")
            records = family.get("records")
            if name == "session" and records.size() == 1:
                session = records.get(0)
                admitted = session.get("phase") == "Admitted" and session.get("terminal") is None
            if name not in ("inventory-ui", "world-ui"):
                continue
            for i in range(records.size()):
                record = records.get(i)
                view = record.get("view")
                tag = view.get("tag")
                if tag in ("Chest", "Furnace", "Closed"):
                    container = (
                        tag != "Closed" and record.get("header").get("operation") == "Upsert"
                    )
                if tag not in ("Inventory", "Survival"):
                    continue
                if patch is None:
                    patch = Dictionary.new0()
                # An empty dictionary removes one view. Omission retains its last value.
                value = view.get("value")
                if record.get("header").get("operation") == "Remove":
                    value = Dictionary.new0()
                if not patch.set(tag.lower(), value):
                    self._clear()
                    return
        if not admitted:
            if self._admitted:
                self._clear()
            return
        if patch is not None and not self._canvas.call("apply_hud", patch):
            self._clear()
            return
        if not self._admitted or container != self._container_open:
            self._container_open = container
            self.set_ui_blocked(self._blocked)
        self._admitted = True
