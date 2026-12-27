"""Agent assembly package root with lazy exports to avoid eager graph imports."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from harness.agents.companion import DialogueHarness, PlannerHarness

__all__ = ["DialogueHarness", "PlannerHarness"]


def __getattr__(name: str) -> Any:
    """Export companion factories on demand to keep package-root imports lightweight."""

    if name not in __all__:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    from harness.agents import companion as companion_package

    return getattr(companion_package, name)
