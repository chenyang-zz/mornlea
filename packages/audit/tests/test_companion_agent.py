"""Tests for companion agent service boundaries, contracts, and Go production isolation."""

from collections import deque
import os
from pathlib import Path
import re


COMPANION_GO_PRODUCTION_ROOTS = [
    "packages/client/cmd/mornlea",
    "packages/client/cmd/mornlea/app",
    "packages/server/cmd/mornlea-server",
    "packages/server/server",
    "packages/shared/companion",
]

COMPANION_GO_FORBIDDEN_IMPORT_ALLOWLIST = {
    "packages/client/cmd/mornlea/benchmark": {
        "os/exec": "benchmark mode runs standalone server probe, not used in companion agent assembly",
    },
    "packages/client/audio": {
        "C": "Darwin audio bridge, not used in companion agent assembly",
    },
    "packages/client/client": {
        "C": "Rust client ABI bridge, not used in companion agent assembly",
    },
    "packages/shared/nativeabi": {
        "C": "Rust engine ABI bridge, not used in companion agent assembly",
    },
}


def _extract_go_imports(content: str) -> list[str]:
    """Extract raw import paths from Go source code."""
    text = re.sub(r"/\*.*?\*/", "", content, flags=re.DOTALL)
    imports: list[str] = []
    in_import_block = False

    for raw in text.splitlines():
        line = raw.split("//")[0].strip()
        if not line:
            continue

        if in_import_block:
            if line == ")" or line.startswith(")"):
                in_import_block = False
                continue
            match = re.search(r"\"([^\"]+)\"", line)
            if match:
                imports.append(match.group(1).strip())
        else:
            if line.startswith("import (") or line == "import(":
                in_import_block = True
                continue
            if line.startswith("import ") or line.startswith("import\t"):
                rest = line[len("import") :].strip()
                if rest == "(":
                    in_import_block = True
                    continue
                match = re.search(r"\"([^\"]+)\"", rest)
                if match:
                    imports.append(match.group(1).strip())

    return imports


def load_companion_production_import_graph(root: Path) -> dict[str, list[str]]:
    """Build Go production import graph covering all top-level repository packages."""
    graph: dict[str, list[str]] = {}
    module_prefix = "github.com/channing771/mornlea/"
    top_dirs = [
        "packages/contracts",
        "packages/shared",
        "packages/server",
        "packages/client",
        "packages/tools",
        "packages/audit",
    ]

    for top in top_dirs:
        top_path = root / top
        if not top_path.is_dir():
            continue
        for current, dirs, files in os.walk(top_path):
            current_path = Path(current)
            go_files = [
                f for f in files if f.endswith(".go") and not f.endswith("_test.go")
            ]
            if not go_files:
                continue

            imports_set: set[str] = set()
            for gf in go_files:
                content = (current_path / gf).read_text(encoding="utf-8")
                for imp in _extract_go_imports(content):
                    if imp.startswith(module_prefix):
                        imp = imp[len(module_prefix) :]
                    imports_set.add(imp)

            rel_path = current_path.relative_to(root).as_posix()
            graph[rel_path] = sorted(imports_set)

    return graph


def companion_go_production_boundary_violations(
    graph: dict[str, list[str]], roots: list[str]
) -> list[str]:
    """Traverse production dependency graph and verify no forbidden imports are reachable."""
    module_prefix = "github.com/channing771/mornlea/"
    forbidden = {"C", "os/exec", "runtime/cgo"}
    visited: set[str] = set()
    queue = deque(roots)
    violations: list[str] = []

    while queue:
        pkg = queue.popleft()
        if pkg in visited:
            continue
        visited.add(pkg)

        imports = graph.get(pkg)
        if imports is None:
            violations.append(
                f"companion production dependency closure missing source package {pkg}"
            )
            continue

        for imported in imports:
            if imported.startswith(module_prefix):
                imported = imported[len(module_prefix) :]

            if imported in forbidden:
                allowed_map = COMPANION_GO_FORBIDDEN_IMPORT_ALLOWLIST.get(pkg, {})
                if imported not in allowed_map:
                    violations.append(
                        f"companion production closure package {pkg} imports forbidden {imported}"
                    )
                continue

            if imported in graph:
                queue.append(imported)

    violations.sort()
    return violations


def test_companion_agent_repository_boundary(repo_root: Path) -> None:
    """Verify companion agent distribution boundary files and lack of test fixtures in production."""
    agent = repo_root / "packages" / "agent"
    harness = agent / "harness" / "src" / "harness"
    gateway = agent / "app" / "src" / "app" / "gateway"

    required_files = [
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "http-v1"
        / "manifest.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "http-v1"
        / "schema.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "mcp-v1"
        / "manifest.json",
        repo_root
        / "packages"
        / "contracts"
        / "companion-agent"
        / "mcp-v1"
        / "schema.json",
        agent / "pyproject.toml",
        agent / "uv.lock",
        gateway / "app.py",
        harness / "tools" / "mcp_session.py",
        harness / "agents" / "companion" / "planner_factory.py",
        harness / "domain" / "http_v1.py",
        harness / "store" / "sqlite_memory.py",
        harness / "persistence" / "sqlite_schema.py",
        harness / "store" / "memory_ops.py",
        agent / "tests" / "integration" / "process.py",
    ]

    for req in required_files:
        assert req.is_file(), (
            f"companion agent distribution boundary missing file: {req.relative_to(repo_root)}"
        )

    harness_pyproject = (agent / "harness" / "pyproject.toml").read_text(
        encoding="utf-8"
    )
    for marker in [
        '"../../../packages/contracts/companion-agent/mcp-v1/manifest.json"',
        '"../../../packages/contracts/companion-agent/mcp-v1/schema.json"',
    ]:
        assert marker in harness_pyproject, (
            f"Python wheel missing shared MCP contract: {marker}"
        )

    for pub_dir in [harness, gateway]:
        for root_dir, _, files in os.walk(pub_dir):
            for file in files:
                if file.endswith(".py"):
                    name_lower = file.lower()
                    assert "fake" not in name_lower and "fixture" not in name_lower, (
                        f"test fake/fixture must not enter Python distribution: {Path(root_dir) / file}"
                    )


