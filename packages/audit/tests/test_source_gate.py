"""Exercise the source gates with real index blobs and disposable commits."""

import importlib.util
import shlex
import shutil
import subprocess
import sys
from pathlib import Path, PurePosixPath

import pytest


class Repository:
    def __init__(self, root: Path):
        self.root = root

    def run(self, *args, check=True):
        return subprocess.run(
            args, cwd=self.root, capture_output=True, text=True, check=check
        )

    def git(self, *args, check=True):
        return self.run("git", *args, check=check)

    def stage(self, name: str, data: bytes = b"code\n") -> Path:
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        self.git("add", "--", name)
        return path

    def check(self):
        return self.run(sys.executable, "scripts/ci/check-source.py", check=False)


@pytest.fixture
def staged(repo_root: Path, tmp_path: Path):
    repo = Repository(tmp_path)
    repo.git("init", "-q", "--template=")
    repo.git("config", "user.name", "Local Test")
    repo.git("config", "user.email", "test@example.invalid")
    repo.git("config", "commit.gpgsign", "false")
    repo.git("config", "core.autocrlf", "false")
    ci = tmp_path / "scripts/ci"
    ci.mkdir(parents=True)
    for name in ("pre-commit", "check-source.py"):
        shutil.copy(repo_root / "scripts/ci" / name, ci)
    repo.git("add", "scripts/ci")
    repo.stage("Makefile", b"check-changed:\n\t@echo related-checks-ran\n")
    return repo


def test_source_checker_reads_index_and_preserves_worktree(staged):
    source = "packages/engine/crates/server/src/rules/water flow.rs"
    path = staged.stage(source, b"// code\n" * 500 + b"last line")
    path.write_bytes(b"short\n")
    failed = staged.check()
    assert failed.returncode != 0
    assert f"{source}: 501 physical lines (limit 500)" in failed.stderr
    assert "related-checks-ran" not in failed.stderr
    assert path.read_bytes() == b"short\n"

    staged.stage(source, b"// code\n" * 500)
    path.write_bytes(b"unstaged\n" * 501)
    assert staged.check().returncode == 0
    staged.git("commit", "-qm", "test: accept exactly five hundred lines")
    assert staged.git("show", "HEAD:" + source).stdout == "// code\n" * 500
    assert path.read_bytes() == b"unstaged\n" * 501
    staged.git("add", source)
    assert staged.check().returncode != 0


def test_crlf_blank_lines_and_unterminated_last_line(staged):
    source = "packages/engine/crates/model/src/cell.rs"
    staged.stage(source, b"\r\n" * 500)
    assert staged.check().returncode == 0
    staged.stage(source, b"\r\n" * 500 + b"last")
    assert "501 physical lines" in staged.check().stderr


def test_partial_commit_checks_only_selected_files(staged):
    staged.git("commit", "-qm", "test: install hook")
    staged.git("config", "core.hooksPath", "scripts/ci")
    large = "packages/server/large.go"
    small = "packages/server/small.go"
    staged.stage(large, b"line\n" * 501)
    staged.stage(small)
    staged.git("commit", "--only", "-qm", "test: commit small file", "--", small)
    assert staged.git("diff", "--cached", "--name-only").stdout.strip() == large
    assert f"{large}: 501 physical lines" in staged.check().stderr


def test_commit_leaves_source_checks_to_the_explicit_command(staged):
    staged.git("commit", "-qm", "test: seed checker")
    staged.git("config", "core.hooksPath", "scripts/ci")
    path = staged.stage("packages/shared/world/cell.go", b"code\n" * 501)
    path.write_bytes(b"unstaged\n")
    assert "501 physical lines (limit 500)" in staged.check().stderr
    staged.git("commit", "-qm", "test: commit without running source checks")
    assert path.read_bytes() == b"unstaged\n"
    result = staged.run(
        sys.executable, "scripts/ci/check-source.py", "--base", "HEAD^", check=False
    )
    assert result.returncode == 1
    assert "501 physical lines (limit 500)" in result.stderr


