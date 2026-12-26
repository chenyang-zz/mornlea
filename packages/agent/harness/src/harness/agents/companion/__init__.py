"""Companion agent factory package root with lazy exports."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from harness.agents.companion.dialogue_factory import DialogueHarness
    from harness.agents.companion.planner_factory import PlannerHarness

__all__ = ["DialogueHarness", "PlannerHarness"]

_FACTORY_MODULES = {
    "DialogueHarness": ".dialogue_factory",
    "PlannerHarness": ".planner_factory",
}


def __getattr__(name: str) -> Any:
    """Import factory modules on demand to keep package-root imports lightweight."""

    from importlib import import_module

    try:
        module_name = _FACTORY_MODULES[name]
    except KeyError:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}") from None
    return getattr(import_module(module_name, __name__), name)
