"""Multilingual comment extraction, language auditing, and task identifier scanner."""

from dataclasses import dataclass, field
import os
from pathlib import Path
import re

from audit.comment_js import (
    JS_REGEX_KEYWORDS,
    CommentToken,
    block_comment_end,
    has_odd_backslash_run,
    hash_comment_end,
    is_ascii_whitespace,
    is_js_identifier_part,
    javascript_comment_tokens,
    javascript_comments_in_range,
    javascript_regex_can_start,
    javascript_regex_end,
    javascript_template_end,
    line_comment_end,
    quoted_literal_end,
    slash_comment_at,
)
from audit.comment_lexers import (
    c_comment_tokens,
    extract_comments,
    gdscript_comment_tokens,
    gdscript_string_end,
    go_comment_tokens,
    python_comment_tokens,
    python_string_end,
    rust_character_literal_end,
    rust_comment_tokens,
    rust_raw_literal_end,
)
from audit.common import get_repo_root

FIRST_PARTY_SOURCE_ROOTS = ("apps", "packages", "scripts")

EXCLUDED_DIRECTORIES = {
    ".godot",
    ".venv",
    "dist",
    "generated",
    "licenses",
    "node_modules",
    "target",
    "third-party",
    "third_party",
    "vendor",
}

TASK_ID_PATTERN = re.compile(r"(?<![A-Za-z0-9])[A-F]-[0-9]{2}(?![A-Za-z0-9])")

__all__ = [
    "CommentToken",
    "EXCLUDED_DIRECTORIES",
    "FIRST_PARTY_SOURCE_ROOTS",
    "Finding",
    "JS_REGEX_KEYWORDS",
    "Source",
    "TASK_ID_PATTERN",
    "block_comment_end",
    "c_comment_tokens",
    "collect_first_party_sources",
    "comment_language_for_path",
    "contains_han",
    "extract_comments",
    "gdscript_comment_tokens",
    "gdscript_string_end",
    "go_comment_tokens",
    "has_odd_backslash_run",
    "hash_comment_end",
    "is_ascii_whitespace",
    "is_copied_license_file",
    "is_han",
    "is_js_identifier_part",
    "javascript_comment_tokens",
    "javascript_comments_in_range",
    "javascript_regex_can_start",
    "javascript_regex_end",
    "javascript_template_end",
    "line_comment_end",
    "python_comment_tokens",
    "python_string_end",
    "quoted_literal_end",
    "rust_character_literal_end",
    "rust_comment_tokens",
    "rust_raw_literal_end",
    "scan_comment_language",
    "scan_comment_task_ids",
    "slash_comment_at",
]


@dataclass(frozen=True)
class Source:
    """Represents a source file path and its raw byte payload."""

    path: str
    data: bytes


@dataclass(frozen=True)
class Finding:
    """Represents a scan finding with path, line, text, and optional matched identifiers."""

    path: str
    line: int
    text: str = ""
    ids: list[str] = field(default_factory=list)


def is_han(char: str) -> bool:
    """Check if a Unicode character belongs to the Han script."""
    cp = ord(char)
    return (
        0x4E00 <= cp <= 0x9FFF
        or 0x3400 <= cp <= 0x4DBF
        or 0x20000 <= cp <= 0x2A6DF
        or 0x2A700 <= cp <= 0x2B73F
        or 0x2B740 <= cp <= 0x2B81F
        or 0x2B820 <= cp <= 0x2CEAF
        or 0x2CEB0 <= cp <= 0x2EBEF
        or 0x30000 <= cp <= 0x3134F
        or 0x31350 <= cp <= 0x323AF
        or 0xF900 <= cp <= 0xFAFF
        or 0x2F800 <= cp <= 0x2FA1F
        or 0x2E80 <= cp <= 0x2EFF
        or 0x2F00 <= cp <= 0x2FDF
        or cp == 0x3005
        or 0x3190 <= cp <= 0x319F
    )


def contains_han(text: str | bytes) -> bool:
    """Check if string or byte sequence contains any Han characters."""
    if isinstance(text, bytes):
        text = text.decode("utf-8", errors="replace")
    return any(is_han(ch) for ch in text)


