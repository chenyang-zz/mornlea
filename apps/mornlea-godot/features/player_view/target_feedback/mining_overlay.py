"""Display the local Rust player's current crack overlay."""

from __future__ import annotations

from typing import Any

from py4godot.classes import gdclass
from py4godot.classes.core import Callable, Dictionary, Vector3
from py4godot.classes.DisplayServer import DisplayServer
from py4godot.classes.Node import Node
from py4godot.classes.Object import ConnectFlags, Object
from py4godot.classes.RenderingServer import RenderingServer


@gdclass
class mining_overlay(Node):
    _mesh: Node | None
    _material: Object | None
    _blocked: bool
    _warmup_callable: Callable | None

    def _ready(self) -> None:
        self._mesh = self.get_node_or_null("Crack")
        self._material = None
        self._blocked = False
        self._warmup_callable = None
        # Draw the shared material once during scene startup, before the first mining input.
        preview = self.get_node_or_null("PrepareCrack")
        if preview is None:
            return
        if DisplayServer.instance().get_name() == "headless":
            preview.queue_free()
            return
        release = Callable.new2(preview, "queue_free")
        error = RenderingServer.instance().connect(
            "frame_post_draw", release, ConnectFlags.CONNECT_ONE_SHOT
        )
        if error != 0:
            preview.queue_free()
            return
        self._warmup_callable = release

    def _exit_tree(self) -> None:
        self._release_warmup()
        self._material = None
        self._mesh = None

    def _release_warmup(self) -> None:
        if self._warmup_callable is not None:
            server = RenderingServer.instance()
            if server.is_connected("frame_post_draw", self._warmup_callable):
                server.disconnect("frame_post_draw", self._warmup_callable)
            self._warmup_callable = None
        preview = self.get_node_or_null("PrepareCrack")
        if preview is not None:
            preview.queue_free()

    def validate_feature(self, feature_id: str) -> str:
        return "" if feature_id == "player_view" else "unexpected player-view feature ID"

    def bind_host(self, services_path: str) -> str:
        bridge = self.get_node_or_null(services_path)
        self._mesh = self.get_node_or_null("Crack")
        if self._mesh is None:
            return "the mining overlay mesh node is missing"
        material = self._mesh.call("get_material_override")
        if bridge is None or not isinstance(material, Object):
            return "the mining overlay cannot bind its material"
        if bridge.call("bind_mining_overlay", material) is not True:
            return "the mining overlay atlas is unavailable"
        self._material = material
        return ""

    def activate_feature(self, epoch: int) -> str:
        self.reset_feature(epoch)
        return ""

    def reset_feature(self, _epoch: int) -> None:
        self._blocked = False
        if self._mesh is not None:
            self._mesh.call("set_visible", False)

    def deactivate_feature(self) -> None:
        self._release_warmup()
        if self._mesh is not None:
            self._mesh.call("set_visible", False)
        self._material = None

    def set_ui_blocked(self, blocked: bool) -> None:
        self._blocked = blocked
        if blocked and self._mesh is not None:
            self._mesh.call("set_visible", False)

    def apply_player_view(self, frame: Any) -> None:
        records = frame.get("player-view")
        if not frame.get("admitted"):
            if self._mesh is not None:
                self._mesh.call("set_visible", False)
        elif records.size() == 1:
            self._apply_feedback(records.get(0).get("mining_feedback"))

    def apply_typed_frame(self, frame: Any) -> None:
        families = frame.get("families")
        admitted = False
        feedback = None
        for index in range(families.size()):
            family = families.get(index)
            name = family.get("key").get("logical_name")
            records = family.get("records")
            if records.size() != 1:
                continue
            if name == "session":
                session = records.get(0)
                admitted = session.get("phase") == "Admitted" and not isinstance(
                    session.get("terminal"), Dictionary
                )
            elif name == "player-view":
                feedback = records.get(0).get("mining_feedback")
        self._apply_feedback(feedback if admitted else None)

    def _apply_feedback(self, feedback: Any) -> None:
        if self._mesh is None:
            return
        if (
            self._blocked
            or feedback is None
            or feedback.get("tag") != "Crack"
            or self._material is None
        ):
            self._mesh.call("set_visible", False)
            return
        crack = feedback.get("value")
        target = crack.get("target")
        self._mesh.call(
            "set_position",
            Vector3.new3(target.get("x") + 0.5, target.get("y") + 0.5, target.get("z") + 0.5),
        )
        self._material.call("set_shader_parameter", "stage", crack.get("stage"))
        self._mesh.call("set_visible", True)
