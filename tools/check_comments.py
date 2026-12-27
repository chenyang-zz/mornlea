#!/usr/bin/env python3
"""Check first-party comments and Python docstrings for Han text and task IDs."""

from __future__ import annotations

import argparse
import ast
import io
import os
import re
import subprocess
import sys
import tokenize
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ROOTS = ("crates", "tests", "godot", "agent", "tools", ".githooks")
EXCLUDED_DIRS = {
    ".godot",
    ".venv",
    "__pycache__",
    "dist",
    "generated",
    "licenses",
    "node_modules",
    "target",
    "third-party",
    "third_party",
    "vendor",
}
TASK_ID_RE = re.compile(r"(?<![A-Za-z0-9])[A-F]-[0-9]{2}(?![A-Za-z0-9])")
HAN_RE = re.compile(
    r"[\u2e80-\u2fdf\u3005\u3190-\u319f\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff"
    r"\U00020000-\U0002fa1f\U00030000-\U000323af]"
)
EXTENSIONS = {
    ".rs": "rust",
    ".py": "python",
    ".pyi": "python",
    ".c": "c",
    ".h": "c",
    ".m": "c",
    ".gdshader": "c",
    ".gdshaderinc": "c",
    ".gd": "gdscript",
    ".sh": "shell",
}
C_RE = re.compile(
    r'"(?:\\[\s\S]|[^"\\])*"|\'(?:\\[\s\S]|[^\'\\])*\'|'
    r"(//(?:\\(?:\r\n|\n)|[^\r\n])*|/\*[\s\S]*?\*/)"
)
GD_RE = re.compile(
    r'(?<![A-Za-z0-9_])r(?:"""[\s\S]*?"""|\'\'\'[\s\S]*?\'\'\'|"[^"\r\n]*"|\'[^\'\r\n]*\')'
    r'|"""(?:\\[\s\S]|(?!"")[\s\S])*?"""|\'\'\'(?:\\[\s\S]|(?!\'\'\')[\s\S])*?\'\'\''
    r'|"(?:\\.|[^"\\\r\n])*"|\'(?:\\.|[^\'\\\r\n])*\'|(#[^\r\n]*)'
)
SH_RE = re.compile(
    r'\'[^\']*\'|"(?:\\[\s\S]|[^"\\])*"|\\[\s\S]|(?<![^ \t\r\n;|&(])(#[^\r\n]*)'
)
RUST_CHAR_RE = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\])'")
RUST_RAW_RE = re.compile(r'(?<![A-Za-z0-9_])[bc]?r(#*)"')


def language_for_path(path: Path) -> str | None:
    """Return the scanner language for a source path, or None if unsupported."""
    name = path.name.lower()
    if name in ("license", "copying") or name.startswith(("license.", "copying.")):
        return None
    return EXTENSIONS.get(path.suffix.lower()) or (
        "shell" if path.name == "pre-commit" else None
    )


def _scan_rust(text: str) -> list[tuple[int, str]]:
    out, i, n = [], 0, len(text)
    while i < n:
        ch = text[i]
        ident_prev = i > 0 and (text[i - 1].isalnum() or text[i - 1] == "_")
        if not ident_prev and ch in "bcr":
            if m := RUST_RAW_RE.match(text, i):
                close = '"' + m.group(1)
                end = text.find(close, m.end())
                i = n if end == -1 else end + len(close)
                continue
            if ch in "bc" and i + 1 < n and text[i + 1] == '"':
                i, ch = i + 1, '"'
            elif ch == "b" and (m := RUST_CHAR_RE.match(text, i + 1)):
                i = m.end()
                continue
        if ch == '"':
            i += 1
            while i < n and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
            i += 1
        elif ch == "'":
            m = RUST_CHAR_RE.match(text, i)
            i = m.end() if m else i + 1
        elif ch == "/" and i + 1 < n and text[i + 1] in "/*":
            start = i
            if text[i + 1] == "/":
                end = text.find("\n", i + 2)
                i = n if end == -1 else end
            else:
                depth, i = 1, i + 2
                while i + 1 < n and depth > 0:
                    pair = text[i : i + 2]
                    depth += (pair == "/*") - (pair == "*/")
                    i += 2 if pair in ("/*", "*/") else 1
            out.append((text.count("\n", 0, start) + 1, text[start:i]))
        else:
            i += 1
    return out