def is_copied_license_file(name: str) -> bool:
    """Check if file name corresponds to copied third-party license text."""
    lower = name.lower()
    return lower in ("license", "copying") or lower.startswith(("license.", "copying."))


def comment_language_for_path(path: str | Path) -> str | None:
    """Return the normalized canonical comment language name for a file path."""
    name = str(path).lower()
    suffix = Path(name).suffix
    if suffix == ".go":
        return "go"
    if suffix == ".rs":
        return "rust"
    if suffix in (".c", ".h"):
        return "c"
    if suffix == ".py":
        return "python"
    if suffix == ".gd":
        return "gdscript"
    if suffix in (".js", ".jsx", ".mjs", ".cjs"):
        return "javascript"
    if suffix in (".ts", ".tsx", ".mts", ".cts"):
        return "typescript"
    return None


def collect_first_party_sources(root: Path) -> list[Source]:
    """Walk first-party source roots, filtering excluded trees and license files."""
    sources: list[Source] = []
    for source_root in FIRST_PARTY_SOURCE_ROOTS:
        abs_root = root / source_root
        if not abs_root.exists():
            continue
        for current_dir, dirnames, filenames in os.walk(abs_root):
            rel_dir = os.path.relpath(current_dir, root).replace("\\", "/")
            filtered_dirs = []
            for d in dirnames:
                sub_rel = f"{rel_dir}/{d}" if rel_dir != "." else d
                if sub_rel == "apps/mornlea-godot/addons/py4godot":
                    continue
                if d in EXCLUDED_DIRECTORIES:
                    continue
                filtered_dirs.append(d)
            dirnames[:] = filtered_dirs

            for f in filenames:
                if is_copied_license_file(f):
                    continue
                file_rel = f"{rel_dir}/{f}" if rel_dir != "." else f
                if comment_language_for_path(file_rel) is None:
                    continue
                file_path = Path(current_dir) / f
                try:
                    data = file_path.read_bytes()
                except OSError:
                    continue
                sources.append(Source(path=file_rel, data=data))

    sources.sort(key=lambda s: s.path)
    return sources


def scan_comment_language(
    target: Path | list[Source] | None = None,
    *,
    sources: list[Source] | None = None,
    repo_root: Path | None = None,
) -> list[Finding]:
    """Scan comment tokens for non-English Han characters."""
    if sources is not None:
        srcs = sources
    elif isinstance(target, list):
        srcs = target
    else:
        root = target if isinstance(target, Path) else (repo_root or get_repo_root())
        srcs = collect_first_party_sources(root)

    sorted_sources = sorted(srcs, key=lambda s: s.path)
    findings: list[Finding] = []
    for source in sorted_sources:
        lang = comment_language_for_path(source.path)
        if lang is None:
            continue
        comments = extract_comments(source.data, lang)
        for comment in comments:
            start_line = source.data[: comment.offset].count(b"\n") + 1
            for line_offset, line in enumerate(comment.text.split("\n")):
                if not contains_han(line):
                    continue
                findings.append(
                    Finding(
                        path=source.path,
                        line=start_line + line_offset,
                        text=line.strip(),
                    )
                )
    return findings


def scan_comment_task_ids(
    target: Path | list[Source] | None = None,
    *,
    sources: list[Source] | None = None,
    repo_root: Path | None = None,
) -> list[Finding]:
    """Scan comment tokens for task identifiers."""
    if sources is not None:
        srcs = sources
    elif isinstance(target, list):
        srcs = target
    else:
        root = target if isinstance(target, Path) else (repo_root or get_repo_root())
        srcs = collect_first_party_sources(root)

    sorted_sources = sorted(srcs, key=lambda s: s.path)
    findings: list[Finding] = []
    for source in sorted_sources:
        lang = comment_language_for_path(source.path)
        if lang is None:
            continue
        comments = extract_comments(source.data, lang)
        for comment in comments:
            matches = TASK_ID_PATTERN.findall(comment.text)
            if not matches:
                continue
            line = source.data[: comment.offset].count(b"\n") + 1
            findings.append(
                Finding(
                    path=source.path,
                    line=line,
                    text=comment.text,
                    ids=matches,
                )
            )
    return findings
