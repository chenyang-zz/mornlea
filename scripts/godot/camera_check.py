from __future__ import annotations

import importlib.util
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/mornlea-godot/features/player_view/camera/camera_feature.py"
SCENE = ROOT / "apps/mornlea-godot/features/player_view/camera/camera.tscn"
spec = importlib.util.spec_from_file_location("mornlea_camera_feature", SOURCE)
assert spec and spec.loader
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class FakeArray:
    def __init__(self, items: list[object]) -> None:
        self._items = items

    def size(self) -> int:
        return len(self._items)

    def get(self, index: int) -> object:
        return self._items[index]


class FakeCamera:
    def __init__(self) -> None:
        self.calls: list[tuple[str, object]] = []

    def call(self, name: str, *args: object) -> None:
        self.calls.append((name, args[0] if len(args) == 1 else args))


class FakeBridge:
    def __init__(self, methods: set[str] | None = None) -> None:
        self._methods = {"pull_scene_frame"} if methods is None else methods

    def has_method(self, name: str) -> bool:
        return name in self._methods


def rust_frame(
    views: list[dict[str, object]], *, admitted: bool = True
) -> dict[str, object]:
    return {"admitted": admitted, "player-view": FakeArray(views)}


class CameraMappingTests(unittest.TestCase):
    def make_feature(
        self,
        *,
        camera: FakeCamera | None = None,
        bridge: FakeBridge | None = None,
        with_camera: bool = True,
    ):
        feature = module.camera_feature.__new__(module.camera_feature)
        nodes: dict[str, object | None] = {
            "Camera3D": camera
            if camera is not None
            else (FakeCamera() if with_camera else None),
            "Bridge": bridge,
        }
        feature.get_node_or_null = lambda path: nodes.get(path)
        feature._ready()
        return feature, nodes["Camera3D"]

    def test_bind_host_requires_pull_scene_frame_and_camera(self) -> None:
        feature, camera = self.make_feature(bridge=None)
        self.assertNotEqual(feature.bind_host("Bridge"), "")
        self.assertNotEqual(feature.activate_feature(1), "")

        feature, _ = self.make_feature(bridge=FakeBridge(set()))
        self.assertNotEqual(feature.bind_host("Bridge"), "")

        feature, _ = self.make_feature(bridge=FakeBridge(), with_camera=False)
        self.assertNotEqual(feature.bind_host("Bridge"), "")

        feature, camera = self.make_feature(bridge=FakeBridge())
        assert isinstance(camera, FakeCamera)
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")
        self.assertFalse(feature.camera_ready())
        self.assertEqual(camera.calls[-1], ("set_current", False))

    def test_apply_rust_frame_uses_look_ray_and_eye_height_override(self) -> None:
        feature, camera = self.make_feature(bridge=FakeBridge())
        assert isinstance(camera, FakeCamera)
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")

        view = {
            "look_ray": {
                "origin": FakeArray([1.0, 64.0, -2.0]),
                "look": {"yaw": 0.5, "pitch": -0.2},
            },
            "predicted_pose": {
                "position": FakeArray([9.0, 9.0, 9.0]),
                "yaw": 0.0,
                "pitch": 0.0,
            },
            "confirmed_pose": {
                "position": FakeArray([8.0, 8.0, 8.0]),
                "yaw": 0.0,
                "pitch": 0.0,
            },
            "eye_height": 1.27,
        }
        self.assertEqual(feature.apply_rust_frame(rust_frame([view])), "")
        self.assertTrue(feature.camera_ready())
        self.assertEqual(feature.apply_count(), 1)
        self.assertEqual(feature.last_error(), "")
        calls = dict(camera.calls)
        self.assertEqual(calls["set_position"], (1.0, 65.27, -2.0))
        self.assertEqual(calls["set_rotation"], (-0.2, 0.5, 0.0))
        self.assertEqual(calls["set_current"], True)

    def test_apply_rust_frame_falls_back_to_predicted_confirmed_and_default_eye_height(
        self,
    ) -> None:
        feature, camera = self.make_feature(bridge=FakeBridge())
        assert isinstance(camera, FakeCamera)

        predicted_view = {
            # Py4Godot nil values read back from Dictionary can be integer 0.
            "look_ray": 0,
            "predicted_pose": {
                "position": FakeArray([2.0, 60.0, 3.0]),
                "yaw": -0.75,
                "pitch": 0.3,
            },
            "confirmed_pose": {
                "position": FakeArray([10.0, 10.0, 10.0]),
                "yaw": 0.0,
                "pitch": 0.0,
            },
            "eye_height": None,
        }
        self.assertEqual(feature.apply_rust_frame(rust_frame([predicted_view])), "")
        calls = dict(camera.calls)
        self.assertEqual(calls["set_position"], (2.0, 60.0 + module.EYE_HEIGHT, 3.0))
        self.assertEqual(calls["set_rotation"], (0.3, -0.75, 0.0))

        confirmed_view = {
            "look_ray": None,
            "predicted_pose": 0,
            "confirmed_pose": {
                "position": FakeArray([-4.0, 70.0, 5.0]),
                "yaw": 1.25,
                "pitch": -0.1,
            },
            "eye_height": float("nan"),
        }
        self.assertEqual(feature.apply_rust_frame(rust_frame([confirmed_view])), "")
        calls = dict(camera.calls)
        self.assertEqual(calls["set_position"], (-4.0, 70.0 + module.EYE_HEIGHT, 5.0))
        self.assertEqual(calls["set_rotation"], (-0.1, 1.25, 0.0))
        self.assertEqual(feature.apply_count(), 2)

    def test_unadmitted_and_ui_blocked_hide_camera(self) -> None:
        feature, camera = self.make_feature(bridge=FakeBridge())
        assert isinstance(camera, FakeCamera)
        view = {
            "look_ray": None,
            "predicted_pose": None,
            "confirmed_pose": {
                "position": FakeArray([0.0, 64.0, 0.0]),
                "yaw": 0.0,
                "pitch": 0.0,
            },
            "eye_height": module.EYE_HEIGHT,
        }

        self.assertEqual(feature.apply_rust_frame(rust_frame([view])), "")
        self.assertTrue(feature.camera_ready())
        self.assertEqual(feature.apply_rust_frame(rust_frame([], admitted=False)), "")
        self.assertFalse(feature.camera_ready())
        self.assertEqual(camera.calls[-1], ("set_current", False))

        self.assertEqual(feature.apply_rust_frame(rust_frame([view])), "")
        self.assertTrue(feature.camera_ready())
        feature.set_ui_blocked(True)
        self.assertFalse(feature.camera_ready())
        self.assertEqual(camera.calls[-1], ("set_current", False))

        self.assertEqual(feature.apply_rust_frame(rust_frame([view])), "")
        self.assertFalse(feature.camera_ready())

        feature.set_ui_blocked(False)
        self.assertEqual(feature.apply_rust_frame(rust_frame([])), "")
        self.assertFalse(feature.camera_ready())

    def test_scene_attaches_the_camera_feature_script(self) -> None:
        text = SCENE.read_text(encoding="utf-8")
        self.assertIn(
            'path="res://features/player_view/camera/camera_feature.py"', text
        )
        self.assertIn('script = ExtResource("1_script")', text)


if __name__ == "__main__":
    unittest.main()
