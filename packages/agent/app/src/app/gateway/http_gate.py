"""Gateway ASGI gate enforcing strict HTTP validation, auth, cancellation, and error mapping."""

from __future__ import annotations

import asyncio
import hashlib
import hmac
from collections.abc import Awaitable
from typing import Any, cast

from harness.config import AgentConfig
from harness.domain import adapter_for
from pydantic import ValidationError
from starlette.types import ASGIApp, Message, Receive, Scope, Send

from app.gateway.http_wire import (
    _ERROR_STATUSES,
    _ROUTE_BY_KEY,
    _RUN_REQUEST_SCHEMAS,
    _UUID_ADAPTER,
    _error_payload,
    _header_values,
    _map_exception,
    _read_body,
    _send_json,
    _strict_json_object,
    _valid_loopback_scope,
)
from app.gateway.http_wire import (
    H11_INCOMPLETE_EVENT_BYTES_LIMIT as H11_INCOMPLETE_EVENT_BYTES_LIMIT,
)
from app.gateway.http_wire import (
    HEADER_BYTES_LIMIT as HEADER_BYTES_LIMIT,
)
from app.gateway.http_wire import (
    REQUEST_BODY_BYTES_LIMIT as REQUEST_BODY_BYTES_LIMIT,
)
from app.gateway.http_wire import (
    RESPONSE_BODY_BYTES_LIMIT as RESPONSE_BODY_BYTES_LIMIT,
)
from app.gateway.http_wire import (
    _HTTPFailure as _HTTPFailure,
)
from app.gateway.http_wire import (
    _request_value as _request_value,
)
from app.gateway.http_wire import (
    _response as _response,
)


