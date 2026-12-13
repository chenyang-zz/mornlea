"""Hand the prepared Godot scene tree to the Python feature host."""

from __future__ import annotations

import json
from pathlib import Path
from uuid import UUID, uuid4

from py4godot.classes import gdclass
from py4godot.classes.Node import Node
from py4godot.classes.OS import OS
from py4godot.utils.smart_cast import (  # type: ignore[import-not-found]
    register_cast_function,
)

# The app root acquires the native bridge node through `get_node` plus this
# identity cast (the established acquisition pattern); the pinned runtime
# cannot marshal project-class objects across script-module method calls, so
# only the scene path crosses into the feature host.
register_cast_function("MornleaClientBridge", lambda bridge: bridge)

_EXPECTED_GODOT_API = "4.7"
_EXPECTED_GODOT_RUST_VERSION = "0.5.5"


_CATALOG = "res://config/feature_catalog.tres"
_CONFIG = json.dumps(
    {
        "hello_ms": 5000,
        "login_ms": 10000,
        "connector_capability": "1",
        "limits": {
            "queued_input_events": "128",
            "inbound_observations": "8192",
            "inbound_bytes": "8388608",
            "outbound_commands": "4104",
            "outbound_bytes": "8388608",
            "prediction_journal": "256",
            "message_work": "4096",
            "mesh_work": "4096",
            "preparation_results": "4096",
            "preparation_bytes": "67108864",
            "family_records": "4096",
            "frame_bytes": "8388608",
        },
    }
)


def _player_id() -> str:
    # Each client installation owns its login identity across restarts.
    path = Path(OS.instance().get_user_data_dir()) / "player.uuid"
    try:
        with path.open("x", encoding="ascii") as output:
            player = uuid4()
            output.write(player.hex)
    except FileExistsError:
        player = UUID(path.read_text(encoding="ascii").strip())
    return player.hex


@gdclass
class app_root(Node):
    """The main scene opens Rust sessions only on an explicit join request."""

    def _ready(self) -> None:
        bridge_error = _bridge_identity_error(self.get_node("ClientBridge"))
        if bridge_error:
            print(f"[mornlea-host] bridge=failed error={bridge_error}")
            return
        print("[mornlea-lifecycle] python-init=host")
        result = self.get_node("FeatureHost").call(
            "activate_rust_catalog", _CATALOG, "../ClientBridge", 1, _CONFIG, "null", "null"
        )
        print(f"[mornlea-host] catalog={result}")
        if not isinstance(result, str) or not json.loads(result).get("ok"):
            self.get_node("JoinStatus").call("set_text", "Rust feature activation failed")
            return
        self.get_node("JoinStatus").call("hide")
        args = OS.instance().get_cmdline_user_args()
        prefix = "--mornlea-rust-server="
        servers = [
            arg[len(prefix) :]
            for arg in (args.get(i) for i in range(args.size()))
            if arg.startswith(prefix)
        ]
        if not servers:
            print("[mornlea-host] state=idle network=not-started")
            return
        failure = self.request_connect(servers[0]) if len(servers) == 1 else "duplicate endpoint"
        if failure:
            self.get_node("JoinStatus").call("set_text", failure)
            self.get_node("JoinStatus").call("show")
            print(f"[mornlea-host] connect=failed error={failure}")

    def request_connect(self, address: str) -> str:
        # The Rust bridge validates numeric TCP endpoints and login fields.
        server, _, port = address.rpartition(":")
        if (
            not server
            or not port.isascii()
            or not port.isdigit()
            or len(port) > 5
            or not 1 <= int(port) <= 65535
        ):
            return "expected a numeric server address and port"
        try:
            player = _player_id()
        except OSError, ValueError:
            return "cannot load the local player identity"
        endpoint = {"tag": "Tcp", "value": {"host": server, "port": int(port)}}
        identity = {
            "login": {
                "player_id": player,
                "display_name": "Player" + player[:6],
                "view_distance": 2,
            }
        }
        failure = self.get_node("FeatureHost").call(
            "connect_rust", json.dumps(endpoint), json.dumps(identity)
        )
        return failure if isinstance(failure, str) else "Rust connection failed"

    def _exit_tree(self) -> None:
        # Explicit teardown keeps feature order deterministic during project reloads.
        host = self.get_node_or_null("FeatureHost")
        if host is not None:
            host.call("deactivate_features")
            print("[mornlea-lifecycle] python-deinit=features")
        bridge = self.get_node_or_null("ClientBridge")
        if bridge is not None:
            # The native node releases any open session through its scene-teardown
            # drop path before extension deinitialization, so the Python side only
            # records the lifecycle marker here.
            print("[mornlea-lifecycle] python-deinit=bridge")


def _bridge_identity_error(bridge: Node) -> str:
    # Identity travels through typed Godot-visible values only; there is no
    # Python facade between the app root and the native bridge any more.
    if not _call_bool(bridge, "supports_godot_api", 4, 7):
        return "MornleaClientBridge rejected Godot API 4.7"
    if not bridge.has_method("pull_scene_frame"):
        return "MornleaClientBridge cannot project Rust scene frames"
    if not bridge.has_method("present_terrain"):
        return "MornleaClientBridge cannot present Rust terrain"
    if _pair_version(bridge, "godot_api_major", "godot_api_minor") != _EXPECTED_GODOT_API:
        return "MornleaClientBridge Godot API is not 4.7"
    if _call_text(bridge, "godot_rust_version") != _EXPECTED_GODOT_RUST_VERSION:
        return "MornleaClientBridge godot-rust version is not 0.5.5"
    if _call_text(bridge, "lifecycle_stage") != "main-loop":
        return "MornleaClientBridge is outside the Godot main-loop stage"
    return ""


def _pair_version(bridge: Node, major_method: str, minor_method: str) -> str:
    major = _call_int(bridge, major_method)
    minor = _call_int(bridge, minor_method)
    if major < 0 or minor < 0:
        return ""
    return f"{major}.{minor}"


def _call_int(target: Node, method: str) -> int:
    value = target.call(method)
    if isinstance(value, int) and not isinstance(value, bool):
        return value
    return -1


def _call_text(target: Node, method: str) -> str:
    value = target.call(method)
    return value if isinstance(value, str) else ""


def _call_bool(target: Node, method: str, *arguments: object) -> bool:
    value = target.call(method, *arguments)
    return value if isinstance(value, bool) else False
