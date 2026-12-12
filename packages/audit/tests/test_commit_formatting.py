from pathlib import Path
import shutil
import subprocess


def test_commit_formats_only_staged_sources(repo_root: Path, tmp_path: Path):
    def git(*args, check=True):
        return subprocess.run(
            ["git", *args], cwd=tmp_path, text=True, capture_output=True, check=check
        )

    git("init", "-q", "--template=")
    git("config", "user.name", "Local Test")
    git("config", "user.email", "test@example.invalid")
    git("config", "commit.gpgsign", "false")
    for path in (
        "scripts/ci/pre-commit",
        "packages/engine/rust-toolchain.toml",
        "packages/agent/pyproject.toml",
        "packages/agent/uv.lock",
        "packages/agent/app/pyproject.toml",
        "packages/agent/harness/pyproject.toml",
        "packages/agent/extension-api/pyproject.toml",
        "apps/mornlea-godot/pyproject.toml",
        "apps/mornlea-godot/uv.lock",
    ):
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(repo_root / path, tmp_path / path)
    child = tmp_path / "child.rs"
    child.write_text("fn child(){}\n")
    git("add", ".")
    git("commit", "-m", "test: seed unchanged module")
    git("config", "core.hooksPath", "scripts/ci")

    (tmp_path / "Makefile").write_text("$(error commits must not run make)\n")
    rust = tmp_path / "lib.rs"
    rust.write_text("mod child;async fn f(){}  \n")
    python = tmp_path / "partial.py"
    python.write_text("x=1  \n")
    stub_path = "apps/mornlea-godot/a b\nc.pyi"
    stub = tmp_path / stub_path
    stub.write_text("value:int\n")
    (tmp_path / "link.py").symlink_to(child.name)
    git("add", ".")
    python.write_text("x=1\nprivate = 2\n")
    git("commit", "-m", "test: format staged sources")
    assert (
        git("show", "HEAD:lib.rs").stdout
        == rust.read_text()
        == "mod child;\nasync fn f() {}\n"
    )
    assert git("show", "HEAD:partial.py").stdout == "x = 1\n"
    assert python.read_text() == "x=1\nprivate = 2\n"
    assert git("show", f"HEAD:{stub_path}").stdout == stub.read_text() == "value: int\n"
    assert git("show", "HEAD:child.rs").stdout == child.read_text() == "fn child(){}\n"
    assert git("diff", "--cached").stdout == ""

    python.write_text("invalid =\n")
    git("add", "partial.py")
    tree = git("write-tree").stdout
    assert (
        git("commit", "-m", "test: reject invalid Python", check=False).returncode != 0
    )
    assert git("write-tree").stdout == tree

    stub.write_text("updated:int\n")
    commit = ("commit", "-m", "test: format a selected path", "--only", "--", stub_path)
    assert git(*commit, check=False).returncode != 0
    assert stub.read_text() == "updated: int\n"
    git(*commit)
    assert git("show", f"HEAD:{stub_path}").stdout == stub.read_text()
    assert git("diff", "--cached", "--name-only").stdout == "partial.py\n"
    assert git("show", ":partial.py").stdout == "invalid =\n"