def test_legacy_exemptions_do_not_follow_copies_or_renames(staged):
    old = "packages/server/sim/sim_legacy.go"
    data = b"legacy\n" * 620
    staged.stage(old, data)
    staged.git("commit", "-qm", "test: seed existing source")
    staged.git("config", "core.hooksPath", "scripts/ci")
    staged.stage(old, b"updated\n" + data)
    staged.git("commit", "-qm", "test: edit grandfathered code")
    staged.stage("packages/server/sim/copy.go", data)
    staged.git("mv", old, "packages/server/sim/sim_new.go")
    result = staged.check()
    assert result.returncode == 1
    assert "copy.go: 620 physical lines" in result.stderr
    assert "sim_new.go: 621 physical lines" in result.stderr
    assert "use packages/server/sim/new.go" in result.stderr
    assert old not in result.stderr


def test_reducing_legacy_source_restores_the_limit(staged):
    path = "packages/shared/core/world.go"
    staged.stage(path, b"old\n" * 600)
    staged.git("commit", "-qm", "test: seed long module")
    staged.git("config", "core.hooksPath", "scripts/ci")
    staged.stage(path, b"shorter\n" * 500)
    staged.git("commit", "-qm", "test: shrink module")
    staged.stage(path, b"regression\n" * 501)
    assert "501 physical lines" in staged.check().stderr


def test_module_paths_use_staged_directories_and_keep_test_markers(staged):
    root = "packages/engine/crates/server"
    staged.stage(f"{root}/src/network.rs")
    staged.stage(f"{root}/src/network_peer.rs")
    nested = f"{root}/src/network/codec/packet.rs"
    staged.stage(nested)
    staged.git("commit", "-qm", "test: seed existing module")
    staged.stage(f"{root}/src/network/codec_frame.rs")
    staged.stage(f"{root}/src/network/network_send.rs")
    staged.stage(f"{root}/tests/server/server_load.rs", b"test\n" * 800)
    staged.stage("packages/server/fluid/fluid_edge_test.go")
    staged.stage("packages/agent/tests/tools/test_tools_call.py")
    result = staged.check()
    assert result.returncode != 0
    for target in (
        "src/network/codec/frame.rs",
        "src/network/send.rs",
        "tests/server/load.rs",
    ):
        assert f"use {root}/{target}" in result.stderr
    assert "use packages/server/fluid/edge_test.go" in result.stderr
    assert "use packages/agent/tests/tools/test_call.py" in result.stderr
    assert "physical lines" not in result.stderr
    assert "network_peer.rs" not in result.stderr
    staged.git(
        "mv", f"{root}/src/network/codec_frame.rs", f"{root}/src/network/codec/frame.rs"
    )
    staged.git(
        "mv", f"{root}/src/network/network_send.rs", f"{root}/src/network/send.rs"
    )
    staged.git(
        "mv", f"{root}/tests/server/server_load.rs", f"{root}/tests/server/load.rs"
    )
    staged.git(
        "mv",
        "packages/server/fluid/fluid_edge_test.go",
        "packages/server/fluid/edge_test.go",
    )
    staged.git(
        "mv",
        "packages/agent/tests/tools/test_tools_call.py",
        "packages/agent/tests/tools/test_call.py",
    )
    assert staged.check().returncode == 0
    staged.git("commit", "-qm", "test: use suggested placement")


def test_only_directories_in_the_commit_can_trigger_a_move(staged):
    root = "packages/agent/app/src"
    staged.stage(f"{root}/remote_transport.py")
    (staged.root / root / "remote").mkdir()
    assert staged.check().returncode == 0
    other = staged.stage(f"{root}/remote/codec.py")
    other.unlink()
    assert f"use {root}/remote/transport.py" in staged.check().stderr
    staged.git("rm", "--cached", f"{root}/remote/codec.py")
    assert staged.check().returncode == 0
    other.touch()
    staged.git("add", "--intent-to-add", str(other))
    assert staged.check().returncode == 0


