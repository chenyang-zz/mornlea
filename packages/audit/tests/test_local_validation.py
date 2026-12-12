"""Local release packaging and commit checks."""

from pathlib import Path
import shutil
import subprocess


def test_desktop_package_ships_native_libraries_and_default_notices(repo_root: Path, tmp_path: Path):
    shutil.copy(repo_root / "Makefile", tmp_path)
    release = tmp_path / "packages/engine/target/release"
    release.mkdir(parents=True)
    for lib in ("engine", "client"):
        (release / f"libmornlea_{lib}.dylib").write_text(lib)
    pack = Path("packages/client/assets/packs/pastelcraft")
    notices = ("ATTRIBUTION.md", "LICENSE.txt", "PROVENANCE.json")
    (tmp_path / pack).mkdir(parents=True)
    for name in notices:
        shutil.copy(repo_root / pack / name, tmp_path / pack)
    subprocess.run(["make", "-o", "rust", "build", "GO=true", "CI_CANDIDATE_SHA=" + "a" * 40], cwd=tmp_path, check=True)
    for lib in ("engine", "client"):
        assert (tmp_path / "bin" / f"libmornlea_{lib}.dylib").read_text() == lib
    for name in notices:
        assert (tmp_path / "bin/third-party/pastelcraft" / name).read_bytes() == (repo_root / pack / name).read_bytes()
