"""Run cancellation route for aborting active plan or dialogue runs."""

from __future__ import annotations

from collections.abc import Callable, Coroutine
from typing import Any, cast

from fastapi import Request, Response

from app.gateway.http_wire import _HTTPFailure, _request_value, _response
from app.gateway.runtime import _AgentRuntime, _lease_identity
from harness.domain.http_v1 import CancelRequest, CancelResponse


def build_run_routes(
    runtime: _AgentRuntime,
) -> list[tuple[str, Callable[..., Coroutine[Any, Any, Response]], list[str]]]:
    """Assemble the run cancellation route while preserving cancel semantics."""

    async def cancel(request: Request) -> Response:
        value = cast(CancelRequest, _request_value(request, CancelRequest))
        async with runtime.business():
            leases = runtime.leases
            if leases is None:
                raise _HTTPFailure("internal_error")
            cancelled = await leases.cancel_run(_lease_identity(value), value.run_id)
        return _response(CancelResponse(**value.model_dump(), cancelled=cancelled))

    return [
        ("/v1/runs/cancel", cancel, ["POST"]),
    ]
