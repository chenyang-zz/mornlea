from __future__ import annotations

import importlib.util
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/mornlea-godot/features/world/environment/environment_feature.py"
SCENE = ROOT / "apps/mornlea-godot/features/world/environment/environment.tscn"
spec = importlib.util.spec_from_file_location("mornlea_environment_feature", SOURCE)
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


def rust_frame(
    views: list[dict[str, object]], *, admitted: bool = True
) -> dict[str, object]:
    return {
        "admitted": admitted,
        "world-ui": FakeArray([{"view": view} for view in views]),
    }


def environment_view(weather: str, season: str) -> dict[str, object]:
    return {"tag": "Environment", "value": {"weather": weather, "season": season}}


class EnvironmentMappingTests(unittest.TestCase):
    def make_feature(self, *, has_world_environment: bool = True):
        feature = module.environment_feature.__new__(module.environment_feature)
        world_env = object() if has_world_environment else None
        feature.get_node_or_null = lambda name: (
            world_env if name == "WorldEnvironment" else None
        )
        feature._ready()
        return feature

    def test_validate_bind_and_activate_require_world_environment(self) -> None:
        feature = self.make_feature(has_world_environment=False)
        self.assertEqual(feature.validate_feature("world.environment"), "")
        self.assertNotEqual(feature.validate_feature("world"), "")
        self.assertNotEqual(feature.bind_host("Bridge"), "")
        self.assertNotEqual(feature.activate_feature(1), "")

        ready = self.make_feature(has_world_environment=True)
        self.assertEqual(ready.bind_host("Bridge"), "")
        self.assertEqual(ready.activate_feature(1), "")

    def test_world_ui_environment_record_applies_weather_and_season(self) -> None:
        feature = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")

        self.assertEqual(
            feature.apply_rust_frame(rust_frame([environment_view("Rain", "Autumn")])),
            "",
        )
        self.assertEqual(feature.weather_kind(), module.WEATHER_RAIN)
        self.assertEqual(feature.season_kind(), 2)

        # Latest Environment record wins while unrelated world-ui views are ignored.
        views = [
            environment_view("Clear", "Spring"),
            environment_view("Thunder", "Winter"),
            {"tag": "Survival", "value": {"health": 20}},
        ]
        self.assertEqual(feature.apply_rust_frame(rust_frame(views)), "")
        self.assertEqual(feature.weather_kind(), module.WEATHER_THUNDER)
        self.assertEqual(feature.season_kind(), 3)

    def test_unadmitted_and_reset_clear_weather_and_season(self) -> None:
        feature = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")

        self.assertEqual(
            feature.apply_rust_frame(
                rust_frame([environment_view("Thunder", "Winter")])
            ),
            "",
        )
        self.assertEqual(feature.apply_rust_frame(rust_frame([], admitted=False)), "")
        self.assertEqual(feature.weather_kind(), module.WEATHER_CLEAR)
        self.assertEqual(feature.season_kind(), 0)

        self.assertEqual(
            feature.apply_rust_frame(rust_frame([environment_view("Rain", "Summer")])),
            "",
        )
        feature.reset_feature(2)
        self.assertEqual(feature.weather_kind(), module.WEATHER_CLEAR)
        self.assertEqual(feature.season_kind(), 0)

    def test_scene_owns_one_world_environment_resource(self) -> None:
        text = SCENE.read_text(encoding="utf-8")
        self.assertIn(
            'path="res://features/world/environment/environment_feature.py"', text
        )
        self.assertIn('type="WorldEnvironment"', text)
        self.assertIn("background_color", text)


if __name__ == "__main__":
    unittest.main()
