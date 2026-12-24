"""Shared strict Pydantic base model and field validators for agent config."""

from __future__ import annotations

import re
import unicodedata

from pydantic import BaseModel, ConfigDict

_ENV_NAME = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
_URI_SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
_DNS_LABEL = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?$")


class _StrictFrozenModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, strict=True)


def _has_control(value: str) -> bool:
    return any(unicodedata.category(character) == "Cc" for character in value)


def _validate_nonempty_text(value: str, *, field: str) -> str:
    if not value or value != value.strip() or _has_control(value):
        raise ValueError(f"{field} must be non-empty text without edge whitespace or controls")
    try:
        value.encode("utf-8")
    except UnicodeEncodeError as error:
        raise ValueError(f"{field} must be valid UTF-8") from error
    return value


def _validate_env_name(value: str, *, field: str) -> str:
    _validate_nonempty_text(value, field=field)
    if _ENV_NAME.fullmatch(value) is None:
        raise ValueError(f"{field} must be a valid environment variable name")
    return value
