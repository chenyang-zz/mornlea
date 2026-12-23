"""Map the typed runtime camera snapshot onto one Godot Camera3D."""

from __future__ import annotations

import math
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


# client_core publishes the player's base position. Mining rays add the
# same domain::mining::DEFAULT_EYE_HEIGHT before tracing from that point.
EYE_HEIGHT = 1.62


def _number(value: object) -> float | None:
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        result = float(value)
        return result if math.isfinite(result) else None
    return None


@gdclass
class camera_feature(Node):
    """Own only the Godot-side camera mapping and its bounded presentation state."""

    _bridge: Node | None
    _camera: Node | None
    _ui_blocked: bool
    _ready_state: bool
    _last_error: str
    _apply_count: int

    def _ready(self) -> None:
        self._bridge = None
        self._camera = self.get_node_or_null("Camera3D")
        self._ui_blocked = False
        self._ready_state = False
        self._last_error = ""
        self._apply_count = 0
        self._set_visible(False)

    def bind_host(self, bridge_path: str) -> str:
        bridge = self.get_node_or_null(bridge_path)
        if bridge is None or not bridge.has_method("pull_scene_frame"):
            return "the Rust scene frame bridge is missing"
        if self._camera is None:
            return "the Camera3D presentation node is missing"
        self._bridge = bridge
        return ""

    def activate_feature(self, _epoch: int) -> str:
        if self._bridge is None:
            return "camera activation before bind"
        self._hide_for_boundary()
        return ""

    def reset_feature(self, _epoch: int) -> None:
        self._hide_for_boundary()

    def deactivate_feature(self) -> None:
        self._hide_for_boundary()
        self._bridge = None

    def set_ui_blocked(self, blocked: bool) -> None:
        self._ui_blocked = blocked
        if blocked:
            self._hide_for_boundary()

    def apply_rust_frame(self, frame: Any) -> str:
        records = frame.get("player-view")
        if not frame.get("admitted") or self._ui_blocked:
            self._hide_for_boundary()
            return ""
        if records.size() == 0:
            return ""
        if self._camera is None:
            return self._fail("the Camera3D presentation node is missing")
        view = records.get(0)
        ray = view.get("look_ray")
        # A nil value read back from a Py4Godot Dictionary can be an integer.
        if hasattr(ray, "get"):
            origin = ray.get("origin")
            look = ray.get("look")
        else:
            look = view.get("predicted_pose")
            if not hasattr(look, "get"):
                look = view.get("confirmed_pose")
            origin = look.get("position")
        eye_height = _number(view.get("eye_height"))
        if eye_height is None:
            eye_height = EYE_HEIGHT
        eye = Vector3.new3(origin.get(0), origin.get(1) + eye_height, origin.get(2))
        # Rust's look_direction and Camera3D both face -Z at zero yaw and
        # rotate upwards for positive pitch. Keep the scene's lens settings.
        rotation = Vector3.new3(look.get("pitch"), look.get("yaw"), 0.0)
        self._camera.call("set_position", eye)
        self._camera.call("set_rotation", rotation)
        self._camera.call("set_current", True)
        self._ready_state = True
        self._last_error = ""
        self._apply_count += 1
        return ""

    def camera_ready(self) -> bool:
        return self._ready_state

    def last_error(self) -> str:
        return self._last_error

    def apply_count(self) -> int:
        return self._apply_count

    def _hide_for_boundary(self) -> None:
        self._ready_state = False
        self._set_visible(False)

    def _set_visible(self, visible: bool) -> None:
        if self._camera is not None:
            self._camera.call("set_current", visible)

    def _fail(self, message: str) -> str:
        self._hide_for_boundary()
        self._last_error = message
        return message
