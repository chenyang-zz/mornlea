"""Health check routes for liveness and readiness probes."""

from __future__ import annotations

from collections.abc import Callable, Coroutine
from typing import Any, cast

from fastapi import Response

from app.gateway.http_wire import _response
from app.gateway.runtime import _AgentRuntime
from harness.domain.http_v1 import LiveResponse, ReadyResponse


def build_health_routes(
    runtime: _AgentRuntime,
) -> list[tuple[str, Callable[..., Coroutine[Any, Any, Response]], list[str]]]:
    """Assemble health check routes while preserving probe semantics."""

    async def live() -> Response:
        return _response(LiveResponse(status="live"))

    async def ready() -> Response:
        status = "ready" if runtime.is_ready else "not_ready"
        return _response(
            ReadyResponse(status=cast(Any, status)),
            status_code=200 if status == "ready" else 503,
        )

    return [
        ("/livez", live, ["GET"]),
        ("/readyz", ready, ["GET"]),
    ]
