from __future__ import annotations

import importlib.util
import pathlib
import sys
import types
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "apps/mornlea-godot/features/ui/hud/rust_hud.py"
SCENE = ROOT / "apps/mornlea-godot/features/ui/hud/bar.tscn"


class FakeArray:
    def __init__(self, items: list[object]) -> None:
        self._items = items

    def size(self) -> int:
        return len(self._items)

    def get(self, index: int) -> object:
        return self._items[index]


class FakeDictionary:
    def __init__(self, entries: dict[str, object] | None = None) -> None:
        self.entries: dict[str, object] = {} if entries is None else dict(entries)

    @staticmethod
    def new0() -> FakeDictionary:
        return FakeDictionary()

    def get(self, key: str, default: object = None) -> object:
        return self.entries.get(key, default)

    def set(self, key: str, value: object) -> bool:
        self.entries[key] = value
        return True


class _StubControl:
    pass


class _StubNode:
    @staticmethod
    def cast(value: object) -> object:
        return value


def _load_rust_hud_module() -> types.ModuleType:
    py4godot = types.ModuleType("py4godot")
    classes = types.ModuleType("py4godot.classes")
    classes.__dict__["gdclass"] = lambda cls: cls
    control = types.ModuleType("py4godot.classes.Control")
    control.__dict__["Control"] = _StubControl
    core = types.ModuleType("py4godot.classes.core")
    core.__dict__["Dictionary"] = FakeDictionary
    node = types.ModuleType("py4godot.classes.Node")
    node.__dict__["Node"] = _StubNode
    utils = types.ModuleType("py4godot.utils")
    smart_cast = types.ModuleType("py4godot.utils.smart_cast")
    smart_cast.__dict__["register_cast_function"] = lambda _name, _fn: None

    stubs = {
        "py4godot": py4godot,
        "py4godot.classes": classes,
        "py4godot.classes.Control": control,
        "py4godot.classes.core": core,
        "py4godot.classes.Node": node,
        "py4godot.utils": utils,
        "py4godot.utils.smart_cast": smart_cast,
    }
    with patch.dict(sys.modules, stubs):
        spec = importlib.util.spec_from_file_location("mornlea_rust_hud", SOURCE)
        assert spec and spec.loader
        loaded = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(loaded)
        return loaded


module = _load_rust_hud_module()


class FakeCanvas:
    def __init__(self, *, assets_ready: bool = True, apply_ok: bool = True) -> None:
        self.assets_ready = assets_ready
        self.apply_ok = apply_ok
        self.patches: list[dict[str, object]] = []
        self.blocked_calls: list[bool] = []
        self.clear_count = 0
        self.deferred: list[tuple[str, tuple[object, ...]]] = []

    def call(self, name: str, *args: object) -> object:
        if name == "assets_ready":
            return self.assets_ready
        if name == "clear_hud":
            self.clear_count += 1
            return None
        if name == "set_ui_blocked":
            self.blocked_calls.append(bool(args[0]))
            return None
        if name == "apply_hud":
            patch_dict = args[0]
            assert isinstance(patch_dict, FakeDictionary)
            self.patches.append(dict(patch_dict.entries))
            return self.apply_ok
        raise AssertionError(f"unexpected canvas call: {name}")

    def call_deferred(self, name: str, *args: object) -> None:
        self.deferred.append((name, args))


class FakeHost:
    def __init__(self, *, has_select: bool = True, accept_slot: bool = True) -> None:
        self.has_select = has_select
        self.accept_slot = accept_slot
        self.selected_slots: list[int] = []

    def has_method(self, name: str) -> bool:
        return self.has_select and name == "select_hotbar"

    def call(self, name: str, *args: object) -> object:
        assert name == "select_hotbar"
        slot = args[0]
        assert isinstance(slot, int) and not isinstance(slot, bool)
        self.selected_slots.append(slot)
        return self.accept_slot


def typed_frame(
    *,
    phase: str = "Admitted",
    terminal: object = None,
    inventory: list[dict[str, object]] | None = None,
    world: list[dict[str, object]] | None = None,
) -> dict[str, object]:
    families = [
        {
            "key": {"logical_name": "session"},
            "records": FakeArray([{"phase": phase, "terminal": terminal}]),
        },
        {
            "key": {"logical_name": "inventory-ui"},
            "records": FakeArray(inventory or []),
        },
        {
            "key": {"logical_name": "world-ui"},
            "records": FakeArray(world or []),
        },
    ]
    return {"families": FakeArray(families)}


