"""Gateway-stack isolation gate for `harness`.

Nothing under `harness/**` may import `app`, `fastapi`, or `uvicorn`; gateway
composition belongs solely to `app/`.
"""

from __future__ import annotations

import ast
from pathlib import Path

AGENT_ROOT = Path(__file__).resolve().parents[1]
SCAN_ROOTS = (AGENT_ROOT / "harness" / "src",)
FORBIDDEN_ROOTS = frozenset({"app", "fastapi", "uvicorn"})
DYNAMIC_LOADERS = frozenset({"import_module", "__import__"})


def _module_name(path: Path, src_root: Path) -> str:
    """Derive a dotted module name from a source path for error reporting."""

    relative = path.relative_to(src_root).with_suffix("")
    parts = relative.parts
    if parts[-1] == "__init__":
        parts = parts[:-1]
    return ".".join(parts)


def _forbidden_root(dotted: str) -> str | None:
    """Return the top-level segment if it hits the gateway stack, otherwise None."""

    root = dotted.split(".", 1)[0]
    return root if root in FORBIDDEN_ROOTS else None


def _resolve_from(module: str, level: int, target: str | None, *, is_package: bool) -> str:
    """Resolve a relative import target module; return a sentinel on invalid level."""

    if level == 0:
        return target or ""
    package_parts = module.split(".") if is_package else module.split(".")[:-1]
    keep = len(package_parts) - (level - 1)
    if keep < 1:
        return "<invalid-relative-import>"
    base = package_parts[:keep]
    return ".".join((*base, *(target.split(".") if target else ())))


def _loader_name(func: ast.AST) -> str:
    """Extract the callable name from a Call node, supporting bare names and attributes."""

    if isinstance(func, ast.Name):
        return func.id
    if isinstance(func, ast.Attribute):
        return func.attr
    return ""


def _boundary_errors() -> list[str]:
    """Scan all roots and return gateway-stack violations (empty means pass)."""

    errors: list[str] = []
    for src_root in SCAN_ROOTS:
        for path in sorted(src_root.rglob("*.py")):
            module = _module_name(path, src_root)
            try:
                tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
            except (SyntaxError, UnicodeError) as error:
                errors.append(f"{path}:{getattr(error, 'lineno', 0)}: {error}")
                continue
            is_package = path.name == "__init__.py"
            for node in ast.walk(tree):
                if isinstance(node, ast.Import):
                    for alias in node.names:
                        hit = _forbidden_root(alias.name)
                        if hit is not None:
                            errors.append(
                                f"{path}:{node.lineno}: {module} must not import "
                                f"gateway stack {hit}"
                            )
                elif isinstance(node, ast.ImportFrom):
                    target = _resolve_from(module, node.level, node.module, is_package=is_package)
                    hit = _forbidden_root(target) if target else None
                    if hit is not None:
                        errors.append(
                            f"{path}:{node.lineno}: {module} must not import gateway stack {hit}"
                        )
                elif isinstance(node, ast.Call):
                    if _loader_name(node.func) not in DYNAMIC_LOADERS:
                        continue
                    for arg in node.args:
                        if isinstance(arg, ast.Constant) and isinstance(arg.value, str):
                            hit = _forbidden_root(arg.value)
                            if hit is not None:
                                errors.append(
                                    f"{path}:{node.lineno}: {module} must not dynamically load "
                                    f"gateway stack {hit}"
                                )
    return errors


def test_harness_never_imports_gateway_stack() -> None:
    assert _boundary_errors() == []
