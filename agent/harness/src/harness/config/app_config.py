"""Application-level agent configuration, config path lookup, and secret resolution."""

from __future__ import annotations

import os
from collections.abc import Mapping
from pathlib import Path
from typing import Literal

import yaml
from pydantic import SecretStr, ValidationError

from .http_config import HTTPConfig
from .limits_config import LimitConfig
from .memory_config import StorageConfig
from .model_config import ProviderConfig
from .shared import _has_control, _StrictFrozenModel

_CONFIG_ENV_VAR = "MORNLEA_AGENT_CONFIG"


class ConfigError(ValueError):
    """Invalid configuration error describing fields without leaking secrets."""


class AgentConfig(_StrictFrozenModel):
    config_version: Literal["v1"]
    http: HTTPConfig
    storage: StorageConfig
    provider: ProviderConfig
    limits: LimitConfig = LimitConfig()


class ResolvedSecrets(_StrictFrozenModel):
    http_bearer_token: SecretStr
    provider_api_key: SecretStr


class _UniqueKeyLoader(yaml.SafeLoader):
    pass


def _construct_unique_mapping(
    loader: _UniqueKeyLoader, node: yaml.MappingNode, deep: bool = False
) -> dict[object, object]:
    loader.flatten_mapping(node)
    result: dict[object, object] = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=deep)
        try:
            duplicate = key in result
        except TypeError as error:
            raise yaml.constructor.ConstructorError(
                "while constructing a mapping",
                node.start_mark,
                "found an unhashable key",
                key_node.start_mark,
            ) from error
        if duplicate:
            raise yaml.constructor.ConstructorError(
                "while constructing a mapping",
                node.start_mark,
                f"found duplicate key {key!r}",
                key_node.start_mark,
            )
        result[key] = loader.construct_object(value_node, deep=deep)
    return result


_UniqueKeyLoader.add_constructor(
    yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG,
    _construct_unique_mapping,
)


def _format_validation_fields(error: ValidationError) -> str:
    fields = []
    for item in error.errors(include_url=False, include_context=False, include_input=False):
        fields.append(".".join(str(part) for part in item["loc"]))
    return ", ".join(dict.fromkeys(fields)) or "root"


def resolve_config_path(explicit: str | os.PathLike[str] | None = None) -> Path:
    """Resolve config path from explicit arg, `MORNLEA_AGENT_CONFIG`, or default."""

    if explicit is not None:
        return Path(explicit)
    configured = os.environ.get(_CONFIG_ENV_VAR)
    if configured:
        return Path(configured)
    return Path("config.yaml")


def load_config(path: str | os.PathLike[str]) -> AgentConfig:
    """Load a YAML mapping and resolve SQLite paths relative to the config file."""

    try:
        config_path = Path(path).expanduser().resolve(strict=False)
        raw_bytes = config_path.read_bytes()
        document = raw_bytes.decode("utf-8", errors="strict")
        raw = yaml.load(document, Loader=_UniqueKeyLoader)
    except (OSError, RuntimeError, UnicodeError, yaml.YAMLError):
        raise ConfigError("unable to load configuration: invalid path, YAML, or UTF-8") from None
    if type(raw) is not dict:
        raise ConfigError("configuration root must be a single YAML mapping")
    try:
        return AgentConfig.model_validate(raw, context={"config_dir": config_path.parent})
    except ValidationError as error:
        raise ConfigError(
            f"invalid configuration fields: {_format_validation_fields(error)}"
        ) from None


def _secret_from_environment(environment: Mapping[str, str], name: str) -> SecretStr:
    value = environment.get(name)
    if (
        type(value) is not str
        or not value
        or any(character.isspace() for character in value)
        or _has_control(value)
    ):
        raise ConfigError(
            f"environment variable {name} must contain a non-empty header-safe secret"
        )
    try:
        value.encode("ascii", errors="strict")
    except UnicodeEncodeError:
        raise ConfigError(
            f"environment variable {name} must contain an ASCII header-safe secret"
        ) from None
    return SecretStr(value)


def resolve_secrets(
    config: AgentConfig,
    environment: Mapping[str, str] | None = None,
) -> ResolvedSecrets:
    """Resolve secrets after structural validation without exposing values in errors or repr."""

    source = os.environ if environment is None else environment
    return ResolvedSecrets(
        http_bearer_token=_secret_from_environment(source, config.http.bearer_token_env),
        provider_api_key=_secret_from_environment(source, config.provider.api_key_env),
    )
