"""Tests for local check entry points and platform contracts."""

import os
import shutil
import subprocess
from collections import deque
from pathlib import Path


def _make_target_is_phony(makefile: str, target: str) -> bool:
    """Check if target is declared in a .PHONY line."""
    for line in makefile.splitlines():
        if line.startswith(".PHONY:"):
            tokens = line.split(":", 1)[1].split()
            if target in tokens:
                return True
    return False


def _make_target_recipe(makefile: str, target: str) -> str:
    """Extract tab-indented recipe lines for target."""
    lines = makefile.splitlines()
    for idx, line in enumerate(lines):
        if line == f"{target}:" or line.startswith(f"{target}:"):
            recipe_lines: list[str] = []
            for cand in lines[idx + 1 :]:
                if cand.startswith("\t"):
                    recipe_lines.append(cand)
                    continue
                if not cand.strip() or cand.strip().startswith("#"):
                    continue
                break
            return "\n".join(recipe_lines)
    raise ValueError(f"target {target} not found in Makefile")


def _write_executable(path: Path | str, content: str | bytes) -> None:
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(content, str):
        p.write_text(content, encoding="utf-8")
    else:
        p.write_bytes(content)
    p.chmod(0o755)


def _ci_recorder_source(name: str) -> str:
    return f"""#!/usr/bin/env bash
[[ $PWD -ef "$CI_TEST_ROOT" ]] || exit 92
printf '{name}' >> "$CI_TEST_LOG"
printf '\\t%s' "$@" >> "$CI_TEST_LOG"
printf '\\n' >> "$CI_TEST_LOG"
count=$(wc -l < "$CI_TEST_LOG")
(( count != ${{CI_TEST_FAIL_AT:-0}} )) || exit 42
"""


def _ci_command_recorder(tmp_path: Path) -> tuple[Path, Path]:
    bin_dir = tmp_path / "bin"
    log_file = tmp_path / "commands"
    for name in ["make"]:
        _write_executable(bin_dir / name, _ci_recorder_source(name))
    return bin_dir, log_file


def _ci_fixture_bin(tmp_path: Path, commands: list[str]) -> Path:
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    for cmd in commands:
        if cmd == "bash":
            continue
        _write_executable(bin_dir / cmd, "#!/usr/bin/env bash\nexit 0\n")
    bash_path = shutil.which("bash")
    assert bash_path
    bash_symlink = bin_dir / "bash"
    if not bash_symlink.exists():
        bash_symlink.symlink_to(bash_path)
    return bin_dir


def _ci_environment(path: str, extra_env: list[str] | None = None) -> dict[str, str]:
    env = dict(os.environ)
    env["PATH"] = path
    if extra_env:
        for item in extra_env:
            k, v = item.split("=", 1)
            env[k] = v
    return env


