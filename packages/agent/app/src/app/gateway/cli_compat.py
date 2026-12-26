"""Deprecated alias entrypoint that warns and forwards to the new CLI."""

from __future__ import annotations

import sys
from collections.abc import Sequence

from app.gateway.cli import main as _gateway_main


def main(argv: Sequence[str] | None = None) -> int:
    """Emit a deprecation warning to stderr, then forward arguments and exit code."""

    print("警告：`mornlea-companion-agent` 已弃用，请改用 `mornlea-agent`。", file=sys.stderr)
    return _gateway_main(argv)


def entrypoint() -> None:
    raise SystemExit(main())


__all__ = ["entrypoint", "main"]
