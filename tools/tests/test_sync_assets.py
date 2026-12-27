"""Tests for deterministic Godot asset synchronization via tools/godot/sync-assets.sh."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]


def _run(
    cmd: list[str], *, env: dict[str, str] | None = None
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        cmd, cwd=REPO_ROOT, env=env, capture_output=True, text=True, check=False
    )


class SyncAssetsTests(unittest.TestCase):
    def test_godot_asset_sync_is_deterministic_and_rejects_manual_files(self) -> None:
        script = REPO_ROOT / "tools/godot/sync-assets.sh"
        sync_py = REPO_ROOT / "tools/godot/sync_assets.py"
        self.assertTrue(os.access(script, os.X_OK))

        res = _run([str(script), "--check"])
        self.assertEqual(res.returncode, 0, f"sync-assets --check failed: {res.stderr}")

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            first = tmp_path / "gen1/generated"
            second = tmp_path / "gen2/generated"
            for dest in (first, second):
                env = dict(os.environ, MORNLEA_GODOT_GENERATED_ROOT=str(dest))
                res = _run([str(script)], env=env)
                self.assertEqual(res.returncode, 0, res.stderr)

            first_files = {
                p.relative_to(first): p.read_bytes()
                for p in first.rglob("*")
                if p.is_file()
            }
            second_files = {
                p.relative_to(second): p.read_bytes()
                for p in second.rglob("*")
                if p.is_file()
            }
            self.assertEqual(first_files, second_files)

            env = dict(os.environ, MORNLEA_GODOT_GENERATED_ROOT=str(first))
            manual = first / "hand-authored-source.txt"
            manual.write_text("forbidden\n", encoding="utf-8")
            res = _run([str(script), "--check"], env=env)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("unexpected generated asset", res.stdout + res.stderr)
            manual.unlink()

            atlas = first / "atlas.rgba8"
            mutated = bytearray(atlas.read_bytes())
            mutated[0] ^= 0xFF
            atlas.write_bytes(bytes(mutated))
            res = _run([str(script), "--check"], env=env)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("generated asset content differs", res.stdout + res.stderr)

            atlas.unlink()
            atlas.symlink_to(second / "atlas.rgba8")
            res = _run([str(script), "--check"], env=env)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("symlink is forbidden", res.stdout + res.stderr)

            atlas.unlink()
            res = _run([str(script), "--check"], env=env)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("missing generated asset", res.stdout + res.stderr)

            stale_atlas = second / "atlas.rgba8"
            stale = bytearray(stale_atlas.read_bytes())
            stale[0] ^= 0xFF
            stale_atlas.write_bytes(bytes(stale))
            res = _run(
                [
                    sys.executable,
                    str(sync_py),
                    "--source",
                    str(second),
                    "--output",
                    str(second),
                    "--refresh-manifest",
                ]
            )
            self.assertEqual(res.returncode, 0, res.stderr)

            env["MORNLEA_GODOT_GENERATED_ROOT"] = str(second)
            res = _run([str(script), "--check"], env=env)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn(
                "generated asset content differs: atlas.rgba8",
                res.stdout + res.stderr,
            )

            updated_src = tmp_path / "updated_src"
            unchanged_dst = tmp_path / "unchanged_dst"
            shutil.copytree(REPO_ROOT / "godot/assets/generated", updated_src)
            res = _run(
                [
                    sys.executable,
                    str(sync_py),
                    "--source",
                    str(updated_src),
                    "--output",
                    str(unchanged_dst),
                ]
            )
            self.assertEqual(res.returncode, 0, res.stderr)

            src_atlas = updated_src / "atlas.rgba8"
            src_bytes = bytearray(src_atlas.read_bytes())
            src_bytes[0] ^= 0xFF
            src_atlas.write_bytes(bytes(src_bytes))
            for refresh in (False, True):
                if refresh:
                    ref = _run(
                        [
                            sys.executable,
                            str(sync_py),
                            "--source",
                            str(updated_src),
                            "--output",
                            str(updated_src),
                            "--refresh-manifest",
                        ]
                    )
                    self.assertEqual(ref.returncode, 0, ref.stderr)
                res = _run(
                    [
                        sys.executable,
                        str(sync_py),
                        "--source",
                        str(updated_src),
                        "--output",
                        str(unchanged_dst),
                        "--check",
                    ]
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertIn(
                    "generated asset content differs: atlas.rgba8",
                    res.stdout + res.stderr,
                )


if __name__ == "__main__":
    unittest.main()
