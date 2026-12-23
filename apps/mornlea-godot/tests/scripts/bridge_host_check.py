"""Verify Py4Godot coexistence with MornleaClientBridge directly."""

from __future__ import annotations

from py4godot.classes import gdclass
from py4godot.classes.Node import Node
from py4godot.utils.smart_cast import (  # type: ignore[import-not-found]
    register_cast_function,
)

register_cast_function("MornleaClientBridge", lambda bridge: bridge)


@gdclass
class bridge_host_check(Node):
    """Verify native identity and Rust facade presence through Py4Godot."""

    def _ready(self) -> None:
        bridge = self.get_node("ClientBridge")
        failures: list[str] = []
        _expect(bridge is not None, "ClientBridge node is missing", failures)
        if bridge is not None:
            _expect(bridge.call("godot_api_major") == 4, "Godot API major mismatch", failures)
            _expect(bridge.call("godot_api_minor") == 7, "Godot API minor mismatch", failures)
            _expect(
                bridge.call("godot_rust_version") == "0.5.5",
                "godot-rust version mismatch",
                failures,
            )
            _expect(
                bridge.call("supports_godot_api", 4, 7) is True,
                "Godot API 4.7 rejected",
                failures,
            )
            _expect(
                bridge.call("supports_godot_api", 4, 6) is False,
                "wrong Godot API accepted",
                failures,
            )
            _expect(
                bridge.call("lifecycle_stage") == "main-loop",
                "lifecycle stage mismatch",
                failures,
            )
            for method in ("open_core", "pull_scene_frame", "present_terrain"):
                _expect(
                    bridge.has_method(method),
                    f"Rust facade method is missing: {method}",
                    failures,
                )
        if failures:
            for failure in failures:
                print(f"Python bridge host check failed: {failure}")
            self.get_tree().quit(1)
            return
        print("Python bridge host check passed.")
        self.get_tree().quit(0)


def _expect(condition: bool, message: str, failures: list[str]) -> None:
    if not condition:
        failures.append(message)
