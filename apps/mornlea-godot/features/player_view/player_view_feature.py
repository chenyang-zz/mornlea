"""Own camera and mining-overlay presentation lifecycle without prediction semantics."""

from __future__ import annotations

from typing import Any

from py4godot.classes import gdclass
from py4godot.classes.Node import Node


@gdclass
class player_view_feature(Node):
    """Reserve the independently replaceable player-view presentation boundary."""

    _services: Node | None
    _camera: Node | None
    _overlay: Node | None
    _epoch: int

    def _ready(self) -> None:
        self._services = None
        self._camera = self.get_node_or_null("Camera")
        self._overlay = self.get_node_or_null("MiningOverlay")
        self._epoch = 0

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "player_view" else "unexpected player-view feature ID"

    def bind_host(self, services_path: str) -> str:
        # Child components receive the bridge path and acquire the typed node
        # themselves; project-class objects do not cross Python module calls.
        for component in (self._camera, self._overlay):
            if component is None:
                return "player-view components are missing"
            failure = component.call("bind_host", services_path)
            if not isinstance(failure, str) or failure:
                return failure if isinstance(failure, str) else "player-view bind failed"
        self._services = self.get_node_or_null(services_path)
        if self._services is None:
            return "typed bridge service node is missing"
        return ""

    def activate_feature(self, epoch: int) -> str:
        self._epoch = epoch
        for component in (self._camera, self._overlay):
            if component is None:
                return "activation before player-view bind"
            failure = component.call("activate_feature", epoch)
            if isinstance(failure, str) and failure:
                return failure
        return ""

    def reset_feature(self, epoch: int) -> None:
        self._epoch = epoch
        for component in (self._camera, self._overlay):
            if component is not None:
                component.call("reset_feature", epoch)

    def deactivate_feature(self) -> None:
        for component in (self._overlay, self._camera):
            if component is not None:
                component.call("deactivate_feature")
        self._services = None
        self._epoch = 0

    def set_ui_blocked(self, blocked: bool) -> None:
        for component in (self._camera, self._overlay):
            if component is not None:
                component.call("set_ui_blocked", blocked)

    def apply_rust_frame(self, frame: Any) -> str:
        if self._camera is None or self._overlay is None:
            return "player-view components are missing"
        failure = self._camera.call("apply_rust_frame", frame)
        if failure != "":
            return failure if isinstance(failure, str) else "camera apply failed"
        self._overlay.call("apply_player_view", frame)
        return ""
