"""Tests for local check entry points and platform contracts."""

from collections import deque
import os
from pathlib import Path
import shutil
import subprocess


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
if [[ ${{CI_TEST_LINUX:-}} == 1 ]]; then [[ $GOOS == linux && $GOARCH == amd64 && $CGO_ENABLED == 1 ]] || exit 93; fi
printf '{name}' >> "$CI_TEST_LOG"
printf '\\t%s' "$@" >> "$CI_TEST_LOG"
printf '\\n' >> "$CI_TEST_LOG"
count=$(wc -l < "$CI_TEST_LOG")
(( count != ${{CI_TEST_FAIL_AT:-0}} )) || exit 42
"""


def _ci_command_recorder(tmp_path: Path) -> tuple[Path, Path]:
    bin_dir = tmp_path / "bin"
    log_file = tmp_path / "commands"
    for name in ["make", "go"]:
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
        "ci-rust-quality": (
            "",
            [
                "scripts/ci/doctor.sh rust",
                "$(MAKE) rust",
                "scripts/ci/run-rust-quality.sh",
            ],
        ),
        "ci-frontend": (
            "",
            ["scripts/ci/doctor.sh frontend", "$(MAKE) frontend-check"],
        ),
        "ci-native-linux": (
            "",
            [
                "scripts/ci/doctor.sh native-linux",
                "$(MAKE) build-linux-server",
                "$(GO) test ./packages/shared/nativeabi ./packages/shared/core ./packages/shared/physics ./packages/client/mesh -race -count=1",
                'scripts/ci/verify-linux-bundle.sh --root "$(CURDIR)"',
                'scripts/ci/package-native-artifact.sh --platform linux-amd64 --sha "$(CI_CANDIDATE_SHA)" --root "$(CURDIR)" --manifest "$(CI_LINUX_MANIFEST)" --',
                "bin/mornlea-server bin/libmornlea_engine.so packages/engine/target/release/libmornlea_engine.so",
            ],
        ),
        "ci-native-macos": (
            "",
            [
                "scripts/ci/doctor.sh native-macos",
                "$(MAKE) rust",
                "scripts/ci/platform-id.sh",
                'scripts/ci/package-native-artifact.sh --platform "$$platform" --sha "$(CI_CANDIDATE_SHA)" --root "$(CURDIR)" --manifest "$(CI_MACOS_MANIFEST)" --',
                "packages/engine/target/release/libmornlea_engine.dylib packages/engine/target/release/libmornlea_client_legacy.dylib",
            ],
        ),
        "ci-verify-linux-artifact": (
            "",
            [
                'scripts/ci/verify-native-artifact.sh --platform linux-amd64 --sha "$(CI_CANDIDATE_SHA)" --root "$(CURDIR)" --manifest "$(CI_LINUX_MANIFEST)"',
            ],
        ),
        "ci-verify-macos-artifact": (
            "",
            [
                "scripts/ci/platform-id.sh",
                'scripts/ci/verify-native-artifact.sh --platform "$$platform" --sha "$(CI_CANDIDATE_SHA)" --root "$(CURDIR)" --manifest "$(CI_MACOS_MANIFEST)"',
            ],
        ),
        "ci-linux-quality": (
            "ci-verify-linux-artifact",
            ["scripts/ci/run-linux-quality.sh"],
        ),
        "ci-race-server": (
            "ci-verify-linux-artifact",
            ["scripts/ci/run-go-race.sh server"],
        ),
        "ci-race-rest": (
            "ci-verify-linux-artifact",
            ["scripts/ci/run-go-race.sh rest"],
        ),
        "ci-race-client": (
            "ci-verify-macos-artifact",
            ["scripts/ci/run-go-race.sh client"],
        ),
        "ci-integration-server": (
            "ci-verify-linux-artifact",
            ["scripts/ci/run-integration-server.sh"],
        ),
        "ci-integration-client": (
            "ci-verify-macos-artifact",
            ["scripts/ci/run-integration-client.sh"],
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
            ["make", "-n", target, f"CI_CANDIDATE_SHA={'a' * 40}"],
            cwd=repo_root,
            capture_output=True,
            text=True,
        )
        assert res.returncode == 0, f"make -n {target} failed: {res.stderr}"
        if prereq:
            assert (
                res.stdout.count("scripts/ci/verify-native-artifact.sh --platform") == 1
            )
            assert res.stdout.find("verify-native-artifact.sh") < res.stdout.find(
                commands[0]
            )

    for var in [
        "CI_CANDIDATE_SHA ?= $(shell git rev-parse HEAD)",
        "CI_LINUX_MANIFEST := build/ci/native-linux.manifest",
        "CI_MACOS_MANIFEST := build/ci/native-macos.manifest",
    ]:
        assert var in makefile, f"missing {var}"

    # Check transitive dependency boundaries
    edges: dict[str, list[str]] = {}
    for line in makefile.splitlines():
        if line.startswith("\t") or line.startswith("#") or "=" in line:
            continue
        if ":" in line:
            left, right = line.split(":", 1)
            for name in left.split():
                edges.setdefault(name, []).extend(right.split())

    for target in ["build", "test", "run", "companion-agent-check"]:
        queue = deque([target])
        seen = set()
        while queue:
            node = queue.popleft()
            if node in seen:
                continue
            seen.add(node)
            assert not (node.startswith("ci-") or node.startswith("godot-")), (
                f"legacy {target} reaches {node}"
            )
            queue.extend(edges.get(node, []))


def test_linux_quality_platform_exclusions_are_exact(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify Linux quality package exclusion set and verify command invocations."""
    bin_dir, log_file = _ci_command_recorder(tmp_path)
    real_go = shutil.which("go")
    assert real_go

    recorder = _ci_recorder_source("go").replace("#!/usr/bin/env bash\n", "")
    fake_go_script = f"""#!/usr/bin/env bash
if [[ $1 == list ]]; then printf 'go: downloading example.com/module v1.0.0\\n' >&2; exec "{real_go}" "$@"; fi
if [[ $1 == work ]]; then exec "{real_go}" "$@"; fi
{recorder}"""
    _write_executable(bin_dir / "go", fake_go_script)

    env_path = f"{bin_dir}:{os.environ.get('PATH', '')}"

    def run_inventory(*args: str) -> list[str]:
        cmd = [str(repo_root / "scripts" / "ci" / "package-inventory.sh"), *args]
        res = subprocess.run(
            cmd,
            cwd=repo_root,
            env=_ci_environment(env_path),
            capture_output=True,
            text=True,
        )
        assert res.returncode == 0, f"package inventory failed: {res.stderr}"
        assert "go: downloading example.com/module v1.0.0" in res.stderr
        return res.stdout.split()

    all_pkgs = run_inventory("--all")
    client_pkgs = run_inventory("--slice", "client")

    prefix = "github.com/channing771/mornlea/packages/"
    excluded = [
        "client/cmd/mornlea",
        "client/cmd/mornlea/app",
        "client/cmd/mornlea/benchmark",
        "client/cmd/mornlea/capture",
        "client/cmd/mornlea/devcapture",
        "client/render/hud",
        "tools/gfxspike",
    ]

    for rel in excluded:
        full_pkg = prefix + rel
        assert full_pkg in all_pkgs, f"union lacks {rel}"
        assert full_pkg in client_pkgs, f"client slice lacks {rel}"

    excluded_set = {prefix + rel for rel in excluded}
    supported = sorted([p for p in all_pkgs if p not in excluded_set])

    quality_script = repo_root / "scripts" / "ci" / "run-linux-quality.sh"
    res = subprocess.run(
        [str(quality_script)],
        cwd=repo_root,
        env=_ci_environment(
            env_path,
            [f"CI_TEST_LOG={log_file}", f"CI_TEST_ROOT={repo_root}", "CI_TEST_LINUX=1"],
        ),
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"real quality run failed: {res.stderr}\n{res.stdout}"

    commands = log_file.read_text(encoding="utf-8").strip().splitlines()
    assert len(commands) == 3, f"quality commands = {commands}"
    compile_cmd = commands[0].split()
    vet_cmd = commands[1].split()

    assert compile_cmd[2 : len(compile_cmd) - 3] == supported
    assert vet_cmd[2:] == supported


def test_ci_entrypoints_reject_invalid_sha_and_unverified_consumers(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify CI entrypoint targets fail closed on invalid SHA and unverified artifact dependencies."""
    targets = [
        "ci-native-linux",
        "ci-native-macos",
        "ci-linux-quality",
        "ci-race-server",
        "ci-race-rest",
        "ci-race-client",
        "ci-integration-server",
        "ci-integration-client",
    ]
    for target in targets:
        fixture_root = tmp_path / f"fixture_{target}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        (fixture_root / "Makefile").write_text(
            (repo_root / "Makefile").read_text(encoding="utf-8"), encoding="utf-8"
        )
        called = fixture_root / "called"

        for script in [
            "doctor.sh",
            "run-linux-quality.sh",
            "run-go-race.sh",
            "run-integration-server.sh",
            "run-integration-client.sh",
        ]:
            _write_executable(
                fixture_root / "scripts" / "ci" / script,
                '#!/usr/bin/env bash\nprintf called > "$CI_TEST_CALLED"\n',
            )

        for script in [
            "verify-native-artifact.sh",
            "native-artifact-common.sh",
            "platform-id.sh",
        ]:
            _write_executable(
                fixture_root / "scripts" / "ci" / script,
                (repo_root / "scripts" / "ci" / script).read_text(encoding="utf-8"),
            )

        for sha in ["invalid", "A" * 40, "a" * 39]:
            res = subprocess.run(
                ["make", target, f"CI_CANDIDATE_SHA={sha}"],
                cwd=fixture_root,
                env=_ci_environment(
                    os.environ.get("PATH", ""),
                    [
                        f"CI_TEST_CALLED={called}",
                        "MORNLEA_CI_UNAME_S=Darwin",
                        "MORNLEA_CI_UNAME_M=arm64",
                    ],
                ),
                capture_output=True,
                text=True,
            )
            assert (
                res.returncode != 0
                or "invalid candidate SHA" in res.stdout + res.stderr
            )
            assert not called.exists(), (
                f"invalid candidate ran dependent work on {target}"
            )

        if target.startswith("ci-native-"):
            continue

        res = subprocess.run(
            ["make", target, f"CI_CANDIDATE_SHA={'a' * 40}"],
            cwd=fixture_root,
            env=_ci_environment(
                os.environ.get("PATH", ""),
                [
                    f"CI_TEST_CALLED={called}",
                    "MORNLEA_CI_UNAME_S=Darwin",
                    "MORNLEA_CI_UNAME_M=arm64",
                ],
            ),
            capture_output=True,
            text=True,
        )
        assert res.returncode != 0, f"missing manifest succeeded on {target}"
        assert not called.exists(), f"unverified consumer ran on {target}"


def test_ci_integration_ordered_commands_and_failures(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify integration scripts execute ordered commands and halt at failure points."""
    test_cases = [
        (
            "server",
            [
                "doctor\tagent",
                "make\tcompanion-agent-check",
                "make\tcompanion-agent-integration",
                "go\ttest\t./packages/server/server\t-run\tTestTCPPlayerAndWorld|TestMemoryTCPParity\t-race\t-count=10",
            ],
        ),
        (
            "client",
            [
                "go\ttest\t./packages/client/cmd/mornlea/benchmark\t-run\t^TestScenarioV7EightSessionServerProbeIsRealAndBounded$\t-count=1",
                "go\ttest\t./packages/client/client\t./packages/server/server\t./packages/client/cmd/mornlea/benchmark\t./packages/tools/perfcheck\t-run\tTest(PerfReportV6|ScenarioV6|PerfcheckV6|PerfcheckV5SameScenario|PerformanceThresholds|InterestObserver|HostStats|BenchmarkServerEpoch|BenchmarkServerMeasuredWindow)\t-count=1",
                "go\ttest\t./packages/contracts/...\t./packages/shared/...\t./packages/server/...\t./packages/client/...\t./packages/tools/...\t-bench=.\t-benchtime=1x\t-run=^$",
                "go\ttest\t./packages/shared/network\t./packages/server/server\t./packages/client/render\t-run\t^$\t-bench\t(RemotePlayerStateCodec|EightPlayerInterest|RemoteAvatarNameTag)\t-benchmem\t-benchtime=100x\t-count=1",
            ],
        ),
    ]

    for name, commands in test_cases:
        for fail_at in range(len(commands) + 1):
            fixture_root = tmp_path / f"int_{name}_{fail_at}"
            fixture_root.mkdir(parents=True, exist_ok=True)
            script_path = fixture_root / "scripts" / "ci" / f"run-integration-{name}.sh"
            _write_executable(
                script_path,
                (repo_root / "scripts" / "ci" / f"run-integration-{name}.sh").read_text(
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
            )
            expected_fail = fail_at > 0
            assert (res.returncode != 0) == expected_fail

            want = commands[:fail_at] if fail_at > 0 else commands
            got = (
                log_file.read_text(encoding="utf-8").strip().splitlines()
                if log_file.exists()
                else []
            )
            assert got == want, f"{name} fail_at={fail_at}: got {got}, want {want}"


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
            )
            assert result.returncode == (42 if fail_at else 0 if expected else 2), (
                result.stderr
            )
            assert (
                log_file.read_text(encoding="utf-8").splitlines()
                == expected[: fail_at or None]
            )


def test_ci_linux_quality_ordered_commands_and_failures(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify run-linux-quality.sh execution flow across failure modes."""
    prefix = "github.com/channing771/mornlea/packages/"
    modes = [
        "pass",
        "doctor-error",
        "inventory-error",
        "empty",
        "compile-error",
        "vet-error",
        "focused-error",
    ]

    for mode in modes:
        fixture_root = tmp_path / f"lq_{mode}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        script = fixture_root / "scripts" / "ci" / "run-linux-quality.sh"
        _write_executable(
            script,
            (repo_root / "scripts" / "ci" / "run-linux-quality.sh").read_text(
                encoding="utf-8"
            ),
        )

        bin_dir, log_file = _ci_command_recorder(fixture_root)
        _write_executable(
            fixture_root / "scripts" / "ci" / "doctor.sh", _ci_recorder_source("doctor")
        )

        inv_src = "#!/usr/bin/env bash\n[[ $# == 1 && $1 == --all ]] || exit 92\n"
        if mode == "inventory-error":
            inv_src += "printf 'partial/package\\n'; exit 42\n"
        elif mode == "empty":
            inv_src += "exit 0\n"
        else:
            inv_src += f"printf '%s\\n' '{prefix}audit' '{prefix}client/cmd/mornlea/app' '{prefix}client/cmd/mornlea/capture' '{prefix}client/cmd/mornlea/devcapture' '{prefix}tools/gfxspike' '{prefix}tools/perfcheck'\n"

        _write_executable(
            fixture_root / "scripts" / "ci" / "package-inventory.sh", inv_src
        )
        fail_at_map = {
            "doctor-error": 1,
            "compile-error": 2,
            "vet-error": 3,
            "focused-error": 4,
        }
        fail_at = fail_at_map.get(mode, 0)

        res = subprocess.run(
            [str(script)],
            cwd=fixture_root,
            env=_ci_environment(
                f"{bin_dir}:{os.environ.get('PATH', '')}",
                [
                    f"CI_TEST_LOG={log_file}",
                    f"CI_TEST_FAIL_AT={fail_at}",
                    f"CI_TEST_ROOT={fixture_root}",
                    "CI_TEST_LINUX=1",
                ],
            ),
            capture_output=True,
            text=True,
        )
        assert (res.returncode != 0) == (mode != "pass")

        want = [
            "doctor\taudit",
            f"go\ttest\t{prefix}audit\t{prefix}tools/perfcheck\t-run\t^$\t-count=1",
            f"go\tvet\t{prefix}audit\t{prefix}tools/perfcheck",
            "go\ttest\t./packages/server/storage/...\t./packages/shared/network/...\t./packages/shared/physics\t-v",
        ]
        if mode in ("inventory-error", "empty"):
            want = want[:1]
        elif fail_at > 0:
            want = want[:fail_at]

        got = log_file.read_text(encoding="utf-8").strip().splitlines()
        assert got == want


def test_ci_audit_entrypoints_reject_missing_ripgrep_before_work(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify audit CI entrypoints verify ripgrep before doing work."""
    for name, script_name, args in [
        ("linux quality", "run-linux-quality.sh", []),
        ("rest race", "run-go-race.sh", ["rest"]),
    ]:
        fixture_root = tmp_path / f"rg_{script_name}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        script = fixture_root / "scripts" / "ci" / script_name
        _write_executable(
            script,
            (repo_root / "scripts" / "ci" / script_name).read_text(encoding="utf-8"),
        )
        _write_executable(
            fixture_root / "scripts" / "ci" / "doctor.sh",
            (repo_root / "scripts" / "ci" / "doctor.sh").read_text(encoding="utf-8"),
        )

        called = fixture_root / "inventory-called"
        _write_executable(
            fixture_root / "scripts" / "ci" / "package-inventory.sh",
            '#!/usr/bin/env bash\nprintf called > "$CI_TEST_CALLED"\n',
        )

        bin_dir = _ci_fixture_bin(
            fixture_root, ["bash", "go", "gofmt", "python3", "uv"]
        )
        dirname_path = shutil.which("dirname")
        assert dirname_path
        (bin_dir / "dirname").symlink_to(dirname_path)

        res = subprocess.run(
            [str(script), *args],
            cwd=fixture_root,
            env=_ci_environment(str(bin_dir), [f"CI_TEST_CALLED={called}"]),
            capture_output=True,
            text=True,
        )
        assert res.returncode != 0
        assert "missing required executable for audit: rg" in res.stdout + res.stderr
        assert "passed" not in res.stdout + res.stderr
        assert not called.exists()


def test_ci_race_server_and_client_do_not_require_ripgrep(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify server and client slices of run-go-race.sh do not require ripgrep."""
    for slice_name in ["server", "client"]:
        fixture_root = tmp_path / f"race_{slice_name}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        script = fixture_root / "scripts" / "ci" / "run-go-race.sh"
        _write_executable(
            script,
            (repo_root / "scripts" / "ci" / "run-go-race.sh").read_text(
                encoding="utf-8"
            ),
        )
        _write_executable(
            fixture_root / "scripts" / "ci" / "package-inventory.sh",
            "#!/usr/bin/env bash\nprintf 'example/package\\n'\n",
        )

        bin_dir = _ci_fixture_bin(fixture_root, ["bash", "go", "gofmt"])
        dirname_path = shutil.which("dirname")
        assert dirname_path
        (bin_dir / "dirname").symlink_to(dirname_path)

        called = fixture_root / "go-test-called"
        _write_executable(
            bin_dir / "go",
            '#!/usr/bin/env bash\nprintf \'%s\\n\' "$@" > "$CI_TEST_CALLED"\n',
        )

        res = subprocess.run(
            [str(script), slice_name],
            cwd=fixture_root,
            env=_ci_environment(str(bin_dir), [f"CI_TEST_CALLED={called}"]),
            capture_output=True,
            text=True,
        )
        assert res.returncode == 0, f"race {slice_name} failed: {res.stderr}"
        got = called.read_text(encoding="utf-8").split()
        assert len(got) >= 3 and got[0] == "test" and got[1] == "example/package"


def test_ci_linux_bundle_restores_target_and_rejects_mutations(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify verify-linux-bundle.sh target preservation and failure diagnostics across modes."""
    modes = [
        "pass",
        "dependency",
        "go-error",
        "needed",
        "origin",
        "readelf-error",
        "abi",
        "mesh",
        "collision",
        "raycast",
        "nm-error",
        "ldd-error",
        "wrong-library",
        "help-success",
        "help-text",
        "loader-error",
        "loader-open",
    ]

    for mode in modes:
        fixture_root = tmp_path / f"bundle_{mode}"
        fixture_root.mkdir(parents=True, exist_ok=True)
        script = fixture_root / "scripts" / "ci" / "verify-linux-bundle.sh"
        _write_executable(
            script,
            (repo_root / "scripts" / "ci" / "verify-linux-bundle.sh").read_text(
                encoding="utf-8"
            ),
        )

        marker = fixture_root / "packages" / "engine" / "target" / "marker"
        marker.parent.mkdir(parents=True, exist_ok=True)
        marker.write_text("preserve native cache", encoding="utf-8")

        bin_dir = fixture_root / "bin_tools"
        bin_dir.mkdir(parents=True, exist_ok=True)

        _write_executable(
            bin_dir / "go",
            """#!/usr/bin/env bash
[[ "$*" == 'list -deps ./packages/server/cmd/mornlea-server' && $GOOS == linux && $GOARCH == amd64 && $CGO_ENABLED == 1 ]] || exit 92
[[ $CI_TEST_MODE != go-error ]] || exit 42
printf 'example/server\n'
[[ $CI_TEST_MODE != dependency ]] || printf 'github.com/channing771/mornlea/packages/client/render\n'
""",
        )
        _write_executable(
            bin_dir / "readelf",
            """#!/usr/bin/env bash
[[ "$*" == '-d bin/mornlea-server' ]] || exit 92
[[ $CI_TEST_MODE != readelf-error ]] || exit 42
[[ $CI_TEST_MODE == needed ]] || printf 'NEEDED libmornlea_engine.so\n'
[[ $CI_TEST_MODE == origin ]] || printf 'RUNPATH $ORIGIN\n'
exit 0
""",
        )
        _write_executable(
            bin_dir / "nm",
            """#!/usr/bin/env bash
[[ "$*" == '-D --defined-only bin/libmornlea_engine.so' ]] || exit 92
[[ $CI_TEST_MODE != nm-error ]] || exit 42
for entry in abi:mornlea_engine_abi_version mesh:mornlea_mesh_section collision:mornlea_collision_resolve raycast:mornlea_raycast_batch; do
  [[ $CI_TEST_MODE == "${entry%%:*}" ]] || printf '0001 T %s\n' "${entry#*:}"
done
exit 0
""",
        )
        _write_executable(
            bin_dir / "ldd",
            """#!/usr/bin/env bash
[[ "$*" == 'bin/mornlea-server' && ! -e packages/engine/target ]] || exit 92
printf called > "$CI_TEST_PROBED"
[[ $CI_TEST_MODE != ldd-error ]] || exit 42
if [[ $CI_TEST_MODE == wrong-library ]]; then printf '/wrong/libmornlea_engine.so\n'; else printf 'libmornlea_engine.so => %s/bin/libmornlea_engine.so (0x1)\n' "$PWD"; fi
""",
        )
        _write_executable(
            fixture_root / "bin" / "mornlea-server",
            """#!/usr/bin/env bash
[[ "$*" == '-h' && ! -e packages/engine/target ]] || exit 92
[[ $CI_TEST_MODE != help-success ]] || exit 0
[[ $CI_TEST_MODE == help-text ]] || printf 'flag: help requested\n'
[[ $CI_TEST_MODE != loader-error ]] || printf 'error while loading shared libraries\n'
[[ $CI_TEST_MODE != loader-open ]] || printf 'cannot open shared object\n'
exit 1
""",
        )
        probed = fixture_root / "probed"
        res = subprocess.run(
            [str(script), "--root", str(fixture_root)],
            cwd=fixture_root,
            env=_ci_environment(
                f"{bin_dir}:{os.environ.get('PATH', '')}",
                [
                    f"CI_TEST_MODE={mode}",
                    f"CI_TEST_PROBED={probed}",
                ],
            ),
            capture_output=True,
            text=True,
        )
        assert (res.returncode != 0) == (mode != "pass")
        assert marker.read_text(encoding="utf-8") == "preserve native cache"

        before_detach = mode in [
            "dependency",
            "go-error",
            "needed",
            "origin",
            "readelf-error",
            "abi",
            "mesh",
            "collision",
            "raycast",
            "nm-error",
        ]
        if before_detach:
            assert not probed.exists()
        else:
            assert probed.exists()


def test_ci_doctor_profiles_and_failures(repo_root: Path, tmp_path: Path) -> None:
    """Verify doctor.sh validation profiles, failure diagnostics, and exit codes."""
    script = repo_root / "scripts" / "ci" / "doctor.sh"
    profiles = {
        "preflight": ["bash", "git", "go", "gofmt", "node", "python3", "rg", "uv"],
        "audit": ["bash", "python3", "uv", "rg"],
        "frontend": ["bash", "corepack", "git", "node"],
        "rust": [
            "bash",
            "cargo",
            "cc",
            "git",
            "go",
            "gofmt",
            "make",
            "python3",
            "rustc",
            "rustup",
            "uv",
        ],
        "go": ["bash", "go", "gofmt"],
        "native-linux": [
            "bash",
            "cargo",
            "cc",
            "go",
            "ldd",
            "make",
            "nm",
            "readelf",
            "rustc",
            "rustup",
            "shasum",
        ],
        "native-macos": [
            "bash",
            "cargo",
            "codesign",
            "go",
            "install_name_tool",
            "make",
            "nm",
            "rustc",
            "rustup",
            "shasum",
        ],
        "agent": ["bash", "go", "python3", "uv"],
        "godot-static": ["bash", "make", "rg"],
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
            "go",
            "install_name_tool",
            "make",
            "nm",
            "patch",
            "perl",
            "pgrep",
            "rg",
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
        )
        assert res.returncode == 0, f"doctor {profile} failed: {res.stderr}"
        assert res.stdout + res.stderr == f"CI dependency profile passed: {profile}\n"

        if profile.startswith("godot-") or profile in ("audit", "rust"):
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
                )
                want = f"missing required executable for {profile}: {missing}\n"
                assert res.returncode != 0 and (res.stdout + res.stderr) == want

    # Reports in lexical order
    bin_dir = _ci_fixture_bin(
        tmp_path / "doc_order", ["bash", "git", "go", "gofmt", "node"]
    )
    res = subprocess.run(
        [str(script), "preflight"],
        cwd=repo_root,
        env=_ci_environment(str(bin_dir)),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert (res.stdout + res.stderr) == (
        "missing required executable for preflight: python3\n"
        "missing required executable for preflight: rg\n"
        "missing required executable for preflight: uv\n"
    )

    # Unknown profile
    res = subprocess.run(
        [str(script), "unknown"],
        cwd=repo_root,
        env=_ci_environment(str(bin_dir)),
        capture_output=True,
        text=True,
    )
    assert res.returncode == 2
    assert "usage: doctor.sh <" in (res.stdout + res.stderr)


def test_ci_package_partitions_reject_mutations(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify check-package-partitions.sh detects invalid or overlapping module package partitions."""
    script = repo_root / "scripts" / "ci" / "check-package-partitions.sh"

    def make_fixture(mutate_fn=None) -> list[str]:
        fix_dir = tmp_path / "part_fix"
        if fix_dir.exists():
            shutil.rmtree(fix_dir)
        fix_dir.mkdir(parents=True)
        files = {
            "all": "example/a\nexample/b\nexample/c\nexample/d\nexample/e\n",
            "client": "example/a\nexample/b\n",
            "server": "example/c\n",
            "rest": "example/d\nexample/e\n",
        }
        if mutate_fn:
            mutate_fn(files)
        for name, text in files.items():
            (fix_dir / name).write_text(text, encoding="utf-8")
        return [
            str(fix_dir / "all"),
            str(fix_dir / "client"),
            str(fix_dir / "server"),
            str(fix_dir / "rest"),
        ]

    # Valid
    paths = make_fixture()
    res = subprocess.run(
        [str(script), *paths], cwd=repo_root, capture_output=True, text=True
    )
    assert res.returncode == 0, f"valid partition failed: {res.stderr}"

    cases = [
        (
            "duplicate package",
            lambda f: f.update({"client": "example/a\nexample/a\n"}),
            "duplicate package in client: example/a",
        ),
        (
            "client server overlap",
            lambda f: f.update({"server": "example/b\nexample/c\n"}),
            "overlapping package: example/b",
        ),
        (
            "missing package",
            lambda f: f.update({"rest": "example/d\n"}),
            "missing package: example/e",
        ),
        (
            "unexpected package",
            lambda f: f.update({"rest": "example/d\nexample/e\nexample/z\n"}),
            "unexpected package: example/z",
        ),
        (
            "unsorted package",
            lambda f: f.update({"client": "example/b\nexample/a\n"}),
            "package list is not lexically sorted in client: example/a",
        ),
        (
            "empty slice",
            lambda f: f.update({"rest": ""}),
            "package list is empty: rest",
        ),
    ]

    for name, mutate, want in cases:
        paths = make_fixture(mutate)
        res = subprocess.run(
            [str(script), *paths], cwd=repo_root, capture_output=True, text=True
        )
        assert res.returncode != 0
        assert want in res.stdout + res.stderr, (
            f"{name}: output {res.stdout} missing {want}"
        )


def test_ci_package_partitions_accept_colon_paths_and_reject_comparison_failure(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify check-package-partitions.sh supports colon paths and handles comm tool failure."""
    script = repo_root / "scripts" / "ci" / "check-package-partitions.sh"
    colon_dir = tmp_path / "colon:package-lists"
    colon_dir.mkdir(parents=True, exist_ok=True)
    files = {
        "all": "example/a\nexample/b\nexample/c\nexample/d\nexample/e\n",
        "client": "example/a\nexample/b\n",
        "server": "example/c\n",
        "rest": "example/d\nexample/e\n",
    }
    colon_paths = []
    for name, text in files.items():
        p = colon_dir / f"{name}:input"
        p.write_text(text, encoding="utf-8")
        colon_paths.append(str(p))

    res = subprocess.run(
        [str(script), *colon_paths], cwd=repo_root, capture_output=True, text=True
    )
    assert res.returncode == 0, f"colon path partition failed: {res.stderr}"

    bin_dir = tmp_path / "fail_comm_bin"
    _write_executable(bin_dir / "comm", "#!/usr/bin/env bash\nexit 42\n")
    res = subprocess.run(
        [str(script), *colon_paths],
        cwd=repo_root,
        env=_ci_environment(f"{bin_dir}:{os.environ.get('PATH', '')}"),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "package partition comparison failed" in res.stdout + res.stderr


def test_ci_package_inventory_rejects_unexpected_workspace_path_and_load_errors(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify package-inventory.sh fails on unexpected module directories or loading errors."""
    script = repo_root / "scripts" / "ci" / "package-inventory.sh"
    real_go = shutil.which("go")
    assert real_go

    # Space path
    bin_space = tmp_path / "bin_space"
    fake_go_space = f"""#!/usr/bin/env bash
if [[ "${{1:-}}" == work && "${{2:-}}" == edit ]]; then
\tprintf '%s\\n' '{{' '  "Use": [' '    {{' '      "DiskPath": "./packages/client"' '    }},' '    {{' '      "DiskPath": "./packages/contracts"' '    }},' '    {{' '      "DiskPath": "./packages/server"' '    }},' '    {{' '      "DiskPath": "./packages/shared"' '    }},' '    {{' '      "DiskPath": "./packages/tools"' '    }},' '    {{' '      "DiskPath": "./packages/extra path"' '    }}' '  ]' '}}'
\texit 0
fi
exec "{real_go}" "$@"
"""
    _write_executable(bin_space / "go", fake_go_space)
    res = subprocess.run(
        [str(script), "--slice", "server"],
        cwd=repo_root,
        env=_ci_environment(f"{bin_space}:{os.environ.get('PATH', '')}"),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "unexpected go.work module directories" in res.stdout + res.stderr

    # Loading error
    bin_err = tmp_path / "bin_err"
    fake_go_err = f"""#!/usr/bin/env bash
if [[ "${{1:-}}" == list ]]; then
\tif [[ "$*" == *'.Error'* ]]; then printf 'example/bad|error\\n'; else printf 'example/bad\\n'; fi
\texit 0
fi
exec "{real_go}" "$@"
"""
    _write_executable(bin_err / "go", fake_go_err)
    res = subprocess.run(
        [str(script), "--slice", "server"],
        cwd=repo_root,
        env=_ci_environment(f"{bin_err}:{os.environ.get('PATH', '')}"),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert "package loading error" in res.stdout + res.stderr


def test_ci_repository_package_inventory(repo_root: Path) -> None:
    """Verify package-inventory.sh --check succeeds and inventory slices are sorted and correct."""
    script = repo_root / "scripts" / "ci" / "package-inventory.sh"
    res = subprocess.run(
        [str(script), "--check"], cwd=repo_root, capture_output=True, text=True
    )
    assert res.returncode == 0, f"package inventory check failed: {res.stderr}"

    def get_slice(name: str) -> str:
        r = subprocess.run(
            [str(script), "--slice", name],
            cwd=repo_root,
            capture_output=True,
            text=True,
        )
        assert r.returncode == 0
        return r.stdout

    client = get_slice("client")
    rest = get_slice("rest")
    server = get_slice("server")

    gfxspike = "github.com/channing771/mornlea/packages/tools/gfxspike"
    assert client.count(gfxspike) == 1
    assert gfxspike not in rest

    native_abi = "github.com/channing771/mornlea/packages/shared/nativeabi"
    assert rest.count(native_abi) == 1

    inv_source = script.read_text(encoding="utf-8")
    for req in ["CGO_ENABLED=1", "list_module linux amd64", "list_module darwin arm64"]:
        assert req in inv_source

    for s_name, contents in [("client", client), ("server", server), ("rest", rest)]:
        lines = contents.split()
        assert len(lines) > 0, f"{s_name} is empty"
        assert lines == sorted(lines), f"{s_name} not sorted"


def test_ci_package_inventory_queries_every_module_on_both_platforms(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify matrix inventory queries each module across linux/amd64 and darwin/arm64."""
    script = repo_root / "scripts" / "ci" / "package-inventory.sh"
    real_go = shutil.which("go")
    assert real_go

    bin_dir = tmp_path / "bin_query"
    query_log = tmp_path / "queries"
    fake_go = f"""#!/usr/bin/env bash
if [[ "${{1:-}}" == list ]]; then
\tprintf '%s/%s %s\\n' "$GOOS" "$GOARCH" "$PWD" >> "$MORNLEA_CI_QUERY_LOG"
\tprintf 'example/%s/%s|\\n' "$GOOS" "$GOARCH"
\texit 0
fi
exec "{real_go}" "$@"
"""
    _write_executable(bin_dir / "go", fake_go)

    res = subprocess.run(
        [str(script), "--all"],
        cwd=repo_root,
        env=_ci_environment(
            f"{bin_dir}:{os.environ.get('PATH', '')}",
            [f"MORNLEA_CI_QUERY_LOG={query_log}"],
        ),
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"matrix inventory failed: {res.stderr}"

    lines = [
        l.replace(f"{repo_root}/", "")
        for l in query_log.read_text(encoding="utf-8").strip().splitlines()
    ]
    lines.sort()

    want = []
    for platform in ["linux/amd64", "darwin/arm64"]:
        for module in [
            "packages/client",
            "packages/contracts",
            "packages/server",
            "packages/shared",
            "packages/tools",
        ]:
            want.append(f"{platform} {module}")
    want.sort()

    assert lines == want


def test_ci_race_entrypoint_arguments(repo_root: Path, tmp_path: Path) -> None:
    """Verify run-go-race.sh passes arguments and skip filters properly."""
    script = repo_root / "scripts" / "ci" / "run-go-race.sh"
    real_go = shutil.which("go")
    assert real_go

    bin_dir = tmp_path / "bin_race"
    argv_log = tmp_path / "argv"
    fake_go = f"""#!/usr/bin/env bash
if [[ "${{1:-}}" == test ]]; then
\tprintf '%s\\n' "$@" > "$MORNLEA_CI_GO_ARGV"
\texit 0
fi
exec "{real_go}" "$@"
"""
    _write_executable(bin_dir / "go", fake_go)

    cases = [
        (
            "client skips bounded server probe",
            "client",
            "github.com/channing771/mornlea/packages/tools/gfxspike",
            [
                "-race",
                "-p=1",
                "-skip",
                "^TestScenarioV7EightSessionServerProbeIsRealAndBounded$",
            ],
        ),
        (
            "server has no client skip",
            "server",
            "github.com/channing771/mornlea/packages/server/server",
            ["-race", "-p=1"],
        ),
        (
            "rest has no client skip",
            "rest",
            "github.com/channing771/mornlea/packages/shared/nativeabi",
            ["-race", "-p=1"],
        ),
    ]

    for name, slice_name, want_pkg, want_tail in cases:
        if argv_log.exists():
            argv_log.unlink()
        res = subprocess.run(
            [str(script), slice_name],
            cwd=repo_root,
            env=_ci_environment(
                f"{bin_dir}:{os.environ.get('PATH', '')}",
                [f"MORNLEA_CI_GO_ARGV={argv_log}"],
            ),
            capture_output=True,
            text=True,
        )
        assert res.returncode == 0, f"race {slice_name} failed: {res.stderr}"
        got = argv_log.read_text(encoding="utf-8").split()
        assert len(got) >= len(want_tail) + 2
        assert got[0] == "test"
        assert want_pkg in got
        assert got[len(got) - len(want_tail) :] == want_tail

    # Rejects unknown or empty
    for invalid in ["unknown", ""]:
        if argv_log.exists():
            argv_log.unlink()
        res = subprocess.run(
            [str(script), invalid],
            cwd=repo_root,
            env=_ci_environment(
                f"{bin_dir}:{os.environ.get('PATH', '')}",
                [f"MORNLEA_CI_GO_ARGV={argv_log}"],
            ),
            capture_output=True,
            text=True,
        )
        assert res.returncode != 0
        assert not argv_log.exists()


def test_ci_race_entrypoint_rejects_empty_inventory_before_go_test(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify run-go-race.sh stops if package inventory produces no packages."""
    fixture_root = tmp_path / "race_empty"
    fixture_root.mkdir(parents=True, exist_ok=True)
    script = fixture_root / "scripts" / "ci" / "run-go-race.sh"
    _write_executable(
        script,
        (repo_root / "scripts" / "ci" / "run-go-race.sh").read_text(encoding="utf-8"),
    )

    bin_dir = _ci_fixture_bin(fixture_root, ["bash"])
    dirname_path = shutil.which("dirname")
    assert dirname_path
    (bin_dir / "dirname").symlink_to(dirname_path)

    argv_log = fixture_root / "argv"
    inv_called = fixture_root / "inventory-called"
    _write_executable(
        fixture_root / "scripts" / "ci" / "package-inventory.sh",
        '#!/usr/bin/env bash\nprintf called > "$MORNLEA_CI_INVENTORY_CALLED"\n',
    )

    bash_env = fixture_root / "mapfile.sh"
    mapfile_called = fixture_root / "mapfile-called"
    bash_env.write_text(
        'mapfile() { printf called > "$MORNLEA_CI_MAPFILE_CALLED"; eval "$2=(\'\')"; }\n',
        encoding="utf-8",
    )
    _write_executable(
        bin_dir / "go",
        '#!/usr/bin/env bash\nprintf \'%s\\n\' "$@" > "$MORNLEA_CI_GO_ARGV"\n',
    )

    res = subprocess.run(
        [str(script), "server"],
        cwd=fixture_root,
        env=_ci_environment(
            str(bin_dir),
            [
                f"BASH_ENV={bash_env}",
                f"MORNLEA_CI_GO_ARGV={argv_log}",
                f"MORNLEA_CI_INVENTORY_CALLED={inv_called}",
                f"MORNLEA_CI_MAPFILE_CALLED={mapfile_called}",
            ],
        ),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert inv_called.read_text(encoding="utf-8") == "called"
    assert not mapfile_called.exists()
    assert not argv_log.exists()


def test_ci_race_entrypoint_fallback_reader(repo_root: Path, tmp_path: Path) -> None:
    """Verify run-go-race.sh fallback reader works when mapfile is unavailable."""
    fixture_root = tmp_path / "race_fallback"
    fixture_root.mkdir(parents=True, exist_ok=True)
    script = fixture_root / "scripts" / "ci" / "run-go-race.sh"
    _write_executable(
        script,
        (repo_root / "scripts" / "ci" / "run-go-race.sh").read_text(encoding="utf-8"),
    )
    _write_executable(
        fixture_root / "scripts" / "ci" / "package-inventory.sh",
        "#!/usr/bin/env bash\nprintf 'example/server\\n'\n",
    )

    bin_dir = _ci_fixture_bin(fixture_root, ["bash"])
    dirname_path = shutil.which("dirname")
    assert dirname_path
    (bin_dir / "dirname").symlink_to(dirname_path)

    argv_log = fixture_root / "argv"
    forced_fallback = fixture_root / "forced-fallback"
    primary_reader = fixture_root / "primary-reader"
    bash_env = fixture_root / "fallback.sh"
    bash_env.write_text(
        """type() { if [[ "$1" == mapfile ]]; then printf forced > "$MORNLEA_CI_FORCED_FALLBACK"; return 1; fi; builtin type "$@"; }
mapfile() { printf called > "$MORNLEA_CI_PRIMARY_READER"; }
""",
        encoding="utf-8",
    )
    _write_executable(
        bin_dir / "go",
        '#!/usr/bin/env bash\nprintf \'%s\\n\' "$@" > "$MORNLEA_CI_GO_ARGV"\n',
    )

    res = subprocess.run(
        [str(script), "server"],
        cwd=fixture_root,
        env=_ci_environment(
            str(bin_dir),
            [
                f"BASH_ENV={bash_env}",
                f"MORNLEA_CI_FORCED_FALLBACK={forced_fallback}",
                f"MORNLEA_CI_GO_ARGV={argv_log}",
                f"MORNLEA_CI_PRIMARY_READER={primary_reader}",
            ],
        ),
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, f"fallback reader failed: {res.stderr}"
    assert forced_fallback.read_text(encoding="utf-8") == "forced"
    assert not primary_reader.exists()
    assert argv_log.read_text(encoding="utf-8").split() == [
        "test",
        "example/server",
        "-race",
        "-p=1",
    ]


def test_ci_preflight_recipe_order_and_boundary(repo_root: Path) -> None:
    """Verify ci-preflight recipe command order and boundary exclusions."""
    makefile = (repo_root / "Makefile").read_text(encoding="utf-8")
    recipe = _make_target_recipe(makefile, "ci-preflight")

    ordered = [
        "scripts/ci/doctor.sh preflight",
        "gofmt -l",
        "node --test scripts/agent-hooks/guard.test.mjs",
        "$(MAKE) comment-language-check",
        "scripts/ci/package-inventory.sh --check",
        'uv run pytest packages/audit -m "not native"',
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
        "package-native-artifact",
        "verify-native-artifact",
        "scripts/godot",
        "godot-",
    ]:
        assert forbidden not in recipe, f"ci-preflight must not invoke {forbidden!r}"


def test_ci_preflight_stops_before_next_command_when_gofmt_fails(
    repo_root: Path, tmp_path: Path
) -> None:
    """Verify ci-preflight halts immediately if gofmt discovers unformatted files."""
    bin_dir = _ci_fixture_bin(
        tmp_path, ["bash", "git", "go", "gofmt", "node", "python3", "rg", "uv"]
    )
    format_marker = tmp_path / "gofmt-ran"
    next_cmd_marker = tmp_path / "next-command-ran"

    _write_executable(
        bin_dir / "git", "#!/usr/bin/env bash\nprintf 'name with spaces.go\\000'\n"
    )
    (bin_dir / "xargs").symlink_to(shutil.which("xargs"))
    _write_executable(
        bin_dir / "gofmt",
        '#!/usr/bin/env bash\nprintf x > "$MORNLEA_CI_FORMAT"\nexit 42\n',
    )
    _write_executable(
        bin_dir / "node", '#!/usr/bin/env bash\nprintf x > "$MORNLEA_CI_NEXT"\n'
    )

    make_bin = shutil.which("make") or "make"
    res = subprocess.run(
        [make_bin, "-f", "Makefile", "ci-preflight"],
        cwd=repo_root,
        env=_ci_environment(
            str(bin_dir),
            [
                f"MORNLEA_CI_FORMAT={format_marker}",
                f"MORNLEA_CI_NEXT={next_cmd_marker}",
            ],
        ),
        capture_output=True,
        text=True,
    )
    assert res.returncode != 0
    assert format_marker.exists(), res.stderr
    assert not next_cmd_marker.exists(), (
        "preflight ran next command after gofmt failure"
    )