def test_module_paths_prefer_the_longest_matching_compound_prefix(staged):
    root = "apps/mornlea-godot/features"
    staged.stage(f"{root}/full/anchor.py")
    staged.stage(f"{root}/full_weather/anchor.py")
    staged.stage(f"{root}/full_weather_snow.py")
    staged.stage(f"{root}/full_weather/test_full_weather_snow.py")
    staged.stage(f"{root}/full_weather_snow.spec.tsx")
    result = staged.check()
    assert result.returncode == 1
    for name in ("snow.py", "test_snow.py", "snow.spec.tsx"):
        assert f"use {root}/full_weather/{name}" in result.stderr


def test_source_scope_reports_all_violations_and_skips_nonproduction_lines(staged):
    oversized = b"line\n" * 501
    for name in (
        "packages/server/sim/advance_test.go",
        "packages/agent/tests/test_gateway.py",
        "packages/engine/crates/world/src/model_tests.rs",
        "packages/tools/web/src/app.spec.tsx",
        "packages/shared/testdata/input.go",
        "packages/agent/docs/guide.py",
        "packages/client/vendor/image.c",
        "apps/mornlea-godot/assets/generated/data.gd",
        "scripts/helper.py",
        "docs/example.rs",
    ):
        staged.stage(name, oversized)
    staged.stage("packages/server/sim/empty.go", b"")
    staged.stage("packages/client/render/raw.h", b"\0" + oversized)
    staged.stage("packages/engine/crates/world/src/ok.rs", b"line\n" * 499 + b"last")
    assert staged.check().returncode == 0
    sources = [
        "apps/mornlea-godot/features/terrain/display.gd",
        "packages/agent/app/src/service.py",
        "packages/shared/world/terrain.go",
        "packages/tools/web/src/view.tsx",
        "packages/engine/crates/godot/src/world.wgsl",
    ]
    for name in sources:
        staged.stage(name, oversized)
    result = staged.check()
    assert result.returncode == 1
    assert all(f"{name}: 501 physical lines" in result.stderr for name in sources)


def test_checker_selects_its_own_tests(repo_root, staged, monkeypatch):
    monkeypatch.delenv("MORNLEA_VALIDATION_BASE", raising=False)
    staged.git("commit", "-qm", "test: seed checker")
    staged.stage("scripts/ci/check-source.py")
    preview = staged.run(
        sys.executable, repo_root / "scripts/ci/check-changed.py", "--dry-run"
    )
    assert [arg for arg in shlex.split(preview.stdout) if arg.endswith(".py")] == [
        "packages/audit/tests/test_source_gate.py"
    ]


def test_active_repository_satisfies_source_length_and_layout_limits(
    repo_root: Path,
):
    spec = importlib.util.spec_from_file_location(
        "mornlea_check_source", repo_root / "scripts/ci/check-source.py"
    )
    assert spec is not None and spec.loader is not None
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)

    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", *checker.ROOTS],
        cwd=repo_root,
    )
    paths = [
        PurePosixPath(entry.decode("utf-8")) for entry in tracked.split(b"\0") if entry
    ]
    directories = {parent for path in paths for parent in path.parents}

    layout_errors: list[str] = []
    length_errors: list[str] = []
    for rel in paths:
        if rel.suffix[1:].lower() not in checker.CODE:
            continue
        if checker.EXCLUDED.intersection(part.lower() for part in rel.parts[:-1]):
            continue
        disk = repo_root / Path(*rel.parts)
        if not disk.is_file():
            continue
        stem, marker, is_test = checker.module_name(rel)
        target = checker.layout_target(rel, stem, marker, directories)
        if target is not None:
            layout_errors.append(f"{rel}: module layout, use {target}")
        if is_test:
            continue
        data = disk.read_bytes()
        lines = (
            0
            if b"\0" in data or not data
            else data.count(b"\n") + int(not data.endswith(b"\n"))
        )
        if lines > checker.LIMIT:
            length_errors.append(
                f"{rel}: {lines} physical lines (limit {checker.LIMIT})"
            )

    assert layout_errors == []
    assert length_errors == []
