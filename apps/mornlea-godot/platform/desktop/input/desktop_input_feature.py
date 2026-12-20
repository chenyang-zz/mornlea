"""Collect bounded desktop intent and pass only known client-core semantics."""

from __future__ import annotations

import json
import math
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from py4godot.classes.Node import WindowView

try:
    from py4godot.classes import gdclass
    from py4godot.classes.Node import Node
except ImportError:  # pragma: no cover - source-level input gate fallback

    def gdclass(value: Any) -> Any:  # type: ignore[misc]
        return value

    class Node:  # type: ignore[no-redef]
        pass


_RADIANS_PER_PIXEL = 0.0025
_PITCH_LIMIT = math.pi / 2 - 0.01

SUPPORTED_ACTIONS = frozenset(
    {
        "move_forward",
        "move_back",
        "move_left",
        "move_right",
        "jump",
        "sprint",
        "sneak",
        "primary",
        "secondary",
    }
)
LOCAL_ACTIONS = frozenset({"f5", "escape"})
UNSUPPORTED_ACTIONS = frozenset({"hotbar", "toggle_camera", "ui_cancel"})


def _finite(value: float) -> float:
    return value if math.isfinite(value) else 0.0


@gdclass
class desktop_input_feature(Node):
    """Own cursor/focus state and map Godot device state to semantic events."""

    _services: Node | None
    _window: WindowView | None
    _epoch: int
    _last_active: bool
    _playing: bool
    _look_changed: bool
    _capture_click: bool
    _captured: bool
    _focused: bool
    _yaw: float
    _pitch: float
    _intent: tuple[int, int, bool, bool, bool, bool, bool, float, float]
    _mouse_baseline: tuple[float, float] | None
    _f5_down: bool
    _escape_down: bool

    def _ready(self) -> None:
        self._last_active = False
        self._playing = False
        self._look_changed = False
        self._capture_click = False
        self._services = None
        self._window = None
        self._epoch = 0
        self._captured = False
        self._focused = True
        self._yaw = 0.0
        self._pitch = 0.0
        self._intent = (0, 0, False, False, False, False, False, 0.0, 0.0)
        self._mouse_baseline = None
        self._f5_down = False
        self._escape_down = False

    def validate_feature(self, feature_id: str) -> str:
        return (
            "" if feature_id == "platform.desktop.input" else "unexpected desktop-input feature ID"
        )

    def bind_host(self, services_path: str) -> str:
        services = self.get_node_or_null(services_path)
        if services is None:
            return "typed bridge service node is missing"
        # Production features bind the native bridge identity table. The
        # retired Python facade's host-protocol method is not a valid runtime
        # dependency for the input-to-session ownership path.
        if not services.has_method("feature_families_json"):
            return "typed bridge family identity is missing"
        self._services = services
        return ""

    def activate_feature(self, epoch: int) -> str:
        self._epoch = epoch
        self._focused = True
        self.refresh_mouse_baseline()
        return ""

    def reset_feature(self, epoch: int) -> None:
        self._epoch = epoch
        self.neutral_input()
        self._leave_scene()

    def deactivate_feature(self) -> None:
        self.neutral_input()
        self._leave_scene()
        self._services = None
        self._window = None
        self._epoch = 0
        self._f5_down = False
        self._escape_down = False

    def _exit_tree(self) -> None:
        self._window = None

    def _window_focused(self) -> bool:
        # Each get_window() constructs a new wrapper and all its signal objects.
        if self._window is None:
            self._window = self.get_window()
        return self._window.has_focus()

    def capture_cursor(self) -> None:
        from py4godot.classes.Input import Input, MouseMode

        Input.instance().set_mouse_mode(MouseMode.MOUSE_MODE_CAPTURED)
        self._captured = True
        self.refresh_mouse_baseline()

    def release_cursor(self) -> None:
        if self._captured:
            from py4godot.classes.Input import Input, MouseMode

            Input.instance().set_mouse_mode(MouseMode.MOUSE_MODE_VISIBLE)
        self._captured = False
        self._capture_click = False
        self._mouse_baseline = None

    def f5_down(self) -> bool:
        """Return the host-local camera-cycle level for edge handling."""
        return self._f5_down

    def escape_down(self) -> bool:
        """Return the host-local escape level without sending a command."""
        return self._escape_down

    def on_focus_changed(self, focused: bool) -> None:
        self._focused = focused
        if not focused:
            self.release_cursor()
            self.neutral_input()
        elif self._captured:
            self.refresh_mouse_baseline()

    def refresh_mouse_baseline(self) -> None:
        self._mouse_baseline = None

    def neutral_input(self) -> int:
        self._intent = (0, 0, False, False, False, False, False, 0.0, 0.0)
        return self._submit(*self._intent)

    def collect_input(self, source: Any) -> int:
        if not self._focused:
            return self.neutral_input()
        self._f5_down = bool(source.is_action_pressed("f5"))
        self._escape_down = bool(source.is_action_pressed("escape"))
        if self._escape_down:
            self.release_cursor()
            return self.neutral_input()
        move_x = int(source.is_action_pressed("move_right")) - int(
            source.is_action_pressed("move_left")
        )
        move_z = int(source.is_action_pressed("move_forward")) - int(
            source.is_action_pressed("move_back")
        )
        dx, dy = source.mouse_delta()
        if self._mouse_baseline is None:
            self._mouse_baseline = (float(dx), float(dy))
            dx = dy = 0.0
        self._yaw = _finite(self._yaw + float(dx))
        self._pitch = max(-1.5707964, min(1.5707964, _finite(self._pitch + float(dy))))
        return self.submit_semantic_intent(
            move_x,
            move_z,
            bool(source.is_action_pressed("jump")),
            bool(source.is_action_pressed("primary")),
            bool(source.is_action_pressed("secondary")),
            bool(source.is_action_pressed("sprint")),
            bool(source.is_action_pressed("sneak")),
            self._yaw,
            self._pitch,
        )

    def _leave_scene(self) -> None:
        self.release_cursor()
        self._last_active = False
        self._look_changed = False
        self._playing = False
        self._yaw = 0.0
        self._pitch = 0.0

    def apply_rust_frame(self, frame: Any) -> str:
        if not frame.get("admitted"):
            if self._playing:
                self._leave_scene()
            return ""
        if self._playing:
            return ""
        self._playing = True
        views = frame.get("player-view")
        if views.size():
            pose = views.get(0).get("confirmed_pose")
            self._yaw = pose.get("yaw")
            self._pitch = pose.get("pitch")
        self._focused = self._window_focused()
        if self._focused:
            self.capture_cursor()
        return ""

    def _input(self, event: Any) -> None:
        if not self._captured or not self._focused or not event.is_class("InputEventMouseMotion"):
            return
        delta = event.get_screen_relative()
        dx, dy = _finite(delta.x), _finite(delta.y)
        if dx or dy:
            self._yaw = math.remainder(self._yaw - dx * _RADIANS_PER_PIXEL, math.tau)
            pitch = self._pitch - dy * _RADIANS_PER_PIXEL
            self._pitch = max(-_PITCH_LIMIT, min(_PITCH_LIMIT, pitch))
            self._look_changed = True

    def _unhandled_input(self, event: Any) -> None:
        # The desktop catalog mounts the HUD after this node, so reverse input
        # dispatch lets the hotbar consume clicks before gameplay can recapture.
        if (
            not self._playing
            or self._captured
            or not event.is_class("InputEventMouseButton")
            or not event.is_action_pressed("primary")
            or not self._window_focused()
        ):
            return

        from py4godot.classes.Input import Input

        if not Input.instance().is_action_pressed("escape"):
            self.capture_cursor()
            self._capture_click = True

    def rust_input(self) -> str:
        """Sample the desktop actions and send a single neutral edge on release."""
        from py4godot.classes.Input import Input

        device = Input.instance()
        pressed = device.is_action_pressed
        self._focused = self._window_focused()
        if not self._focused or pressed("escape"):
            self.release_cursor()
        elif not pressed("primary"):
            self._capture_click = False
        active = self._captured
        x = int(pressed("move_right")) - int(pressed("move_left")) if active else 0
        z = int(pressed("move_forward")) - int(pressed("move_back")) if active else 0
        jump = active and pressed("jump")
        actions = {
            "primary": active and not self._capture_click and pressed("primary"),
            "eating": active and pressed("secondary"),
            "sprinting": active and pressed("sprint"),
            "sneaking": active and pressed("sneak"),
        }
        moving = bool(x or z or jump or any(actions.values()))
        if not moving and not self._last_active and not self._look_changed:
            return ""
        self._last_active = moving
        self._look_changed = False
        return json.dumps(
            {
                "movement": {"move_x": x, "move_z": z, "jump": jump},
                "look": {"yaw": self._yaw, "pitch": self._pitch},
                "actions": actions,
            }
        )

    def drive_input(self) -> int:
        """Submit the current bounded semantic intent before the host step."""
        if not self._focused:
            return self.neutral_input()
        return self._submit(*self._intent)

    def submit_semantic_intent(
        self,
        move_x: int,
        move_z: int,
        jump: bool,
        mining: bool,
        eating: bool,
        sprinting: bool,
        sneaking: bool,
        yaw: float,
        pitch: float,
    ) -> int:
        """Store and submit primitive intent so test drivers can drive input."""
        self._intent = (
            int(move_x),
            int(move_z),
            bool(jump),
            bool(mining),
            bool(eating),
            bool(sprinting),
            bool(sneaking),
            _finite(float(yaw)),
            max(-1.5707964, min(1.5707964, _finite(float(pitch)))),
        )
        return self._submit(*self._intent)

    def _submit(
        self,
        move_x: int,
        move_z: int,
        jump: bool,
        mining: bool,
        eating: bool,
        sprinting: bool,
        sneaking: bool,
        yaw: float,
        pitch: float,
    ) -> int:
        if self._services is None or not self._services.has_method("session_submit_semantic"):
            return 8
        result = self._services.call(
            "session_submit_semantic",
            move_x,
            move_z,
            jump,
            mining,
            eating,
            sprinting,
            sneaking,
            yaw,
            pitch,
        )
        return int(result) if isinstance(result, int) and not isinstance(result, bool) else 8
