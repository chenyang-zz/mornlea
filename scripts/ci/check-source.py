"""Check physical source lines and module placement in the proposed Git index."""

import argparse
import os
import re
import subprocess
import sys
from pathlib import PurePosixPath

LIMIT = 500
ROOTS = ("apps", "packages")
CODE = {
    "asm",
    "astro",
    "bash",
    "bat",
    "c",
    "cc",
    "cjs",
    "clj",
    "cljc",
    "cljs",
    "cmd",
    "cpp",
    "cs",
    "cts",
    "cxx",
    "dart",
    "erl",
    "ex",
    "exs",
    "fish",
    "fs",
    "fsx",
    "gd",
    "gdshader",
    "gdshaderinc",
    "glsl",
    "go",
    "gql",
    "graphql",
    "groovy",
    "h",
    "hcl",
    "hh",
    "hpp",
    "hrl",
    "hs",
    "htm",
    "html",
    "hxx",
    "java",
    "jl",
    "js",
    "jsx",
    "kt",
    "kts",
    "lhs",
    "lua",
    "m",
    "mjs",
    "mk",
    "mm",
    "mts",
    "nix",
    "php",
    "phtml",
    "pl",
    "pm",
    "proto",
    "ps1",
    "psm1",
    "py",
    "pyi",
    "r",
    "rb",
    "rs",
    "s",
    "sc",
    "scala",
    "sh",
    "sol",
    "sql",
    "svelte",
    "swift",
    "tf",
    "ts",
    "tsx",
    "vb",
    "vue",
    "wgsl",
    "zsh",
}
EXCLUDED = {
    ".godot",
    ".venv",
    "__pycache__",
    "coverage",
    "dist",
    "doc",
    "docs",
    "documentation",
    "fixture",
    "fixtures",
    "generated",
    "node_modules",
    "target",
    "testdata",
    "third-party",
    "third_party",
    "vendor",
}
TEST_DIRS = {"test", "tests", "__tests__"}
TEST_SUFFIXES = ("_test", ".test", "_spec", ".spec", "_tests")


def git(*args):
    return subprocess.check_output(["git", *args])


def staged_sources():
    # Treat copies and renames as new paths regardless of Git's similarity settings.
    raw = git(
        "diff",
        "--cached",
        "--raw",
        "-z",
        "--no-abbrev",
        "--no-renames",
        "--diff-filter=AMT",
        "--",
        *ROOTS,
    )
    entries = iter(raw.split(b"\0")[:-1])
    for header in entries:
        old_mode, mode, old_id, new_id, _ = header[1:].split()
        path = PurePosixPath(os.fsdecode(next(entries)))
        if not mode.startswith(b"100") or path.suffix[1:].lower() not in CODE:
            continue
        if EXCLUDED.intersection(part.lower() for part in path.parts[:-1]):
            continue
        if path.is_relative_to("apps/mornlea-godot/addons/py4godot"):
            continue
        yield path, old_id if old_mode.startswith(b"100") else None, new_id


def physical_lines(blob_id):
    data = git("cat-file", "blob", blob_id)
    if b"\0" in data or not data:
        return 0
    return data.count(b"\n") + int(not data.endswith(b"\n"))


def module_name(path):
    # Preserve test discovery markers in suggested file names.
    stem = path.name.removesuffix(".d.ts") if path.name.endswith(".d.ts") else path.stem
    marker = "test_" if path.suffix in (".py", ".pyi") and stem.startswith("test_") else ""
    ending = next((s for s in TEST_SUFFIXES if stem.lower().endswith(s)), "")
    test = (
        bool(marker or ending)
        or stem.lower() in TEST_DIRS
        or any(part.lower() in TEST_DIRS for part in path.parts[:-1])
    )
    return stem.removeprefix(marker).removesuffix(ending), marker, test


def staged_directories():
    # The tree omits intent-to-add entries that git ls-files would include.
    tree = git("write-tree").strip()
    names = git("ls-tree", "-r", "-d", "--name-only", "-z", tree, "--", *ROOTS)
    return {PurePosixPath(os.fsdecode(name)) for name in names.split(b"\0") if name}


def layout_target(path, stem, marker, directories):
    match = re.fullmatch(r"([a-z][a-z0-9]*)_(.+)", stem)
    if not match:
        return None
    prefix = match[1]
    name = marker + path.name.removeprefix(marker).removeprefix(prefix + "_")
    if prefix == path.parent.name:
        return path.parent / name
    if path.parent / prefix in directories:
        return path.parent / prefix / name
    return None


def violations():
    directories = None
    for path, previous, current in staged_sources():
        stem, marker, test = module_name(path)
        if previous is None:
            if directories is None:
                directories = staged_directories()
            target = layout_target(path, stem, marker, directories)
            if target:
                yield f"{path}: module layout, use {target}"
        if test:
            continue
        lines = physical_lines(current)
        # Once a legacy file fits, subsequent commits enforce the same limit.
        if lines > LIMIT and (previous is None or physical_lines(previous) <= LIMIT):
            yield f"{path}: {lines} physical lines (limit {LIMIT}), split or shorten the file"


if __name__ == "__main__":
    argparse.ArgumentParser(description=__doc__).parse_args()
    try:
        errors = list(violations())
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"source check failed: {error}", file=sys.stderr)
        sys.exit(2)
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(1 if errors else 0)