class _StrictHTTPGate:
    """Validate wire envelope, auth, JSON, and Pydantic payloads before FastAPI dispatch."""

    def __init__(
        self,
        app: ASGIApp,
        *,
        config: AgentConfig,
        authorization_digest: bytes,
    ) -> None:
        self._app = app
        self._config = config
        self._authorization_digest = authorization_digest

    async def _dispatch_run(
        self,
        scope: Scope,
        receive: Receive,
        send: Send,
    ) -> None:
        async def run_application() -> None:
            await self._app(scope, receive, send)

        async def wait_for_disconnect() -> Message:
            return await receive()

        application: asyncio.Task[None] = asyncio.create_task(
            run_application(),
            name="companion-agent-http-run",
        )
        disconnect: asyncio.Task[Message] = asyncio.create_task(
            wait_for_disconnect(),
            name="companion-agent-http-disconnect",
        )
        try:
            done, _ = await asyncio.wait(
                (application, disconnect),
                return_when=asyncio.FIRST_COMPLETED,
            )
            if application in done:
                cleanup_cancellation = await _cancel_tasks(disconnect)
                if cleanup_cancellation is not None:
                    raise cleanup_cancellation
                application.result()
                return

            try:
                message = disconnect.result()
            except Exception:
                cleanup_cancellation = await _cancel_tasks(application)
                if cleanup_cancellation is not None:
                    raise cleanup_cancellation from None
                raise
            if not isinstance(message, dict) or message.get("type") != "http.disconnect":
                cleanup_cancellation = await _cancel_tasks(application)
                if cleanup_cancellation is not None:
                    raise cleanup_cancellation
                raise _HTTPFailure("invalid_request")
            cleanup_cancellation = await _cancel_tasks(application)
            if cleanup_cancellation is not None:
                raise cleanup_cancellation
        except asyncio.CancelledError:
            await _cancel_tasks(application, disconnect)
            raise

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] != "http":
            await self._app(scope, receive, send)
            return
        request_id: str | None = None
        dispatched = False
        response_started = False

        async def tracked_send(message: Message) -> None:
            nonlocal response_started
            if message.get("type") == "http.response.start":
                response_started = True
            await send(message)

        try:
            raw_headers = scope.get("headers")
            if not isinstance(raw_headers, list) or any(
                not isinstance(item, tuple)
                or len(item) != 2
                or type(item[0]) is not bytes
                or type(item[1]) is not bytes
                for item in raw_headers
            ):
                raise _HTTPFailure("invalid_request")
            headers = cast(list[tuple[bytes, bytes]], raw_headers)
            if sum(len(name) + 2 + len(value) + 2 for name, value in headers) > HEADER_BYTES_LIMIT:
                raise _HTTPFailure("invalid_request")
            if any(
                b"\r" in name
                or b"\n" in name
                or b"\x00" in name
                or b"\r" in value
                or b"\n" in value
                or b"\x00" in value
                for name, value in headers
            ):
                raise _HTTPFailure("invalid_request")

            host_values = _header_values(headers, b"host")
            if len(host_values) != 1 or not _valid_loopback_scope(
                scope, self._config, host_values[0]
            ):
                raise _HTTPFailure("unauthorized")
            if (
                scope.get("scheme") != "http"
                or scope.get("root_path", "") != ""
                or scope.get("query_string", b"") != b""
            ):
                raise _HTTPFailure("invalid_request")
            method = scope.get("method")
            path = scope.get("path")
            raw_path = scope.get("raw_path")
            if type(method) is not str or type(path) is not str:
                raise _HTTPFailure("invalid_request")
            try:
                expected_raw_path = path.encode("ascii", errors="strict")
            except UnicodeError:
                raise _HTTPFailure("invalid_request") from None
            if raw_path is not None and raw_path != expected_raw_path:
                raise _HTTPFailure("invalid_request")
            route = _ROUTE_BY_KEY.get((method, path))
            if route is None:
                raise _HTTPFailure("invalid_request")

            if route.authenticated:
                authorization = _header_values(headers, b"authorization")
                supplied = authorization[0] if len(authorization) == 1 else b""
                if len(authorization) != 1 or not hmac.compare_digest(
                    hashlib.sha256(supplied).digest(),
                    self._authorization_digest,
                ):
                    raise _HTTPFailure("unauthorized")

            content_lengths = _header_values(headers, b"content-length")
            if len(content_lengths) > 1:
                raise _HTTPFailure("invalid_request")
            expected_length: int | None = None
            if content_lengths:
                encoded_length = content_lengths[0]
                if (
                    not encoded_length
                    or len(encoded_length) > len(str(REQUEST_BODY_BYTES_LIMIT))
                    or not encoded_length.isascii()
                    or not encoded_length.isdigit()
                ):
                    raise _HTTPFailure("invalid_request")
                expected_length = int(encoded_length)
                if str(expected_length).encode("ascii") != encoded_length:
                    raise _HTTPFailure("invalid_request")
                maximum = REQUEST_BODY_BYTES_LIMIT if route.request_schema else 0
                if expected_length > maximum:
                    raise _HTTPFailure("invalid_request")

            if route.request_schema is None:
                body = await _read_body(receive, maximum=0, expected_length=expected_length)
                if body:
                    raise _HTTPFailure("invalid_request")
            else:
                content_types = _header_values(headers, b"content-type")
                if content_types != [b"application/json"]:
                    raise _HTTPFailure("invalid_request")
                body = await _read_body(
                    receive,
                    maximum=REQUEST_BODY_BYTES_LIMIT,
                    expected_length=expected_length,
                )
                document = _strict_json_object(body)
                candidate_id = document.get("request_id")
                try:
                    request_id = _UUID_ADAPTER.validate_python(candidate_id)
                except ValidationError:
                    request_id = None
                version = document.get("contract_version")
                if type(version) is str and version != "v1":
                    raise _HTTPFailure("unsupported_version")
                if version != "v1":
                    raise _HTTPFailure("invalid_request")
                try:
                    parsed = adapter_for("http-v1", route.request_schema).validate_python(document)
                except ValidationError:
                    raise _HTTPFailure("invalid_request") from None
                state = scope.setdefault("state", {})
                if not isinstance(state, dict):
                    raise _HTTPFailure("internal_error")
                state["contract_request"] = parsed
                state["request_id"] = request_id
            dispatched = True
            if route.request_schema in _RUN_REQUEST_SCHEMAS:
                await self._dispatch_run(scope, receive, tracked_send)
            else:
                await self._app(scope, receive, tracked_send)
        except _HTTPFailure as error:
            if response_started:
                return
            status = _ERROR_STATUSES.get(error.code, 500)
            await _send_json(send, status, _error_payload(error.code, request_id))
        except Exception as error:
            if response_started:
                return
            code = _map_exception(error) if dispatched else "internal_error"
            await _send_json(send, _ERROR_STATUSES[code], _error_payload(code, request_id))


async def _finish_awaitable(
    awaitable: Awaitable[object],
    *,
    cancel_on_caller_cancellation: bool,
) -> BaseException | None:
    task = asyncio.ensure_future(awaitable)
    cancellation: asyncio.CancelledError | None = None
    while not task.done():
        try:
            await asyncio.shield(task)
        except asyncio.CancelledError as error:
            if cancellation is None:
                cancellation = error
                if cancel_on_caller_cancellation and not task.done():
                    task.cancel()
        except BaseException:
            break
    try:
        task.result()
    except BaseException as error:
        return cancellation or error
    return cancellation


async def _drain_cleanup(awaitable: Awaitable[object]) -> BaseException | None:
    return await _finish_awaitable(
        awaitable,
        cancel_on_caller_cancellation=False,
    )


async def _cancel_and_drain(awaitable: Awaitable[object]) -> BaseException | None:
    return await _finish_awaitable(
        awaitable,
        cancel_on_caller_cancellation=True,
    )


async def _cancel_tasks(
    *tasks: asyncio.Task[Any],
) -> asyncio.CancelledError | None:
    for task in tasks:
        if not task.done():
            task.cancel()
    cleanup_error = await _drain_cleanup(asyncio.gather(*tasks, return_exceptions=True))
    if isinstance(cleanup_error, asyncio.CancelledError):
        return cleanup_error
    return None


__all__ = [
    "H11_INCOMPLETE_EVENT_BYTES_LIMIT",
    "HEADER_BYTES_LIMIT",
    "REQUEST_BODY_BYTES_LIMIT",
    "RESPONSE_BODY_BYTES_LIMIT",
]
