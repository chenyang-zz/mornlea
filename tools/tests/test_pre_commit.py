"""Tests for .githooks/pre-commit, Makefile install-hooks, and tools/check_changed.py."""

from __future__ import annotations

import os
import runpy
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TOOLS_DIR = REPO_ROOT / "tools"


class PreCommitAndRoutingTests(unittest.TestCase):
    def test_install_hooks_is_idempotent_and_rejects_custom_path(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args: str, check: bool = True):
                return subprocess.run(
                    ["git", *args],
                    cwd=root,
                    text=True,
                    capture_output=True,
                    check=check,
                )

            git("init", "-q", "--template=")
            git("config", "user.name", "Local Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            shutil.copy(REPO_ROOT / "Makefile", root / "Makefile")
            (root / ".githooks").mkdir()
            shutil.copy(
                REPO_ROOT / ".githooks/pre-commit", root / ".githooks/pre-commit"
            )

            git("config", "core.hooksPath", "custom-hooks")
            denied = subprocess.run(
                ["make", "install-hooks"],
                cwd=root,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(denied.returncode, 0)
            self.assertEqual(
                git("config", "core.hooksPath").stdout.strip(), "custom-hooks"
            )

            git("config", "--unset", "core.hooksPath")
            for _ in range(2):
                subprocess.run(["make", "install-hooks"], cwd=root, check=True)
            self.assertEqual(
                git("config", "core.hooksPath").stdout.strip(), ".githooks"
            )

            (root / "Makefile").write_text(
                "$(error commits must not run make)\n", encoding="utf-8"
            )
            candidate = root / "candidate"
            candidate.write_text("bad  \n", encoding="utf-8")
            git("add", ".")
            candidate.write_text("good\n", encoding="utf-8")
            (root / "untracked").write_text("private", encoding="utf-8")
            self.assertNotEqual(
                git("commit", "-m", "test: reject whitespace", check=False).returncode,
                0,
            )
            self.assertEqual(git("show", ":candidate").stdout, "bad  \n")
            self.assertEqual(candidate.read_text(encoding="utf-8"), "good\n")

            git("add", "candidate")
            candidate.write_text("bad\n", encoding="utf-8")
            git("commit", "-m", "test: accept staged file")
            self.assertEqual(git("show", "HEAD:candidate").stdout, "good\n")
            self.assertEqual(candidate.read_text(encoding="utf-8"), "bad\n")
            self.assertEqual(
                (root / "untracked").read_text(encoding="utf-8"), "private"
            )

    def test_commit_formats_only_staged_sources(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args: str, check: bool = True):
                return subprocess.run(
                    ["git", *args],
                    cwd=root,
                    text=True,
                    capture_output=True,
                    check=check,
                )

            git("init", "-q", "--template=")
            git("config", "user.name", "Local Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            for rel in (
                ".githooks/pre-commit",
                "rust-toolchain.toml",
                "agent/pyproject.toml",
                "agent/uv.lock",
                "agent/app/pyproject.toml",
                "agent/harness/pyproject.toml",
            ):
                dst = root / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(REPO_ROOT / rel, dst)

            child = root / "child.rs"
            child.write_text("fn child(){}\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "test: seed fixture")
            git("config", "core.hooksPath", ".githooks")

            (root / "Makefile").write_text(
                "$(error commits must not run make)\n", encoding="utf-8"
            )
            rust = root / "lib.rs"
            rust.write_text("mod child;async fn f(){}  \n", encoding="utf-8")
            python = root / "partial.py"
            python.write_text("x=1  \n", encoding="utf-8")
            stub_rel = "tools/godot/a b\nc.pyi"
            stub = root / stub_rel
            stub.parent.mkdir(parents=True, exist_ok=True)
            stub.write_text("value:int\n", encoding="utf-8")
            (root / "link.py").symlink_to(child.name)
            git("add", ".")
            python.write_text("x=1\nprivate = 2\n", encoding="utf-8")
            git("commit", "-m", "test: format staged sources")

            self.assertEqual(
                git("show", "HEAD:lib.rs").stdout, "mod child;\nasync fn f() {}\n"
            )
            self.assertEqual(
                rust.read_text(encoding="utf-8"), "mod child;\nasync fn f() {}\n"
            )
            self.assertEqual(git("show", "HEAD:partial.py").stdout, "x = 1\n")
            self.assertEqual(python.read_text(encoding="utf-8"), "x=1\nprivate = 2\n")
            self.assertEqual(git("show", f"HEAD:{stub_rel}").stdout, "value: int\n")
            self.assertEqual(git("show", "HEAD:child.rs").stdout, "fn child(){}\n")
            self.assertEqual(git("diff", "--cached").stdout, "")

            python.write_text("invalid =\n", encoding="utf-8")
            git("add", "partial.py")
            tree = git("write-tree").stdout
            self.assertNotEqual(
                git(
                    "commit", "-m", "test: reject invalid Python", check=False
                ).returncode,
                0,
            )
            self.assertEqual(git("write-tree").stdout, tree)

            stub.write_text("updated:int\n", encoding="utf-8")
            commit = (
                "commit",
                "-m",
                "test: format selected path",
                "--only",
                "--",
                stub_rel,
            )
            self.assertNotEqual(git(*commit, check=False).returncode, 0)
            self.assertEqual(stub.read_text(encoding="utf-8"), "updated: int\n")
            git(*commit)
            self.assertEqual(git("show", f"HEAD:{stub_rel}").stdout, "updated: int\n")
            self.assertEqual(
                git("diff", "--cached", "--name-only").stdout, "partial.py\n"
            )

    def test_check_changed_routes_new_layout_without_workspace_suites(self) -> None:
        old_cwd = os.getcwd()
        try:
            os.chdir(REPO_ROOT)
            commands = runpy.run_path(str(TOOLS_DIR / "check_changed.py"))["commands"]

            cargo_plan = list(commands({"Cargo.toml", "tools/layers.json"}))
            self.assertIn((".", ["python3", "tools/check_layers.py"]), cargo_plan)
            self.assertFalse(any("--workspace" in cmd for _, cmd in cargo_plan))

            godot_crate = list(commands({"crates/godot/src/lib.rs"}))
            self.assertEqual(
                godot_crate,
                [
                    (
                        ".",
                        [
                            "rustup",
                            "run",
                            "1.97.1",
                            "cargo",
                            "test",
                            "--locked",
                            "-p",
                            "godot@0.1.0",
                        ],
                    )
                ],
            )

            fluid = list(commands({"crates/server/src/rules/fluids.rs"}))
            self.assertTrue(
                any(
                    cmd[-4:] == ["-p", "server", "--test", "server_replay"]
                    for _, cmd in fluid
                )
            )

            contracts = list(commands({"contracts/companion-agent/v1.json"}))
            self.assertIn(
                (
                    "agent",
                    ["uv", "run", "--locked", "pytest", "tests/test_contracts.py"],
                ),
                contracts,
            )
            self.assertIn(
                (
                    ".",
                    [
                        "rustup",
                        "run",
                        "1.97.1",
                        "cargo",
                        "test",
                        "--locked",
                        "-p",
                        "server",
                        "--test",
                        "server_contract",
                    ],
                ),
                contracts,
            )

            docs = list(commands({"docs/architecture.md"}))
            self.assertEqual(docs, [(".", ["python3", "tools/check_docs.py"])])
        finally:
            os.chdir(old_cwd)


if __name__ == "__main__":
    unittest.main()