def test_ci_entrypoints_own_required_commands(repo_root: Path) -> None:
    """Verify Makefile rules, phonies, and commands for all CI targets."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")
    targets = {
        "ci-preflight": (
            "",
            [
                "scripts/ci/doctor.sh preflight",
                "uv sync --locked --project packages/audit",
                "node --test scripts/agent-hooks/guard.test.mjs",
                "$(MAKE) comment-language-check",
                "uv run pytest packages/audit",
            ],
        ),
        "ci-rust-quality": (
            "",
            [
                "scripts/ci/doctor.sh rust",
                "$(MAKE) rust",
                "scripts/ci/run-rust-quality.sh",
            ],
        ),
        "ci-integration-server": (
            "",
            ["scripts/ci/run-integration-server.sh"],
        ),
    }

    for target, (prereq, commands) in targets.items():
        assert _make_target_is_phony(makefile, target), f"{target} is not phony"
        help_recipe = _make_target_recipe(makefile, "help")
        assert f"make {target} " in help_recipe, f"help omits {target}"

        header = f"{target}: {prereq}" if prereq else f"{target}:"
        assert header in makefile.splitlines(), f"missing exact rule {header!r}"

        body = _make_target_recipe(makefile, target)
        last_idx = -1
        for cmd in commands:
            idx = body.find(cmd)
            assert idx >= 0 and idx > last_idx, (
                f"missing or reordered command {cmd!r} in {target}"
            )
            last_idx = idx

        res = subprocess.run(
            ["make", "-n", target],
            cwd=repo_root,
            capture_output=True,
            text=True,
            check=False,
        )
        assert res.returncode == 0, f"make -n {target} failed: {res.stderr}"

    # Check transitive dependency boundaries
    edges: dict[str, list[str]] = {}
    for line in makefile.splitlines():
        if line.startswith(("\t", "#")) or "=" in line:
            continue
        if ":" in line:
            left, right = line.split(":", 1)
            for name in left.split():
                edges.setdefault(name, []).extend(right.split())

    for target in [
        "rust",
        "rust-check",
        "companion-agent-check",
        "companion-agent-integration",
    ]:
        queue = deque([target])
        seen = set()
        while queue:
            node = queue.popleft()
            if node in seen:
                continue
            seen.add(node)
            assert not node.startswith(("ci-", "godot-")), (
                f"non-CI target {target} reaches {node}"
            )
            queue.extend(edges.get(node, []))


def test_ci_integration_ordered_commands_and_failures(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify integration script executes ordered commands and halts at failure points."""
    commands = [
        "doctor\tagent",
        "make\tcompanion-agent-check",
        "make\tcompanion-agent-integration",
    ]

    for fail_at in range(len(commands) + 1):
        fixture_root = tmp_path / f"int_server_{fail_at}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        script_path = fixture_root / "scripts" / "ci" / "run-integration-server.sh"
        _write_executable(
            script_path,
            (repo_root / "scripts" / "ci" / "run-integration-server.sh").read_text(
                encoding="utf-8"
            ),
        )
        bin_dir, log_file = _ci_command_recorder(fixture_root)
        _write_executable(
            fixture_root / "scripts" / "ci" / "doctor.sh",
            _ci_recorder_source("doctor"),
        )

        res = subprocess.run(
            [str(script_path)],
            cwd=fixture_root,
            env=_ci_environment(
                f"{bin_dir}:{os.environ.get('PATH', '')}",
                [
                    f"CI_TEST_LOG={log_file}",
                    f"CI_TEST_FAIL_AT={fail_at}",
                    f"CI_TEST_ROOT={fixture_root}",
                ],
            ),
            capture_output=True,
            text=True,
            check=False,
        )
        expected_fail = fail_at > 0
        assert (res.returncode != 0) == expected_fail

        want = commands[:fail_at] if fail_at > 0 else commands
        got = (
            log_file.read_text(encoding="utf-8").strip().splitlines()
            if log_file.exists()
            else []
        )
        assert got == want, f"server fail_at={fail_at}: got {got}, want {want}"


def test_ci_rust_quality_preparation(repo_root: Path, tmp_path: Path) -> None:
    script = tmp_path / "scripts/ci/run-rust-quality.sh"
    _write_executable(
        script,
        (repo_root / "scripts/ci/run-rust-quality.sh").read_text(encoding="utf-8"),
    )
    bin_dir, log_file = _ci_command_recorder(tmp_path)
    for command, project in [("uv", "agent"), ("cargo", "engine")]:
        (tmp_path / "packages" / project).mkdir(parents=True)
        _write_executable(
            bin_dir / command,
            _ci_recorder_source(command).replace(
                '"$CI_TEST_ROOT"', f'"$CI_TEST_ROOT/packages/{project}"'
            ),
        )
    _write_executable(
        bin_dir / "make",
        _ci_recorder_source("make")
        + '[[ $MORNLEA_AGENT_PYTHON == "$CI_TEST_ROOT/packages/agent/.venv/bin/python" ]] || exit 94\n',
    )

    for args, expected in [
        ([], ["uv\tsync\t--locked", "make\trust-check"]),
        (
            ["--persistence"],
            ["cargo\ttest\t--locked\t-p\tserver\t--test\tpersistence_failure"],
        ),
        (["unexpected"], []),
    ]:
        for fail_at in range(len(expected) + 1):
            log_file.write_text("", encoding="utf-8")
            result = subprocess.run(
                [str(script), *args],
                cwd=tmp_path,
                env=_ci_environment(
                    f"{bin_dir}:{os.environ.get('PATH', '')}",
                    [
                        f"CI_TEST_ROOT={tmp_path}",
                        f"CI_TEST_LOG={log_file}",
                        f"CI_TEST_FAIL_AT={fail_at}",
                    ],
                ),
                capture_output=True,
                text=True,
                check=False,
            )
            assert result.returncode == (42 if fail_at else 0 if expected else 2), (
                result.stderr
            )
            assert (
                log_file.read_text(encoding="utf-8").splitlines()
                == expected[: fail_at or None]
            )


