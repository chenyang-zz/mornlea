"""Exercise tools/check_source.py with real Git index blobs and commits."""

from __future__ import annotations

import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TOOLS_DIR = REPO_ROOT / "tools"


class RepoFixture:
    def __init__(self, root: Path) -> None:
        self.root = root

    def run(
        self, *args: str | Path, check: bool = True, env: dict[str, str] | None = None
    ):
        return subprocess.run(
            [str(a) for a in args],
            cwd=self.root,
            env=env,
            capture_output=True,
            text=True,
            check=check,
        )

    def git(self, *args: str, check: bool = True):
        return self.run("git", *args, check=check)

    def stage(self, name: str, data: bytes = b"code\n") -> Path:
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        self.git("add", "--", name)
        return path

    def check(self, *extra: str):
        return self.run(sys.executable, "tools/check_source.py", *extra, check=False)


class CheckSourceTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        root = Path(self._tmp.name)
        self.repo = RepoFixture(root)
        self.repo.git("init", "-q", "--template=")
        self.repo.git("config", "user.name", "Local Test")
        self.repo.git("config", "user.email", "test@example.invalid")
        self.repo.git("config", "commit.gpgsign", "false")
        self.repo.git("config", "core.autocrlf", "false")
        (root / "tools").mkdir()
        (root / ".githooks").mkdir()
        shutil.copy(TOOLS_DIR / "check_source.py", root / "tools/check_source.py")
        shutil.copy(REPO_ROOT / ".githooks/pre-commit", root / ".githooks/pre-commit")
        self.repo.git("add", "tools/check_source.py", ".githooks/pre-commit")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_reads_index_preserves_worktree_and_counts_crlf_and_eof(self) -> None:
        source = "crates/server/src/rules/water flow.rs"
        path = self.repo.stage(source, b"// code\n" * 500 + b"last line")
        path.write_bytes(b"short\n")
        failed = self.repo.check()
        self.assertEqual(failed.returncode, 1)
        self.assertIn(f"{source}: 501 physical lines (limit 500)", failed.stderr)
        self.assertEqual(path.read_bytes(), b"short\n")

        self.repo.stage(source, b"\r\n" * 500)
        self.assertEqual(self.repo.check().returncode, 0)
        self.repo.stage(source, b"\r\n" * 500 + b"last")
        self.assertIn("501 physical lines", self.repo.check().stderr)

    def test_base_mode_and_legacy_exemptions_do_not_follow_renames(self) -> None:
        old = "crates/server/src/sim/sim_legacy.rs"
        data = b"// legacy\n" * 620
        self.repo.stage(old, data)
        self.repo.git("commit", "-qm", "test: seed legacy source")

        self.repo.stage(old, b"// edited\n" + data)
        self.assertEqual(self.repo.check().returncode, 0)
        self.repo.git("commit", "-qm", "test: edit grandfathered file")

        self.repo.stage("crates/server/src/sim/copy.rs", data)
        self.repo.git("mv", old, "crates/server/src/sim/sim_new.rs")
        result = self.repo.check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("copy.rs: 620 physical lines", result.stderr)
        self.assertIn("sim_new.rs: 621 physical lines", result.stderr)
        self.assertIn("use crates/server/src/sim/new.rs", result.stderr)
        self.assertNotIn(old, result.stderr)

        self.repo.git("commit", "-qm", "test: commit oversized file")
        base_res = self.repo.check("--base", "HEAD^")
        self.assertEqual(base_res.returncode, 1)
        self.assertIn("620 physical lines", base_res.stderr)

    def test_reducing_legacy_source_restores_limit(self) -> None:
        path = "crates/world/src/terrain.rs"
        self.repo.stage(path, b"// old\n" * 600)
        self.repo.git("commit", "-qm", "test: seed long module")
        self.repo.stage(path, b"// short\n" * 500)
        self.repo.git("commit", "-qm", "test: shrink module")
        self.repo.stage(path, b"// grow\n" * 501)
        self.assertIn("501 physical lines", self.repo.check().stderr)

    def test_module_placement_uses_staged_dirs_and_longest_prefix(self) -> None:
        root = "godot/features"
        self.repo.stage(f"{root}/full/anchor.gd")
        self.repo.stage(f"{root}/full_weather/anchor.gd")
        self.repo.stage(f"{root}/full_weather_snow.gd")
        self.repo.stage(f"{root}/full_weather/test_full_weather_snow.py")
        self.repo.stage("crates/server/src/net_frame_test.rs", b"// test\n" * 800)
        self.repo.stage("crates/server/src/net/codec.rs")
        result = self.repo.check()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"use {root}/full_weather/snow.gd", result.stderr)
        self.assertIn(f"use {root}/full_weather/test_snow.py", result.stderr)
        self.assertIn("use crates/server/src/net/frame_test.rs", result.stderr)
        self.assertNotIn("physical lines", result.stderr)

    def test_only_staged_directories_trigger_a_move(self) -> None:
        root = "agent/app/src"
        self.repo.stage(f"{root}/remote_transport.py")
        (self.repo.root / root / "remote").mkdir()
        self.assertEqual(self.repo.check().returncode, 0)
        other = self.repo.stage(f"{root}/remote/codec.py")
        other.unlink()
        self.assertIn(f"use {root}/remote/transport.py", self.repo.check().stderr)
        self.repo.git("rm", "--cached", f"{root}/remote/codec.py")
        self.assertEqual(self.repo.check().returncode, 0)
        other.touch()
        self.repo.git("add", "--intent-to-add", str(other))
        self.assertEqual(self.repo.check().returncode, 0)

    def test_all_flag_checks_tracked_production_sources_and_skips_nonproduction(
        self,
    ) -> None:
        oversized = b"// line\n" * 501
        for skipped in (
            "agent/tests/test_gateway.py",
            "crates/world/src/model_tests.rs",
            "crates/domain/testdata/input.rs",
            "godot/assets/generated/data.gd",
            "docs/example.rs",
        ):
            self.repo.stage(skipped, oversized)
        self.repo.stage("crates/world/src/empty.rs", b"")
        self.repo.stage("crates/engine/src/raw.h", b"\0" + oversized)
        self.repo.stage("crates/world/src/ok.rs", b"// line\n" * 499 + b"// last")
        self.repo.git("commit", "-qm", "test: seed clean tracked tree")
        self.assertEqual(self.repo.check("--all").returncode, 0)

        self.repo.stage("godot/features/terrain/display.gd", oversized)
        self.repo.stage("agent/app/src/service.py", oversized)
        failed = self.repo.check("--all")
        self.assertEqual(failed.returncode, 1)
        self.assertIn(
            "godot/features/terrain/display.gd: 501 physical lines", failed.stderr
        )
        self.assertIn("agent/app/src/service.py: 501 physical lines", failed.stderr)

    def test_check_changed_selects_source_tests_when_checker_changes(self) -> None:
        self.repo.git("commit", "-qm", "test: seed checker")
        self.repo.stage("tools/check_source.py", b"# updated\n")
        env = dict(os.environ)
        env.pop("MORNLEA_VALIDATION_BASE", None)
        preview = self.repo.run(
            sys.executable, TOOLS_DIR / "check_changed.py", "--dry-run", env=env
        )
        tokens = shlex.split(preview.stdout)
        self.assertIn("tools/tests/test_source.py", tokens)
        self.assertIn("tools/check_source.py", tokens)


if __name__ == "__main__":
    unittest.main()
