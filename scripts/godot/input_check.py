from __future__ import annotations

import importlib.util
import json
import math
import pathlib
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/mornlea-godot/platform/desktop/input/desktop_input_feature.py"
spec = importlib.util.spec_from_file_location("desktop_input_feature", SOURCE)
assert spec and spec.loader
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class FakeSource:
    def __init__(
        self, pressed: set[str] | None = None, delta: tuple[float, float] = (0, 0)
    ):
        self.pressed = pressed or set()
        self.delta = delta
        self.just_pressed: set[str] = set()

    def is_action_pressed(self, name: str) -> bool:
        return name in self.pressed

    def is_action_just_pressed(self, name: str) -> bool:
        return name in self.just_pressed

    def mouse_delta(self) -> tuple[float, float]:
        return self.delta


class FakeServices:
    def __init__(self) -> None:
        self.submissions: list[tuple[object, ...]] = []

    def has_method(self, name: str) -> bool:
        return name in {"feature_families_json", "session_submit_semantic"}

    def call(self, name: str, *arguments: object) -> int:
        assert name == "session_submit_semantic"
        self.submissions.append(arguments)
        return 0


class InputContractTests(unittest.TestCase):
    def setUp(self):
        self.device = FakeSource()
        self.modes = []
        self.device.set_mouse_mode = self.modes.append
        self.focused = True
        self.enterContext(
            patch.dict(
                sys.modules,
                {
                    "py4godot.classes.Input": SimpleNamespace(
                        Input=SimpleNamespace(instance=lambda: self.device),
                        MouseMode=SimpleNamespace(
                            MOUSE_MODE_CAPTURED=2, MOUSE_MODE_VISIBLE=0
                        ),
                    )
                },
            )
        )

    def make_feature(self):
        feature = module.desktop_input_feature.__new__(module.desktop_input_feature)
        feature.get_window = lambda: SimpleNamespace(has_focus=lambda: self.focused)
        feature._ready()
        return feature

    @staticmethod
    def bind(feature, services):
        feature.get_node_or_null = lambda _path: services
        return feature.bind_host("Bridge")

    @staticmethod
    def mouse(dx, dy):
        return SimpleNamespace(
            is_class=lambda name: name == "InputEventMouseMotion",
            get_screen_relative=lambda: SimpleNamespace(x=dx, y=dy),
        )

    @staticmethod
    def primary_click():
        return SimpleNamespace(
            is_class=lambda name: name == "InputEventMouseButton",
            is_action_pressed=lambda name: name == "primary",
        )

    @staticmethod
    def join(feature, yaw=0.0, pitch=0.0):
        record = {"confirmed_pose": {"yaw": yaw, "pitch": pitch}}
        views = SimpleNamespace(size=lambda: 1, get=lambda _i: record)
        feature.apply_rust_frame({"admitted": True, "player-view": views})

    def test_focus_is_sampled_live_from_one_window_per_tree_entry(self):
        feature = self.make_feature()
        with patch.object(feature, "get_window", wraps=feature.get_window) as lookup:
            self.join(feature)
            for _ in range(20):
                self.assertEqual(feature.rust_input(), "")
            self.focused = False
            feature.rust_input()
            self.assertEqual(self.modes, [2, 0])
            lookup.assert_called_once_with()
            feature._exit_tree()
            self.focused = True
            feature._unhandled_input(self.primary_click())
            self.assertEqual(self.modes, [2, 0, 2])
            self.assertEqual(lookup.call_count, 2)
            feature.deactivate_feature()
            self.assertIsNone(feature._window)
            self.assertEqual(feature.activate_feature(2), "")
            self.join(feature)
            self.assertEqual(lookup.call_count, 3)

    def test_stationary_look_is_sent_once_and_reused_for_mining(self):
        feature = self.make_feature()
        self.join(feature, yaw=0.4, pitch=-0.1)
        self.assertEqual(self.modes, [2])
        self.assertEqual(feature.rust_input(), "")
        feature._input(self.mouse(40, 20))
        feature._input(self.mouse(40, 40))
        update = json.loads(feature.rust_input())
        self.assertFalse(any(update["movement"].values()))
        self.assertFalse(any(update["actions"].values()))
        self.assertAlmostEqual(update["look"]["yaw"], 0.2)
        self.assertAlmostEqual(update["look"]["pitch"], -0.25)
        self.assertEqual(feature.rust_input(), "")
        self.device.pressed.add("primary")
        self.assertEqual(json.loads(feature.rust_input())["look"], update["look"])
        feature._input(self.mouse(0, 100000))
        aim = json.loads(feature.rust_input())["look"]["pitch"]
        self.assertTrue(-math.pi / 2 < aim < -1.5)
        feature.apply_rust_frame({"admitted": False})
        self.assertEqual(self.modes, [2, 0])
        self.join(feature)
        self.assertEqual(
            json.loads(feature.rust_input())["look"], {"yaw": 0.0, "pitch": 0.0}
        )

    def test_escape_and_focus_loss_release_mouse_and_recapture_does_not_mine(self):
        feature = self.make_feature()
        self.join(feature)
        self.device.pressed.add("move_forward")
        self.assertEqual(json.loads(feature.rust_input())["movement"]["move_z"], 1)
        self.focused = False
        self.assertFalse(any(json.loads(feature.rust_input())["movement"].values()))
        self.focused = True
        feature._input(self.mouse(200, 200))
        self.device.pressed = {"primary"}
        feature._unhandled_input(self.primary_click())
        self.assertEqual(feature.rust_input(), "")
        self.assertEqual(feature.rust_input(), "")
        self.device.pressed.clear()
        self.assertEqual(feature.rust_input(), "")
        self.device.pressed.add("primary")
        intent = json.loads(feature.rust_input())
        self.assertTrue(intent["actions"]["primary"])
        self.assertEqual(intent["look"], {"yaw": 0.0, "pitch": 0.0})
        self.device.pressed.add("escape")
        self.assertFalse(json.loads(feature.rust_input())["actions"]["primary"])
        self.assertEqual(self.modes, [2, 0, 2, 0])

    def test_handled_hotbar_clicks_keep_cursor_visible_after_escape(self):
        feature = self.make_feature()
        self.join(feature)
        self.device.pressed = {"escape"}
        self.assertEqual(feature.rust_input(), "")
        self.device.pressed.clear()
        for _ in range(2):
            # The HUD consumes the event, but Godot still updates global Input.
            self.device.pressed = {"primary"}
            self.device.just_pressed = {"primary"}
            self.assertEqual(feature.rust_input(), "")
            self.assertEqual(self.modes, [2, 0])
            self.device.pressed.clear()
            self.device.just_pressed.clear()
            self.assertEqual(feature.rust_input(), "")

    def test_held_mining_button_cannot_recapture_after_escape_or_focus_loss(self):
        for release in ("escape", "focus"):
            with self.subTest(release=release):
                self.modes.clear()
                feature = self.make_feature()
                self.join(feature)
                self.device.pressed = {"primary"}
                self.assertTrue(json.loads(feature.rust_input())["actions"]["primary"])
                if release == "escape":
                    self.device.pressed.add("escape")
                else:
                    self.focused = False
                self.assertFalse(json.loads(feature.rust_input())["actions"]["primary"])
                self.focused = True
                self.device.pressed.discard("escape")
                self.assertEqual(feature.rust_input(), "")
                self.device.pressed.clear()
                self.assertEqual(feature.rust_input(), "")
                self.assertEqual(self.modes, [2, 0])
                self.device.pressed.add("primary")
                feature._unhandled_input(self.primary_click())
                self.assertEqual(feature.rust_input(), "")
                self.assertEqual(self.modes, [2, 0, 2])

    def test_semantic_actions_and_unsupported_actions(self):
        self.assertEqual(
            module.SUPPORTED_ACTIONS - module.UNSUPPORTED_ACTIONS,
            module.SUPPORTED_ACTIONS,
        )
        self.assertEqual(module.LOCAL_ACTIONS, {"f5", "escape"})
        self.assertIn("hotbar", module.UNSUPPORTED_ACTIONS)
        self.assertNotIn("touch", " ".join(module.SUPPORTED_ACTIONS))

    def test_bind_accepts_the_native_bridge_identity(self):
        feature = self.make_feature()
        self.assertEqual(self.bind(feature, FakeServices()), "")

    def test_desktop_actions_encode_movement_buttons_and_mouse(self):
        feature = self.make_feature()
        services = FakeServices()
        self.assertEqual(self.bind(feature, services), "")
        self.assertEqual(
            feature.collect_input(
                FakeSource(
                    {"move_forward", "move_right", "jump", "sprint", "primary"}, (4, -2)
                )
            ),
            0,
        )
        self.assertEqual(
            services.submissions[-1], (1, 1, True, True, False, True, False, 0.0, 0.0)
        )

    def test_focus_loss_is_neutral_and_recapture_discards_baseline(self):
        feature = self.make_feature()
        services = FakeServices()
        self.assertEqual(self.bind(feature, services), "")
        feature.capture_cursor()
        feature.collect_input(FakeSource(delta=(100, 100)))
        feature.on_focus_changed(False)
        neutral = feature.collect_input(FakeSource({"jump"}, (99, 99)))
        self.assertEqual(neutral, 0)
        self.assertEqual(
            services.submissions[-1],
            (0, 0, False, False, False, False, False, 0.0, 0.0),
        )
        feature.on_focus_changed(True)
        first = feature.collect_input(FakeSource(delta=(9, 9)))
        self.assertEqual(first, 0)
        self.assertEqual(services.submissions[-1][-2:], (0.0, 0.0))

    def test_drive_input_repeats_the_latest_primitive_intent(self):
        feature = self.make_feature()
        services = FakeServices()
        self.assertEqual(self.bind(feature, services), "")
        feature.submit_semantic_intent(
            1, -1, True, True, False, True, False, 3.5, -0.25
        )
        services.submissions.clear()

        self.assertEqual(feature.drive_input(), 0)
        self.assertEqual(
            services.submissions,
            [(1, -1, True, True, False, True, False, 3.5, -0.25)],
        )

    def test_f5_and_escape_are_local_actions(self):
        feature = self.make_feature()
        services = FakeServices()
        self.assertEqual(self.bind(feature, services), "")
        feature.capture_cursor()
        feature.collect_input(FakeSource({"f5"}))
        self.assertTrue(feature.f5_down())
        feature.collect_input(FakeSource({"escape"}, (12, 12)))
        self.assertTrue(feature.escape_down())
        self.assertEqual(
            services.submissions[-1],
            (0, 0, False, False, False, False, False, 0.0, 0.0),
        )


if __name__ == "__main__":
    unittest.main()
