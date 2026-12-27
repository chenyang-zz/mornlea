"""Companion planning route for single bounded plan generation."""

from __future__ import annotations

from collections.abc import Callable, Coroutine
from typing import Any, cast

from fastapi import Request, Response

from app.gateway.http_wire import _request_value, _response
from app.gateway.runtime import _AgentRuntime
from harness.domain.http_v1 import PlanRequest


def build_plan_routes(
    runtime: _AgentRuntime,
) -> list[tuple[str, Callable[..., Coroutine[Any, Any, Response]], list[str]]]:
    """Assemble the companion planning route while preserving budget and receipt semantics."""

    async def plan(request: Request) -> Response:
        value = cast(PlanRequest, _request_value(request, PlanRequest))
        return _response(await runtime.run_planner(value))

    return [
        ("/v1/plan", plan, ["POST"]),
    ]
