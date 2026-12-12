"""Check physical source lines and module placement in the proposed Git index."""

import argparse
import os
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


def changed_sources(base):
    # Treat copies and renames as new paths regardless of Git's similarity settings.
    raw = git(
        "diff",
        *((base, "HEAD") if base else ("--cached",)),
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


def candidate_directories(base):
    # The tree omits intent-to-add entries that git ls-files would include.
    tree = "HEAD" if base else git("write-tree").strip()
    names = git("ls-tree", "-r", "-d", "--name-only", "-z", tree, "--", *ROOTS)
    return {PurePosixPath(os.fsdecode(name)) for name in names.split(b"\0") if name}


def layout_target(path, stem, marker, directories):
    # Prefer the longest matching directory name when module names overlap.
    for boundary in range(len(stem) - 2, 0, -1):
        if stem[boundary] != "_":
            continue
        prefix = stem[:boundary]
        directory = path.parent if prefix == path.parent.name else path.parent / prefix
        if directory in directories:
            return directory / (marker + path.name.removeprefix(marker)[boundary + 1 :])
    return None


def violations(base):
    directories = None
    for path, previous, current in changed_sources(base):
        stem, marker, test = module_name(path)
        if previous is None:
            if directories is None:
                directories = candidate_directories(base)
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="Check HEAD against this parent instead of checking the index.")
    args = parser.parse_args()
    try:
        errors = list(violations(args.base))
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"source check failed: {error}", file=sys.stderr)
        sys.exit(2)
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(1 if errors else 0)