def _scan_python(text: str) -> list[tuple[int, str]]:
    items: list[tuple[int, str]] = []
    try:
        items.extend(
            (t.start[0], t.string)
            for t in tokenize.generate_tokens(io.StringIO(text).readline)
            if t.type == tokenize.COMMENT
        )
        tree = ast.parse(text)
    except (tokenize.TokenError, SyntaxError):
        return items
    nodes = (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)
    for node in ast.walk(tree):
        if isinstance(node, nodes) and (doc := ast.get_docstring(node, False)):
            items.append((node.body[0].lineno if node.body else 1, doc))
    return items


def extract_segments(data: bytes, lang: str) -> list[tuple[int, str]]:
    """Extract (start_line, text) comment/docstring segments for a language."""
    text = data.decode("utf-8", "replace")
    if lang == "rust":
        return _scan_rust(text)
    if lang == "python":
        return _scan_python(text)
    pattern = {"c": C_RE, "gdscript": GD_RE, "shell": SH_RE}.get(lang)
    if pattern is None:
        raise ValueError(f"unsupported language: {lang}")
    start = text.find("\n") if lang == "shell" and text.startswith("#!") else 0
    if start == -1:
        return []
    return [
        (text.count("\n", 0, m.start(1)) + 1, m.group(1))
        for m in pattern.finditer(text, start)
        if m.group(1) is not None
    ]


def scan_bytes(label: str, data: bytes, lang: str) -> list[str]:
    """Scan comment and docstring segments for Han characters and task IDs."""
    findings: list[str] = []
    for start_line, segment in extract_segments(data, lang):
        for offset, line in enumerate(segment.splitlines()):
            lineno, text = start_line + offset, line.strip()
            if HAN_RE.search(line):
                findings.append(f"{label}:{lineno}: Han text: {text}")
            if ids := TASK_ID_RE.findall(line):
                findings.append(f"{label}:{lineno}: task ID {', '.join(ids)}: {text}")
    return findings


def collect_paths(targets: list[str], root: Path) -> list[Path]:
    """Resolve source files from explicit paths or tracked repository roots."""
    if not targets:
        cmd = ["git", "ls-files", "-z", "--", *DEFAULT_ROOTS]
        candidates = [
            root / os.fsdecode(b)
            for b in subprocess.check_output(cmd, cwd=root).split(b"\0")
            if b
        ]
    else:
        candidates = []
        for t in targets:
            p = Path(t) if Path(t).is_absolute() else root / t
            if p.is_dir():
                for cur, dirs, names in os.walk(p):
                    dirs[:] = sorted(d for d in dirs if d not in EXCLUDED_DIRS)
                    candidates.extend(Path(cur) / n for n in sorted(names))
            else:
                candidates.append(p)
    out = []
    for p in candidates:
        if not p.is_file() or p.is_symlink():
            continue
        rel = p.relative_to(root) if p.is_relative_to(root) else p
        if not EXCLUDED_DIRS.intersection(rel.parts[:-1]) and language_for_path(rel):
            out.append(p)
    return sorted(set(out))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="*", help="Files or directories to check.")
    files = collect_paths(parser.parse_args(argv).paths, REPO_ROOT)
    findings: list[str] = []
    for p in files:
        lang = language_for_path(p)
        rel = (
            p.relative_to(REPO_ROOT).as_posix()
            if p.is_relative_to(REPO_ROOT)
            else str(p)
        )
        if lang:
            findings.extend(scan_bytes(rel, p.read_bytes(), lang))
    for finding in findings:
        print(finding, file=sys.stderr)
    if findings:
        return 1
    print(f"Comment check passed ({len(files)} files).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