def test_companion_agent_make_targets(repo_root: Path) -> None:
    """Verify companion-agent Makefile targets, recipes, and command markers."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")

    for target in ["companion-agent-check", "companion-agent-integration"]:
        assert f".PHONY: {target}" in makefile or f" {target} " in makefile, (
            f"Makefile .PHONY missing {target}"
        )
        assert f"make {target}" in makefile, f"make help missing {target}"

    check_recipe = ""
    integration_recipe = ""
    lines = makefile.splitlines()
    for idx, line in enumerate(lines):
        if line == "companion-agent-check:":
            check_recipe = "\n".join(lines[idx + 1 : idx + 10])
        elif line == "companion-agent-integration:":
            integration_recipe = "\n".join(lines[idx + 1 : idx + 10])

    for cmd in [
        "uv sync --locked",
        "uv run ruff format --check .",
        "uv run ruff check .",
        "uv run mypy",
        "uv run pytest -q",
    ]:
        assert cmd in check_recipe, f"companion-agent-check missing command: {cmd}"

    for cmd in ["uv sync --locked", "tests/integration", "-race", "CrossLanguage"]:
        assert cmd in integration_recipe, (
            f"companion-agent-integration missing marker: {cmd}"
        )


def test_companion_go_production_does_not_embed_python(repo_root: Path) -> None:
    """Verify Go production closure does not import forbidden native or exec packages."""
    graph = load_companion_production_import_graph(repo_root)
    violations = companion_go_production_boundary_violations(
        graph, COMPANION_GO_PRODUCTION_ROOTS
    )
    assert not violations, (
        f"companion Go production boundary violations:\n" + "\n".join(violations)
    )


def test_companion_agent_quickstart_regex_selects_real_tests(repo_root: Path) -> None:
    """Verify test-quickstart.md regex selects exactly the 3 intended integration tests."""
    quickstart = (repo_root / "docs" / "notes" / "test-quickstart.md").read_text(
        encoding="utf-8"
    )
    match = re.search(r"`go test \./packages/server/server -run '([^']+)'`", quickstart)
    assert match, "test-quickstart.md missing go test pattern for companion agent"
    pattern = match.group(1)

    server_dir = repo_root / "packages" / "server" / "server"
    test_names: list[str] = []
    for test_file in server_dir.glob("*_test.go"):
        content = test_file.read_text(encoding="utf-8")
        for fn in re.findall(
            r"^func\s+(Test[A-Za-z0-9_]+)\s*\(", content, re.MULTILINE
        ):
            test_names.append(fn)

    test_names = sorted(set(test_names))
    regex = re.compile(pattern)
    matched = [name for name in test_names if regex.search(name)]

    expected = [
        "TestCompanionAgentHTTPProcessIntegration",
        "TestMCPAgentCrossLanguageCancellationIntegration",
        "TestMCPAgentCrossLanguageIntegration",
    ]
    assert matched == expected, (
        f"quickstart pattern {pattern!r} matched {matched}, want {expected}"
    )


def test_companion_go_production_boundary_mutations() -> None:
    """Verify synthetic mutations to Go dependency graph trigger boundary violations."""
    roots = COMPANION_GO_PRODUCTION_ROOTS
    contract: dict[str, list[str]] = {
        "packages/client/cmd/mornlea": [
            "packages/client/cmd/mornlea/benchmark",
            "packages/client/audio",
            "packages/client/client",
        ],
        "packages/client/cmd/mornlea/app": [],
        "packages/server/cmd/mornlea-server": [],
        "packages/server/server": [],
        "packages/shared/companion": [],
        "packages/client/cmd/mornlea/benchmark": ["os/exec"],
        "packages/client/audio": ["C"],
        "packages/client/client": ["C"],
        "packages/shared/nativeabi": ["C"],
    }

    base_violations = companion_go_production_boundary_violations(contract, roots)
    assert not base_violations, f"valid contract graph rejected: {base_violations}"

    for forbidden in ["os/exec", "C", "runtime/cgo"]:
        mutated = {k: list(v) for k, v in contract.items()}
        mutated["packages/shared/companion"] = mutated["packages/shared/companion"] + [
            "packages/shared/companion/pythonhelper"
        ]
        mutated["packages/shared/companion/pythonhelper"] = [forbidden]

        violations = companion_go_production_boundary_violations(mutated, roots)
        assert any("pythonhelper" in v for v in violations) and any(
            forbidden in v for v in violations
        ), f"mutated graph for {forbidden} failed to trigger violations: {violations}"
