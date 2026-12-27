"""Companion dialogue routes for terminal and non-terminal line generation."""

from __future__ import annotations

from collections.abc import Callable, Coroutine
from typing import Any

from fastapi import Request, Response

from app.gateway.http_wire import _HTTPFailure, _response
from app.gateway.runtime import _AgentRuntime
from harness.domain.http_v1 import DialogueNonterminalRequest, DialogueTerminalRequest


def build_dialogue_routes(
    runtime: _AgentRuntime,
) -> list[tuple[str, Callable[..., Coroutine[Any, Any, Response]], list[str]]]:
    """Assemble companion dialogue routes while preserving finality validation."""

    async def dialogue(request: Request) -> Response:
        raw = getattr(request.state, "contract_request", None)
        if not isinstance(raw, (DialogueNonterminalRequest, DialogueTerminalRequest)):
            raise _HTTPFailure("internal_error")
        return _response(await runtime.run_dialogue(raw))

    return [
        ("/v1/dialogue", dialogue, ["POST"]),
    ]
