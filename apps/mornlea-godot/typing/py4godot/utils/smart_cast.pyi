from collections.abc import Callable
from typing import Any

def register_cast_function(class_name: str, cast_function: Callable[[Any], Any]) -> None: ...
