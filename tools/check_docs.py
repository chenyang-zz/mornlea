#!/usr/bin/env python3
"""Verify local Markdown links resolve to existing files or directories."""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

REPO_ROOT = Path(__file__).resolve().parent.parent
FENCE_RE = re.compile(r"^\s{0,3}(`{3,}|~{3,})")
INLINE_CODE_RE = re.compile(r"(`+)(?:(?!\1).)*?\1")
LINK_RE = re.compile(r"(?<!\\)\[[^\]]*\]\(([^)\n]+)\)")
SCHEME_RE = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")


def parse_local_target(raw: str) -> str | None:
    """Extract a local path from a Markdown link target, or None if external/anchor."""
    dest = raw.strip()
    if not dest:
        return None
    if dest.startswith("<") and ">" in dest:
        dest = dest[1 : dest.index(">")].strip()
    else:
        dest = dest.split()[0]
    if not dest or dest.startswith("#") or SCHEME_RE.match(dest):
        return None
    return unquote(dest.split("#", 1)[0].split("?", 1)[0]) or None


def check_markdown_text(md: Path, text: str, root: Path) -> list[str]:
    """Check one Markdown document for broken local links outside code blocks."""
    rel = md.relative_to(root).as_posix() if md.is_relative_to(root) else str(md)
    errors, fence, flen = [], "", 0
    for lineno, line in enumerate(text.splitlines(), start=1):
        if m := FENCE_RE.match(line):
            mark = m.group(1)
            if not fence:
                fence, flen = mark[0], len(mark)
                continue
            if mark[0] == fence and len(mark) >= flen and not line[m.end() :].strip():
                fence, flen = "", 0
                continue
        if fence:
            continue
        for link in LINK_RE.finditer(INLINE_CODE_RE.sub("", line)):
            raw = link.group(1)
            target = parse_local_target(raw)
            if target is None:
                continue
            base = root / target[1:] if target.startswith("/") else md.parent / target
            if not base.exists():
                errors.append(f"{rel}:{lineno}: broken link {raw!r} -> {target}")
    return errors


def collect_markdown(targets: list[str], root: Path) -> list[Path]:
    """Collect tracked *.md files or explicit Markdown paths."""
    if not targets:
        raw = subprocess.check_output(["git", "ls-files", "-z", "--", "*.md"], cwd=root)
        items = [root / os.fsdecode(b) for b in raw.split(b"\0") if b]
        return sorted(p for p in items if p.is_file())
    files: list[Path] = []
    for target in targets:
        p = Path(target) if Path(target).is_absolute() else root / target
        if p.is_dir():
            files.extend(m for m in p.rglob("*.md") if m.is_file())
        elif p.is_file():
            files.append(p)
    return sorted(set(files))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="*", help="Markdown files or directories.")
    files = collect_markdown(parser.parse_args(argv).paths, REPO_ROOT)
    errors = []
    for md in files:
        errors.extend(check_markdown_text(md, md.read_text("utf-8"), REPO_ROOT))
    for err in errors:
        print(err, file=sys.stderr)
    if errors:
        return 1
    print(f"Docs link check passed ({len(files)} files).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
