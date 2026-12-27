"""Wire-level HTTP validation, loopback checks, and JSON response helpers."""

from __future__ import annotations

import json
import math
from dataclasses import dataclass
from ipaddress import IPv4Address, IPv6Address, ip_address
from typing import get_args

from fastapi import Request, Response
from pydantic import BaseModel, TypeAdapter
from starlette.types import Receive, Scope, Send

from harness.config import AgentConfig
from harness.domain.common import UUIDv4, canonical_json_bytes
from harness.domain.dialogue import DialogueFailure
from harness.domain.http_v1 import ErrorCode, ErrorDetail, ErrorResponse
from harness.domain.memory import AgentDomainFailure
from harness.domain.planner import PlannerFailure

HEADER_BYTES_LIMIT = 16_384
REQUEST_BODY_BYTES_LIMIT = 262_144
RESPONSE_BODY_BYTES_LIMIT = 65_536

_UUID_ADAPTER = TypeAdapter(UUIDv4)
_ERROR_STATUSES: dict[ErrorCode, int] = {
    "invalid_request": 400,
    "unauthorized": 401,
    "unsupported_version": 426,
    "namespace_conflict": 409,
    "overloaded": 429,
    "deadline_exceeded": 504,
    "agent_unavailable": 503,
    "invalid_model_output": 422,
    "memory_conflict": 409,
    "not_found": 404,
    "internal_error": 500,
}
_VALID_ERROR_CODES: frozenset[str] = frozenset(get_args(ErrorCode))


def _coerce_error_code(code: str) -> ErrorCode:
    if code in _VALID_ERROR_CODES:
        for known in _ERROR_STATUSES:
            if known == code:
                return known
    return "internal_error"


class _HTTPFailure(Exception):
    def __init__(self, code: ErrorCode) -> None:
        self.code = code
        super().__init__(code)


@dataclass(frozen=True, slots=True)
class _RouteContract:
    method: str
    path: str
    authenticated: bool
    request_schema: str | None


_ROUTES = (
    _RouteContract("GET", "/livez", False, None),
    _RouteContract("GET", "/readyz", True, None),
    _RouteContract("POST", "/v1/namespaces/acquire", True, "acquire_request"),
    _RouteContract("POST", "/v1/namespaces/heartbeat", True, "lease_request"),
    _RouteContract("POST", "/v1/namespaces/release", True, "lease_request"),
    _RouteContract("POST", "/v1/plan", True, "plan_request"),
    _RouteContract("POST", "/v1/dialogue", True, "dialogue_request"),
    _RouteContract("POST", "/v1/memory/reconcile", True, "memory_reconcile_request"),
    _RouteContract("POST", "/v1/memory/commit", True, "memory_commit_request"),
    _RouteContract("POST", "/v1/memory/delete", True, "memory_delete_request"),
    _RouteContract("POST", "/v1/runs/cancel", True, "cancel_request"),
)
_ROUTE_BY_KEY = {(route.method, route.path): route for route in _ROUTES}
_RUN_REQUEST_SCHEMAS = frozenset({"plan_request", "dialogue_request"})
_MAX_REQUEST_LINE_BYTES = max(
    len(f"{route.method} {route.path} HTTP/1.1\r\n".encode("ascii")) for route in _ROUTES
)
H11_INCOMPLETE_EVENT_BYTES_LIMIT = HEADER_BYTES_LIMIT + _MAX_REQUEST_LINE_BYTES + len(b"\r\n")


def _unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def _reject_constant(value: str) -> object:
    del value
    raise ValueError("non-finite JSON number")


def _strict_json_object(body: bytes) -> dict[str, object]:
    try:
        text = body.decode("utf-8", errors="strict")
        value = json.loads(
            text,
            object_pairs_hook=_unique_object,
            parse_constant=_reject_constant,
        )
        if type(value) is not dict:
            raise ValueError("JSON root must be an object")
        pending: list[object] = [value]
        while pending:
            current = pending.pop()
            if type(current) is str:
                current.encode("utf-8", errors="strict")
            elif type(current) is dict:
                for key, item in current.items():
                    key.encode("utf-8", errors="strict")
                    pending.append(item)
            elif type(current) is list:
                pending.extend(current)
            elif type(current) is float and not math.isfinite(current):
                raise ValueError("non-finite JSON number")
        return value
    except Exception:
        raise _HTTPFailure("invalid_request") from None


