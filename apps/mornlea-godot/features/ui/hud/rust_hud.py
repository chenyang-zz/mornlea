"""Translate admitted Rust observations to the HUD presentation contract."""

from __future__ import annotations

from typing import Any

from py4godot.classes import gdclass
from py4godot.classes.Control import Control
from py4godot.classes.core import Dictionary
from py4godot.classes.Node import Node
from py4godot.utils.smart_cast import register_cast_function

register_cast_function("MornleaHud", lambda canvas: Node.cast(canvas))


@gdclass
class rust_hud(Control):
    """Own feature lifecycle and input routing, independently of the canvas."""

    def _ready(self) -> None:
        self._canvas: Node | None = self.get_node_or_null("Canvas")
        self._active = False
        self._admitted = False
        self._blocked = False
        self._container_open = False
        self._canvas_blocked: bool | None = None
        self._host: Node | None = None

    def _exit_tree(self) -> None:
        self._active = False
        self._blocked = False
        self._clear()
        self._sync_blocked()
        self._host = None
        self._canvas = None

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "ui" else "unexpected HUD feature ID"

    def bind_host(self, _services_path: str) -> str:
        host = self.get_node_or_null("..")
        if host is None or not host.has_method("select_hotbar"):
            return "HUD selection handler unavailable"
        if self._canvas is None or not self._canvas.call("assets_ready"):
            return "HUD atlas unavailable"
        self._host = host
        return ""

    def activate_feature(self, epoch: int) -> str:
        self.reset_feature(epoch)
        self._active = True
        return ""

    def reset_feature(self, _epoch: int) -> None:
        self._blocked = False
        self._clear()
        self._sync_blocked()

    def deactivate_feature(self) -> None:
        self._active = False
        self._blocked = False
        self._clear()
        self._sync_blocked()
        self._host = None

    def _clear(self) -> None:
        self._admitted = False
        self._container_open = False
        if self._canvas is not None:
            self._canvas.call("clear_hud")
        self._sync_blocked()

    def _sync_blocked(self) -> None:
        effective = self._blocked or self._container_open
        if self._canvas is not None and self._canvas_blocked != effective:
            self._canvas_blocked = effective
            self._canvas.call("set_ui_blocked", effective)

    def set_ui_blocked(self, blocked: bool) -> None:
        """A menu, chat prompt or another modal surface owns input."""
        self._blocked = blocked
        self._sync_blocked()

    def request_slot(self, slot: int) -> None:
        queued = (
            self._active
            and self._admitted
            and not self._blocked
            and not self._container_open
            and self._host is not None
            and self._host.call("select_hotbar", slot)
        )
        if not queued and self._canvas is not None:
            # Defer the response until the emitting Rust borrow is released.
            self._canvas.call_deferred("reject_slot", slot)

    def apply_typed_frame(self, frame: Any) -> None:
        """Only forward changed views. No transport token or full frame reaches the canvas."""
        if not self._active or self._canvas is None:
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
                if name == "inventory-ui" and tag in ("Chest", "Furnace", "Closed"):
                    container = (
                        tag != "Closed" and record.get("header").get("operation") == "Upsert"
                    )
                if not (
                    (name == "inventory-ui" and tag == "Inventory")
                    or (name == "world-ui" and tag == "Survival")
                ):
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
        if not self._admitted or container != self._container_open:
            self._container_open = container
            self._sync_blocked()
        if patch is not None and not self._canvas.call("apply_hud", patch):
            self._clear()
            return
        self._admitted = True
