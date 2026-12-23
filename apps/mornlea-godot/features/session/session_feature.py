"""Display the host's confirmed Rust session and forward explicit join requests."""

from __future__ import annotations

from typing import Any

from py4godot.classes import gdclass
from py4godot.classes.Control import Control
from py4godot.classes.core import Dictionary
from py4godot.classes.Node import Node
from py4godot.utils.smart_cast import (  # type: ignore[import-not-found]
    register_cast_function,
)

# Features acquire the native bridge through `get_node` plus the identity cast
# because the pinned runtime cannot marshal project-class objects across
# script-module method boundaries.
register_cast_function("MornleaClientBridge", lambda bridge: bridge)

PHASE_DISCONNECTED = 5
PHASE_DISPLAY = {
    0: "Not ready",
    1: "Connecting",
    2: "Logging in",
    3: "Loading",
    4: "Play",
    PHASE_DISCONNECTED: "Disconnected",
}
RUST_PHASE = {
    "Disconnected": PHASE_DISCONNECTED,
    "Connecting": 1,
    "Handshaking": 2,
    "Admitted": 4,
    "Closing": PHASE_DISCONNECTED,
}


@gdclass
class session_feature(Control):
    """Display confirmed connection state from the host-owned Rust session."""

    _bridge: Node | None
    _epoch: int
    _phase_text: str
    _error_text: str
    _phase_label: Node | None
    _error_label: Node | None

    def _ready(self) -> None:
        self._bridge = None
        self._epoch = 0
        self._phase_label = self.get_node_or_null("PhaseLabel")
        self._error_label = self.get_node_or_null("ErrorLabel")
        self._set_display(PHASE_DISPLAY[0], "")

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "session" else "unexpected session feature ID"

    def bind_host(self, services_path: str) -> str:
        bridge = self.get_node_or_null(services_path)
        if bridge is None:
            return "the typed bridge service node is missing"
        if not bridge.has_method("open_core"):
            return "the Rust bridge core method is missing"
        self._bridge = bridge
        return ""

    def activate_feature(self, epoch: int) -> str:
        if self._bridge is None:
            return "activation before bind"
        self._epoch = epoch
        self._reset_display()
        return ""

    def reset_feature(self, epoch: int) -> None:
        self._epoch = epoch
        self._reset_display()

    def deactivate_feature(self) -> None:
        self._reset_display()
        self._bridge = None

    def request_connect(self, address: str) -> str:
        """Forward one explicit connection request to the application root."""
        if self._bridge is None:
            return "the typed bridge service is not bound"
        root = self.get_node_or_null("../..")
        if root is None or not root.has_method("request_connect"):
            return "the host connection handler is unavailable"
        reply = root.call("request_connect", address)
        return reply if isinstance(reply, str) else "Rust connection failed"

    def apply_rust_frame(self, frame: Any) -> str:
        """Observe the host's session without creating or polling another connection."""
        records = frame.get("session")
        if records.size() == 0:
            return ""
        session = records.get(0)
        terminal = session.get("terminal")
        phase = RUST_PHASE[session.get("phase")]
        error = ""
        if isinstance(terminal, Dictionary):
            phase = PHASE_DISCONNECTED
            cause = str(terminal.get("tag"))
            if cause != "LocalClose":
                detail = terminal.get("value")
                error = detail if isinstance(detail, str) else cause
        if self._phase_label is not None:
            self._phase_label.call("set_visible", not frame.get("admitted"))
        self._set_display(PHASE_DISPLAY[phase], error)
        return ""

    def phase_text(self) -> str:
        return self._phase_text

    def error_text(self) -> str:
        return self._error_text

    def _reset_display(self) -> None:
        if self._phase_label is not None:
            self._phase_label.call("set_visible", True)
        self._set_display(PHASE_DISPLAY[0], "")

    def _set_display(self, phase: str, error: str) -> None:
        self._phase_text = phase
        self._error_text = error
        self._apply_label(self._phase_label, phase)
        self._apply_label(self._error_label, error)

    def _apply_label(self, label: Node | None, text: str) -> None:
        if label is not None:
            label.call("set_text", text)
