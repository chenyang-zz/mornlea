from __future__ import annotations

import importlib.util
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/mornlea-godot/features/actors/remote_player/remote_player.py"
spec = importlib.util.spec_from_file_location("mornlea_remote_player", SOURCE)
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


class FakeSlot:
    def __init__(self) -> None:
        self.calls: list[tuple[str, object]] = []
        self.meta: dict[str, object] = {}

    def call(self, name: str, *args: object) -> None:
        self.calls.append((name, args[0] if len(args) == 1 else args))

    def set_meta(self, name: str, value: object) -> None:
        self.meta[name] = value


def raw_uuid(player: int) -> str:
    return f"{player:08x}000040008000000000000000"


def canonical_uuid(player: int) -> str:
    return f"{player:08x}-0000-4000-8000-000000000000"


def actor_record(
    player: int,
    *,
    x: float = 1.0,
    y: float = 65.0,
    z: float = -2.0,
    yaw: object = 0.25,
    pitch: object = -0.125,
    dimension: int = 0,
    operation: str = "Upsert",
    position: object = None,
) -> dict[str, object]:
    return {
        "header": {"operation": operation},
        "kind": "RemotePlayer",
        "id": {"tag": "RemotePlayer", "value": raw_uuid(player)},
        "dimension": {"tag": "Known", "value": dimension},
        "position": FakeArray([x, y, z]) if position is None else position,
        "yaw": yaw,
        "pitch": pitch,
    }


def rust_frame(
    records: list[dict[str, object]], *, admitted: bool = True
) -> dict[str, object]:
    return {"admitted": admitted, "actors": FakeArray(records)}


class RemotePlayerFeatureTests(unittest.TestCase):
    def make_feature(self, pool_size: int = module.MAX_REMOTE_PLAYERS):
        feature = module.remote_player.__new__(module.remote_player)
        slots = {f"Player{index}": FakeSlot() for index in range(pool_size)}
        feature.get_node_or_null = lambda name: slots.get(name)
        feature._ready()
        return feature, [slots[f"Player{index}"] for index in range(pool_size)]

    def test_spawn_move_remove_and_non_remote_actors(self) -> None:
        feature, slots = self.make_feature()
        self.assertEqual(feature.validate_pool(), "")
        hostile = {"header": {"operation": "Upsert"}, "kind": "Hostile"}

        self.assertEqual(
            feature.apply_rust_frame(rust_frame([hostile, actor_record(1)])), ""
        )
        self.assertEqual(feature.active_count(), 1)
        self.assertEqual(feature.last_callback_units(), 1)
        self.assertEqual(slots[0].meta["mornlea_player_id"], canonical_uuid(1))
        self.assertEqual(slots[0].meta["mornlea_dimension"], 0)
        self.assertIn(("set_position", (1.0, 65.0, -2.0)), slots[0].calls)
        self.assertIn(("set_rotation", (-0.125, 0.25, 0.0)), slots[0].calls)
        self.assertIn(("set_visible", True), slots[0].calls)

        self.assertEqual(
            feature.apply_rust_frame(rust_frame([actor_record(1, x=3.5, dimension=1)])),
            "",
        )
        self.assertEqual(feature.active_count(), 1)
        self.assertEqual(slots[0].meta["mornlea_dimension"], 1)
        self.assertIn(("set_position", (3.5, 65.0, -2.0)), slots[0].calls)

        self.assertEqual(
            feature.apply_rust_frame(rust_frame([actor_record(1, operation="Remove")])),
            "",
        )
        self.assertEqual(feature.active_count(), 0)
        self.assertEqual(slots[0].meta["mornlea_player_id"], "")
        self.assertEqual(slots[0].meta["mornlea_dimension"], -1)
        self.assertEqual(slots[0].calls[-1], ("set_visible", False))

    def test_capacity_overflow_rejects_atomically(self) -> None:
        feature, slots = self.make_feature()
        full = [actor_record(index + 1) for index in range(module.MAX_REMOTE_PLAYERS)]
        self.assertEqual(feature.apply_rust_frame(rust_frame(full)), "")
        self.assertEqual(feature.active_count(), module.MAX_REMOTE_PLAYERS)
        before_calls = [list(slot.calls) for slot in slots]

        overflow = actor_record(module.MAX_REMOTE_PLAYERS + 1)
        self.assertNotEqual(feature.apply_rust_frame(rust_frame([overflow])), "")
        self.assertIn("capacity", feature.last_error())
        self.assertEqual(feature.active_count(), module.MAX_REMOTE_PLAYERS)
        self.assertEqual([slot.calls for slot in slots], before_calls)

    def test_incomplete_pose_rejects_atomically(self) -> None:
        feature, slots = self.make_feature()
        self.assertEqual(feature.apply_rust_frame(rust_frame([actor_record(1)])), "")
        before_calls = [list(slot.calls) for slot in slots]

        bad_records = [
            actor_record(2, position=0),
            actor_record(2, yaw=None),
            actor_record(2, pitch=1),
        ]
        for bad in bad_records:
            with self.subTest(bad=bad):
                self.assertNotEqual(feature.apply_rust_frame(rust_frame([bad])), "")
                self.assertIn("incomplete", feature.last_error())
                self.assertEqual(feature.active_count(), 1)
                self.assertEqual([slot.calls for slot in slots], before_calls)

    def test_incomplete_pool_rejects_frame_without_node_mutation(self) -> None:
        feature, slots = self.make_feature(pool_size=module.MAX_REMOTE_PLAYERS - 1)
        self.assertNotEqual(feature.validate_pool(), "")
        before_calls = [list(slot.calls) for slot in slots]

        self.assertNotEqual(feature.apply_rust_frame(rust_frame([actor_record(1)])), "")
        self.assertEqual([slot.calls for slot in slots], before_calls)
        self.assertEqual(feature.active_count(), 0)

    def test_unadmitted_and_reset_clear_pool(self) -> None:
        feature, slots = self.make_feature()
        self.assertEqual(feature.apply_rust_frame(rust_frame([actor_record(1)])), "")
        self.assertEqual(feature.active_count(), 1)

        self.assertEqual(feature.apply_rust_frame(rust_frame([], admitted=False)), "")
        self.assertEqual(feature.active_count(), 0)
        self.assertEqual(feature.last_callback_units(), 0)
        self.assertEqual(slots[0].meta["mornlea_dimension"], -1)
        self.assertEqual(slots[0].calls[-1], ("set_visible", False))

        self.assertEqual(feature.apply_rust_frame(rust_frame([actor_record(2)])), "")
        self.assertEqual(feature.active_count(), 1)
        feature.reset_feature(2)
        self.assertEqual(feature.active_count(), 0)
        self.assertEqual(feature.last_callback_units(), 0)
        self.assertEqual(slots[0].meta["mornlea_dimension"], -1)
        self.assertEqual(slots[0].calls[-1], ("set_visible", False))


if __name__ == "__main__":
    unittest.main()
