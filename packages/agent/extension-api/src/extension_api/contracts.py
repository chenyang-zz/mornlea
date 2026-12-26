"""Thin contract re-export forwarding to the single source of truth in `harness.domain`."""

from harness.domain import adapter_for

__all__ = ["adapter_for"]
