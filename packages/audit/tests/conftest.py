"""Shared test fixtures for Mornlea architectural audit tests."""

from pathlib import Path

import pytest
from audit.common import get_repo_root


@pytest.fixture(scope="session")
def repo_root() -> Path:
    """Fixture providing repository root path."""
    return get_repo_root()