def test_ci_doctor_profiles_and_failures(repo_root: Path, tmp_path: Path) -> None:
    """Verify doctor.sh validation profiles, failure diagnostics, and exit codes."""
    script = repo_root / "scripts" / "ci" / "doctor.sh"
    profiles = {
        "preflight": ["bash", "git", "node", "python3", "uv"],
        "audit": ["bash", "python3", "uv"],
        "rust": [
            "bash",
            "cargo",
            "cc",
            "git",
            "make",
            "python3",
            "rustc",
            "rustup",
            "uv",
        ],
        "agent": ["bash", "python3", "uv"],
        "godot-static": ["bash", "make", "python3"],
        "godot-runtime": [
            "bash",
            "uname",
            "cargo",
            "cc",
            "clang++",
            "codesign",
            "curl",
            "ditto",
            "git",
            "install_name_tool",
            "make",
            "nm",
            "patch",
            "perl",
            "pgrep",
            "python3",
            "rustc",
            "rustup",
            "sandbox-exec",
            "shasum",
            "tar",
            "unzip",
            "uv",
            "xcrun",
        ],
    }

    for profile, commands in profiles.items():
        bin_dir = _ci_fixture_bin(tmp_path / f"doc_{profile}", commands)
        res = subprocess.run(
            [str(script), profile],
            cwd=repo_root,
            env=_ci_environment(str(bin_dir)),
            capture_output=True,
            text=True,
            check=False,
        )
        assert res.returncode == 0, f"doctor {profile} failed: {res.stderr}"
        assert res.stdout + res.stderr == f"CI dependency profile passed: {profile}\n"

        if profile.startswith("godot-") or profile in (
            "audit",
            "rust",
            "preflight",
            "agent",
        ):
            for missing in commands:
                if missing == "bash":
                    continue
                selected = [c for c in commands if c != missing]
                missing_bin = _ci_fixture_bin(
                    tmp_path / f"doc_{profile}_miss_{missing}", selected
                )
                res = subprocess.run(
                    [str(script), profile],
                    cwd=repo_root,
                    env=_ci_environment(str(missing_bin)),
                    capture_output=True,
                    text=True,
                    check=False,
                )
                want = f"missing required executable for {profile}: {missing}\n"
                assert res.returncode != 0 and (res.stdout + res.stderr) == want

    # Reports in lexical order
    bin_dir = _ci_fixture_bin(tmp_path / "doc_order", ["bash", "git", "node"])
    res = subprocess.run(
        [str(script), "preflight"],
        cwd=repo_root,
        env=_ci_environment(str(bin_dir)),
        capture_output=True,
        text=True,
        check=False,
    )
    assert res.returncode != 0
    assert (res.stdout + res.stderr) == (
        "missing required executable for preflight: python3\n"
        "missing required executable for preflight: uv\n"
    )

    # Unknown profile
    res = subprocess.run(
        [str(script), "unknown"],
        cwd=repo_root,
        env=_ci_environment(str(bin_dir)),
        capture_output=True,
        text=True,
        check=False,
    )
    assert res.returncode == 2
    assert "usage: doctor.sh <" in (res.stdout + res.stderr)


def test_ci_preflight_recipe_order_and_boundary(repo_root: Path) -> None:
    """Verify ci-preflight recipe command order and boundary exclusions."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")
    recipe = _make_target_recipe(makefile, "ci-preflight")

    ordered = [
        "scripts/ci/doctor.sh preflight",
        "uv sync --locked --project packages/audit",
        "node --test scripts/agent-hooks/guard.test.mjs",
        "$(MAKE) comment-language-check",
        "uv run pytest packages/audit",
    ]

    last = -1
    for cmd in ordered:
        idx = recipe.find(cmd)
        assert idx >= 0, f"ci-preflight is missing {cmd!r}"
        assert idx > last, f"ci-preflight command order is wrong around {cmd!r}"
        last = idx

    audit_cmd = ordered[-1]
    audit_invocations = 0
    for line in recipe.splitlines():
        if line.strip().startswith("uv run pytest packages/audit"):
            audit_invocations += 1
            assert line.strip() == audit_cmd
    assert audit_invocations == 1

    for forbidden in [
        "npx",
        "openspec",
        "cargo",
        "make rust",
        "gofmt",
        "package-inventory",
        "package-native-artifact",
        "verify-native-artifact",
        "scripts/godot",
        "godot-",
    ]:
        assert forbidden not in recipe, f"ci-preflight must not invoke {forbidden!r}"
