"""Prove that Godot uses only the pinned project-local embedded interpreter."""

import gc
import importlib.util
import os
import platform
import sys
from collections.abc import Callable
from functools import partial

from py4godot.classes import gdclass
from py4godot.classes.core import Array, Dictionary
from py4godot.classes.Node import Node
from py4godot.classes.OS import OS


def _returned_view(node: Node, text: str) -> Dictionary:
    view = Dictionary.new0()
    view.set("text", text)
    views = Array.new0()
    views.append(view)
    frame = Dictionary.new0()
    frame.set("views", views)
    result = node.call("get_meta", "absent_frame", frame)
    assert isinstance(result, Dictionary)
    returned = result.get("views")
    assert isinstance(returned, Array)
    child = returned.get(0)
    assert isinstance(child, Dictionary)
    return child


def _check_temporary_results(name: str, read: Callable[[], object], failures: list[str]) -> None:
    read()
    gc.collect()
    before = sys.getallocatedblocks()
    for _ in range(1024):
        read()
    gc.collect()
    growth = sys.getallocatedblocks() - before
    if growth > 512:
        failures.append(f"temporary {name} results retained {growth} Python blocks")


def _check_dictionary_returns(failures: list[str]) -> None:
    source = Dictionary.new0()
    source.set("text", "é🌿")
    source.make_read_only()
    keys = source.keys()
    values = source.values()
    duplicate = source.duplicate()
    _check_temporary_results("Dictionary.get", partial(source.get, "text"), failures)
    _check_temporary_results("Array.get", partial(values.get, 0), failures)
    _check_temporary_results("Dictionary.keys", source.keys, failures)
    _check_temporary_results("Dictionary.values", source.values, failures)
    _check_temporary_results("Dictionary.duplicate", source.duplicate, failures)
    del source
    gc.collect()
    if keys.get(0) != "text" or values.get(0) != "é🌿" or duplicate.get("text") != "é🌿":
        failures.append("retained Dictionary results changed after source release")


def _check_nil_round_trip(node: Node, failures: list[str]) -> None:
    values = Array.new0()
    values.append(None)
    data = Dictionary.new0()
    data.set("nil", None)
    observed = (values.get(0), data.get("nil", "wrong"), data.get("absent"))
    if any(value is not None for value in observed):
        failures.append(f"native NIL did not round-trip as None: {observed!r}")
    node.set_meta("nil_probe", 42)
    if not node.has_meta("nil_probe"):
        failures.append("could not set metadata for the native NIL check")
    node.call("set_meta", "nil_probe", None)
    if node.has_meta("nil_probe"):
        failures.append("Object.call did not pass None as native NIL")


def _check_window_returns(node: Node, failures: list[str]) -> None:
    window = node.get_window()
    class_name = node.get_class()
    _check_temporary_results("Object.get_class", node.get_class, failures)
    _check_temporary_results("Node.get_window", lambda: node.get_window().has_focus(), failures)
    if class_name != "Node":
        failures.append(f"unexpected retained class name: {class_name!r}")
    if not isinstance(window.has_focus(), bool):
        failures.append("retained window returned an invalid focus state after garbage collection")


@gdclass
class python_runtime_probe(Node):
    def _ready(self) -> None:
        failures: list[str] = []
        expected_version = (3, 14, 4)
        if sys.version_info[:3] != expected_version:
            failures.append(f"unexpected CPython version: {platform.python_version()}")
        expected_architecture = {"darwin": "arm64", "linux": "x86_64"}.get(sys.platform)
        if expected_architecture is None or platform.machine() != expected_architecture:
            failures.append(f"unexpected CPython architecture: {platform.machine()}")
        if sys.flags.isolated != 1:
            failures.append("embedded CPython is not using isolated configuration")
        if sys.flags.ignore_environment != 1:
            failures.append("embedded CPython still accepts environment configuration")
        if sys.flags.no_user_site != 1:
            failures.append("embedded CPython still accepts the user site directory")
        if not sys.flags.safe_path:
            failures.append("embedded CPython safe-path mode is disabled")
        forbidden_pythonpath = os.environ.get("PYTHONPATH", "")
        if not forbidden_pythonpath:
            failures.append("qualification environment was not installed")
        if forbidden_pythonpath in sys.path:
            failures.append("external PYTHONPATH leaked into the embedded interpreter")
        # Every import path must stay inside the embedded runtime distribution.
        runtime_root = os.path.realpath(sys.prefix)
        expected_runtime_root = os.environ.get("MORNLEA_EXPECTED_PYTHON_ROOT", "")
        if not expected_runtime_root or runtime_root != os.path.realpath(expected_runtime_root):
            failures.append(f"unexpected embedded runtime prefix: {runtime_root}")
        working_directory = os.path.realpath(os.getcwd())
        for entry in sys.path:
            resolved_entry = os.path.realpath(entry)
            if not os.path.isabs(entry):
                failures.append(f"relative import path is present: {entry!r}")
                continue
            if os.path.commonpath((runtime_root, resolved_entry)) != runtime_root:
                failures.append(f"import path escapes the embedded runtime: {entry}")
            if resolved_entry == working_directory:
                failures.append("working directory leaked into the embedded import path")
        if importlib.util.find_spec("mornlea_external_runtime_poison") is not None:
            failures.append("a module from external PYTHONPATH remained importable")
        if importlib.util.find_spec("pip") is not None:
            failures.append("the runtime package installer remained importable")
        # The C qualification helper tests real socket denial; presentation
        # Python only confirms that its inherited Linux policy remains active.
        if sys.platform == "linux":
            with open("/proc/self/status", encoding="utf-8") as status_file:
                process_status = dict(line.split(":", 1) for line in status_file if ":" in line)
            if process_status.get("NoNewPrivs", "").strip() != "1":
                failures.append("Linux network denial lost no-new-privileges protection")
            if process_status.get("Seccomp", "").strip() != "2":
                failures.append("Linux network denial lost its inherited seccomp filter")
        if sys.platform == "darwin":
            _check_nil_round_trip(self, failures)
        retained = _returned_view(self, "first")
        payload = "x" * 4096
        memory = OS.instance()
        before = memory.get_static_memory_usage()
        for _ in range(128):
            if _returned_view(self, payload).get("text") != payload:
                failures.append("nested Variant lost its string")
                break
        growth = memory.get_static_memory_usage() - before
        if before > 0 and growth > 512 * 1024:
            failures.append(f"temporary Variants retained {growth} bytes")
        if retained.get("text") != "first":
            failures.append("retained Variant changed after subsequent calls")
        _check_dictionary_returns(failures)
        _check_window_returns(self, failures)
        if failures:
            for failure in failures:
                print(f"Py4Godot runtime check failed: {failure}")
            self.get_tree().quit(1)
            return
        print("Py4Godot runtime check passed.")
        self.get_tree().quit(0)
