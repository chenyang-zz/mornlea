"""Map confirmed environment values onto the Godot world environment."""

from __future__ import annotations

from typing import Any

try:
    from py4godot.classes import gdclass
    from py4godot.classes.Node import Node
except ImportError:  # pragma: no cover - source-level checks run without Godot

    def gdclass(value: Any) -> Any:  # type: ignore[misc]
        return value

    class Node:  # type: ignore[no-redef]
        pass


WEATHER_CLEAR = 0
WEATHER_RAIN = 1
WEATHER_THUNDER = 2


@gdclass
class environment_feature(Node):
    """Display confirmed environment data without simulating the world."""

    _world_environment: Node | None
    _active: bool
    _last_error: str
    _weather: int
    _season: int

    def _ready(self) -> None:
        self._world_environment = self.get_node_or_null("WorldEnvironment")
        self._active = False
        self._last_error = ""
        self._weather = WEATHER_CLEAR
        self._season = 0

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "world.environment" else "unexpected environment feature ID"

    def bind_host(self, _services_path: str) -> str:
        if self._world_environment is None:
            return "the WorldEnvironment node is missing"
        return ""

    def activate_feature(self, _epoch: int) -> str:
        if self._world_environment is None:
            return "environment activation before bind"
        self._active = True
        return ""

    def reset_feature(self, _epoch: int) -> None:
        self._last_error = ""
        self._clear()

    def deactivate_feature(self) -> None:
        self._active = False
        self._world_environment = None

    def apply_rust_frame(self, frame: Any) -> str:
        if not self._active:
            return ""
        if not frame.get("admitted"):
            self._clear()
            return ""
        records = frame.get("world-ui")
        for index in range(records.size() - 1, -1, -1):
            view = records.get(index).get("view")
            if view.get("tag") == "Environment":
                state = view.get("value")
                self._weather = ("Clear", "Rain", "Thunder").index(state.get("weather"))
                self._season = ("Spring", "Summer", "Autumn", "Winter").index(state.get("season"))
                # The Rust projection supplies no sky RGB or daylight value.
                # Leave the scene and terrain materials at their authored defaults.
                break
        return ""

    def weather_kind(self) -> int:
        return self._weather

    def season_kind(self) -> int:
        return self._season

    def last_error(self) -> str:
        return self._last_error

    def _clear(self) -> None:
        self._weather = WEATHER_CLEAR
        self._season = 0