def _header_values(headers: list[tuple[bytes, bytes]], name: bytes) -> list[bytes]:
    return [value for key, value in headers if key.lower() == name]


def _parse_host(value: bytes) -> tuple[IPv4Address | IPv6Address, int]:
    try:
        text = value.decode("ascii", errors="strict")
        if text.startswith("["):
            closing = text.find("]")
            if closing <= 1 or text[closing + 1 : closing + 2] != ":":
                raise ValueError
            host_text = text[1:closing]
            port_text = text[closing + 2 :]
        else:
            host_text, separator, port_text = text.rpartition(":")
            if not separator or ":" in host_text:
                raise ValueError
        if not port_text or not port_text.isascii() or not port_text.isdecimal():
            raise ValueError
        port = int(port_text)
        if str(port) != port_text or not 1 <= port <= 65_535 or "%" in host_text:
            raise ValueError
        address = ip_address(host_text)
        if not address.is_loopback:
            raise ValueError
        return address, port
    except (UnicodeError, ValueError):
        raise _HTTPFailure("unauthorized") from None


def _valid_loopback_scope(scope: Scope, config: AgentConfig, host: bytes) -> bool:
    client = scope.get("client")
    server = scope.get("server")
    if (
        not isinstance(client, tuple)
        or len(client) != 2
        or not isinstance(client[0], str)
        or not isinstance(server, tuple)
        or len(server) != 2
        or not isinstance(server[0], str)
        or type(server[1]) is not int
    ):
        return False
    try:
        client_address = ip_address(client[0])
        server_address = ip_address(server[0])
        host_address, host_port = _parse_host(host)
    except (ValueError, _HTTPFailure):
        return False
    return (
        client_address.is_loopback
        and server_address.is_loopback
        and server_address == config.http.bind
        and server[1] == config.http.port
        and host_address == server_address
        and host_port == server[1]
    )


async def _read_body(
    receive: Receive,
    *,
    maximum: int,
    expected_length: int | None,
) -> bytes:
    body = bytearray()
    while True:
        message = await receive()
        if message.get("type") != "http.request":
            raise _HTTPFailure("invalid_request")
        chunk = message.get("body", b"")
        more_body = message.get("more_body", False)
        if type(chunk) is not bytes or type(more_body) is not bool:
            raise _HTTPFailure("invalid_request")
        if len(chunk) > maximum - len(body):
            raise _HTTPFailure("invalid_request")
        body.extend(chunk)
        if not more_body:
            break
    if expected_length is not None and expected_length != len(body):
        raise _HTTPFailure("invalid_request")
    return bytes(body)


def _error_payload(code: ErrorCode, request_id: str | None) -> ErrorResponse:
    return ErrorResponse(
        contract_version="v1",
        request_id=request_id,
        error=ErrorDetail(code=code),
    )


async def _send_json(send: Send, status: int, value: BaseModel | object) -> None:
    try:
        body = canonical_json_bytes(value)
    except Exception:
        body = canonical_json_bytes(_error_payload("internal_error", None))
        status = 500
    if len(body) > RESPONSE_BODY_BYTES_LIMIT:
        body = canonical_json_bytes(_error_payload("internal_error", None))
        status = 500
    await send(
        {
            "type": "http.response.start",
            "status": status,
            "headers": [
                (b"content-length", str(len(body)).encode("ascii")),
                (b"content-type", b"application/json"),
                (b"cache-control", b"no-store"),
            ],
        }
    )
    await send({"type": "http.response.body", "body": body})


def _response(value: BaseModel | object, *, status_code: int = 200) -> Response:
    try:
        body = canonical_json_bytes(value)
    except Exception:
        raise _HTTPFailure("internal_error") from None
    if len(body) > RESPONSE_BODY_BYTES_LIMIT:
        raise _HTTPFailure("internal_error")
    return Response(
        content=body,
        status_code=status_code,
        media_type="application/json",
        headers={"Cache-Control": "no-store"},
    )


def _request_value(request: Request, expected: type[BaseModel]) -> BaseModel:
    value = getattr(request.state, "contract_request", None)
    if not isinstance(value, expected):
        raise _HTTPFailure("internal_error")
    return value


def _map_exception(error: Exception) -> ErrorCode:
    if isinstance(error, _HTTPFailure):
        return error.code
    if isinstance(error, (PlannerFailure, DialogueFailure, AgentDomainFailure)):
        return _coerce_error_code(error.code)
    return "internal_error"