def ui_record(tag: str, value: object, operation: str = "Upsert") -> dict[str, object]:
    return {
        "header": {"operation": operation},
        "view": {"tag": tag, "value": value},
    }


class RustHudTests(unittest.TestCase):
    def make_feature(
        self,
        *,
        canvas: FakeCanvas | None = None,
        host: FakeHost | None = None,
        missing_host: bool = False,
    ):
        feature = module.rust_hud.__new__(module.rust_hud)
        active_canvas = FakeCanvas() if canvas is None else canvas
        active_host = None if missing_host else (FakeHost() if host is None else host)
        nodes: dict[str, object | None] = {"Canvas": active_canvas, "..": active_host}
        feature.get_node_or_null = lambda path: nodes.get(path)
        feature._ready()
        return feature, active_canvas, active_host

    def test_validate_feature_and_bind_host(self) -> None:
        feature, _, _ = self.make_feature(missing_host=True)
        self.assertNotEqual(feature.bind_host("Bridge"), "")
        self.assertIsNone(feature._host)

        feature, _, _ = self.make_feature(host=FakeHost(has_select=False))
        self.assertEqual(feature.validate_feature("ui"), "")
        self.assertNotEqual(feature.validate_feature("hud"), "")
        self.assertNotEqual(feature.bind_host("Bridge"), "")
        self.assertIsNone(feature._host)

        feature, _, _ = self.make_feature(canvas=FakeCanvas(assets_ready=False))
        self.assertNotEqual(feature.bind_host("Bridge"), "")
        self.assertIsNone(feature._host)

        feature, _, _ = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")

    def test_apply_typed_frame_forwards_inventory_and_survival_views(self) -> None:
        feature, canvas, _ = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        inventory_value = FakeDictionary({"selected": 2})
        survival_value = FakeDictionary({"health": 18, "hunger": 16, "oxygen": 300})

        feature.apply_typed_frame(
            typed_frame(
                inventory=[ui_record("Inventory", inventory_value)],
                world=[ui_record("Survival", survival_value)],
            )
        )
        self.assertEqual(canvas.patches, [])

        self.assertEqual(feature.activate_feature(1), "")
        feature.apply_typed_frame(
            typed_frame(
                inventory=[ui_record("Inventory", inventory_value)],
                world=[ui_record("Survival", survival_value)],
            )
        )
        self.assertEqual(len(canvas.patches), 1)
        self.assertIs(canvas.patches[0]["inventory"], inventory_value)
        self.assertIs(canvas.patches[0]["survival"], survival_value)
        self.assertEqual(canvas.blocked_calls, [False])

        feature.apply_typed_frame(
            typed_frame(
                world=[ui_record("Survival", survival_value, operation="Remove")]
            )
        )
        self.assertEqual(len(canvas.patches), 2)
        removed = canvas.patches[1]["survival"]
        assert isinstance(removed, FakeDictionary)
        self.assertEqual(removed.entries, {})
        self.assertNotIn("inventory", canvas.patches[1])

    def test_container_open_blocks_hud_and_closed_unblocks(self) -> None:
        feature, canvas, host = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")

        feature.apply_typed_frame(
            typed_frame(inventory=[ui_record("Chest", FakeDictionary())])
        )
        self.assertEqual(canvas.blocked_calls[-1], True)
        feature.request_slot(2)
        self.assertEqual(host.selected_slots, [])
        self.assertEqual(canvas.deferred, [("reject_slot", (2,))])

        feature.apply_typed_frame(
            typed_frame(inventory=[ui_record("Closed", FakeDictionary())])
        )
        self.assertEqual(canvas.blocked_calls[-1], False)
        feature.request_slot(2)
        self.assertEqual(host.selected_slots, [2])
        self.assertEqual(len(canvas.deferred), 1)

    def test_non_admitted_clears_and_rejects_slots(self) -> None:
        feature, canvas, host = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")
        baseline_clears = canvas.clear_count

        feature.apply_typed_frame(typed_frame())
        feature.apply_typed_frame(
            typed_frame(phase="Closing", terminal={"tag": "LocalClose", "value": None})
        )
        self.assertEqual(canvas.clear_count, baseline_clears + 1)

        feature.request_slot(1)
        self.assertEqual(host.selected_slots, [])
        self.assertEqual(canvas.deferred, [("reject_slot", (1,))])

    def test_request_slot_queues_and_defers_reject_when_blocked_or_refused(
        self,
    ) -> None:
        feature, canvas, host = self.make_feature()
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")
        feature.apply_typed_frame(typed_frame())

        feature.request_slot(3)
        self.assertEqual(host.selected_slots, [3])
        self.assertEqual(canvas.deferred, [])

        feature.set_ui_blocked(True)
        self.assertEqual(canvas.blocked_calls[-1], True)
        feature.request_slot(4)
        self.assertEqual(host.selected_slots, [3])
        self.assertEqual(canvas.deferred, [("reject_slot", (4,))])

        feature.set_ui_blocked(False)
        host.accept_slot = False
        feature.request_slot(5)
        self.assertEqual(host.selected_slots, [3, 5])
        self.assertEqual(
            canvas.deferred, [("reject_slot", (4,)), ("reject_slot", (5,))]
        )

    def test_modal_block_syncs_before_apply_and_survives_reconnect(self) -> None:
        calls: list[tuple[str, object]] = []

        class OrderingCanvas(FakeCanvas):
            def call(self, name: str, *args: object) -> object:
                calls.append((name, args[0] if args else None))
                return super().call(name, *args)

        feature, canvas, host = self.make_feature(canvas=OrderingCanvas())
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")
        feature.apply_typed_frame(typed_frame())
        feature.set_ui_blocked(True)
        feature.apply_typed_frame(typed_frame(phase="Disconnected"))
        calls.clear()

        inventory_value = FakeDictionary({"selected": 1})
        feature.apply_typed_frame(
            typed_frame(inventory=[ui_record("Inventory", inventory_value)])
        )
        # Modal block remained active across clear_hud without redundant unblock/reblock.
        self.assertEqual([name for name, _ in calls], ["apply_hud"])
        self.assertEqual(canvas.blocked_calls[-1], True)
        feature.request_slot(1)
        self.assertEqual(host.selected_slots, [])
        self.assertEqual(canvas.deferred, [("reject_slot", (1,))])

        feature.set_ui_blocked(False)
        calls.clear()
        feature.apply_typed_frame(
            typed_frame(
                inventory=[
                    ui_record("Chest", FakeDictionary()),
                    ui_record("Inventory", inventory_value),
                ]
            )
        )
        self.assertEqual([name for name, _ in calls], ["set_ui_blocked", "apply_hud"])
        self.assertEqual(calls[0][1], True)

    def test_apply_failure_family_scoping_and_teardown(self) -> None:
        feature, canvas, _ = self.make_feature(canvas=FakeCanvas(apply_ok=False))
        self.assertEqual(feature.bind_host("Bridge"), "")
        self.assertEqual(feature.activate_feature(1), "")
        clears = canvas.clear_count
        feature.apply_typed_frame(
            typed_frame(inventory=[ui_record("Inventory", FakeDictionary())])
        )
        self.assertEqual(canvas.clear_count, clears + 1)

        feature2, canvas2, _ = self.make_feature()
        self.assertEqual(feature2.bind_host("Bridge"), "")
        self.assertEqual(feature2.activate_feature(1), "")
        feature2.apply_typed_frame(
            typed_frame(
                inventory=[ui_record("Survival", FakeDictionary({"health": 10}))],
                world=[ui_record("Chest", FakeDictionary())],
            )
        )
        self.assertEqual(canvas2.patches, [])
        self.assertEqual(canvas2.blocked_calls[-1], False)

        feature2.apply_typed_frame(
            typed_frame(inventory=[ui_record("Furnace", FakeDictionary())])
        )
        self.assertEqual(canvas2.blocked_calls[-1], True)
        feature2.apply_typed_frame(
            typed_frame(
                inventory=[ui_record("Furnace", FakeDictionary(), operation="Remove")]
            )
        )
        self.assertEqual(canvas2.blocked_calls[-1], False)

        feature2.set_ui_blocked(True)
        feature2.deactivate_feature()
        self.assertEqual(canvas2.blocked_calls[-1], False)
        self.assertIsNone(feature2._host)
        feature2._exit_tree()
        self.assertIsNone(feature2._canvas)

    def test_bar_scene_attaches_rust_hud_and_wires_slot_signal(self) -> None:
        text = SCENE.read_text(encoding="utf-8")
        self.assertIn('path="res://features/ui/hud/rust_hud.py"', text)
        self.assertIn('script = ExtResource("1_adapter")', text)
        self.assertIn('signal="slot_requested"', text)
        self.assertIn('method="request_slot"', text)


if __name__ == "__main__":
    unittest.main()
