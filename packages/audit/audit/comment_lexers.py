"""Go, Rust, C, GDScript, and Python comment lexers."""

from __future__ import annotations

from audit.comment_js import (
    CommentToken,
    hash_comment_end,
    javascript_comment_tokens,
    quoted_literal_end,
    slash_comment_at,
)


def go_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from Go source code."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    while idx < n:
        b = source[idx]
        if b == 0x22:
            idx = quoted_literal_end(source, idx, 0x22)
        elif b == 0x60:
            end = source.find(b"`", idx + 1)
            if end == -1:
                raise ValueError(f"unterminated raw string literal at offset {idx}")
            idx = end + 1
        elif b == 0x27:
            idx = quoted_literal_end(source, idx, 0x27)
        elif b == 0x2F:
            tok, end = slash_comment_at(
                source, idx, nested_block=False, splice_line=False
            )
            if tok is not None:
                comments.append(tok)
                idx = end
            else:
                idx += 1
        else:
            idx += 1
    return comments


def rust_raw_literal_end(source: bytes, start: int) -> tuple[int, bool]:
    """Scan raw string literal in Rust source."""
    idx = start
    n = len(source)
    if idx < n and source[idx] in (0x62, 0x63):
        idx += 1
    if idx >= n or source[idx] != 0x72:
        return 0, False
    idx += 1
    hashes = 0
    while idx < n and source[idx] == 0x23:
        hashes += 1
        idx += 1
    if idx >= n or source[idx] != 0x22:
        return 0, False
    idx += 1
    target = b'"' + (b"#" * hashes)
    end = source.find(target, idx)
    if end == -1:
        raise ValueError(f"unterminated Rust raw string at offset {start}")
    return end + len(target), True


def rust_character_literal_end(source: bytes, start: int) -> tuple[int, bool]:
    """Scan character literal in Rust source, skipping lifetime references."""
    idx = start + 1
    n = len(source)
    if idx >= n:
        return 0, False
    if source[idx] == 0x5C:
        idx += 1
        if idx >= n:
            return 0, False
        esc = source[idx]
        if esc == 0x78:
            idx += 3
        elif esc == 0x75:
            idx += 2
            while idx < n and source[idx] != 0x7D:
                idx += 1
            idx += 1
        else:
            idx += 1
    else:
        first = source[idx]
        if first < 0x80:
            idx += 1
        elif (first & 0xE0) == 0xC0:
            idx += 2
        elif (first & 0xF0) == 0xE0:
            idx += 3
        elif (first & 0xF8) == 0xF0:
            idx += 4
        else:
            idx += 1
    if idx < n and source[idx] == 0x27:
        return idx + 1, True
    return 0, False


def rust_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from Rust source code."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    while idx < n:
        end, ok = rust_raw_literal_end(source, idx)
        if ok:
            idx = end
            continue
        if source[idx] in (0x62, 0x63):
            if idx + 1 < n and source[idx + 1] == 0x22:
                idx = quoted_literal_end(source, idx + 1, 0x22)
                continue
            if source[idx] == 0x62 and idx + 1 < n and source[idx + 1] == 0x27:
                end, ok = rust_character_literal_end(source, idx + 1)
                if ok:
                    idx = end
                    continue
        b = source[idx]
        if b == 0x22:
            idx = quoted_literal_end(source, idx, 0x22)
        elif b == 0x27:
            end, ok = rust_character_literal_end(source, idx)
            if ok:
                idx = end
            else:
                idx += 1
        elif b == 0x2F:
            tok, end = slash_comment_at(
                source, idx, nested_block=True, splice_line=False
            )
            if tok is not None:
                comments.append(tok)
                idx = end
            else:
                idx += 1
        else:
            idx += 1
    return comments


def c_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from C and header source code."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    while idx < n:
        b = source[idx]
        if b in (0x22, 0x27):
            idx = quoted_literal_end(source, idx, b)
        elif b == 0x2F:
            tok, end = slash_comment_at(
                source, idx, nested_block=False, splice_line=True
            )
            if tok is not None:
                comments.append(tok)
                idx = end
            else:
                idx += 1
        else:
            idx += 1
    return comments


def gdscript_string_end(source: bytes, start: int, raw: bool) -> int:
    """Find the exclusive end offset of a GDScript string literal."""
    quote = source[start]
    triple = (
        start + 2 < len(source)
        and source[start + 1] == quote
        and source[start + 2] == quote
    )
    if not triple:
        if raw:
            idx = start + 1
            while idx < len(source):
                if source[idx] == quote:
                    return idx + 1
                idx += 1
            raise ValueError(f"unterminated raw GDScript string at offset {start}")
        return quoted_literal_end(source, start, quote)

    idx = start + 3
    while idx + 2 < len(source):
        if not raw and source[idx] == 0x5C:
            idx += 2
            continue
        if (
            source[idx] == quote
            and source[idx + 1] == quote
            and source[idx + 2] == quote
        ):
            return idx + 3
        idx += 1
    raise ValueError(f"unterminated triple-quoted GDScript string at offset {start}")


def gdscript_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from GDScript source code."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    while idx < n:
        if source[idx] == 0x72 and idx + 1 < n and source[idx + 1] in (0x22, 0x27):
            idx = gdscript_string_end(source, idx + 1, raw=True)
            continue
        b = source[idx]
        if b in (0x22, 0x27):
            idx = gdscript_string_end(source, idx, raw=False)
        elif b == 0x23:
            end = hash_comment_end(source, idx)
            line = source[:idx].count(b"\n") + 1
            text = source[idx:end].decode("utf-8", errors="replace")
            comments.append(CommentToken(text=text, line=line, offset=idx))
            idx = end
        else:
            idx += 1
    return comments


def python_string_end(source: bytes, start: int, raw: bool) -> int:
    """Find the exclusive end offset of a Python string literal."""
    quote = source[start]
    triple = (
        start + 2 < len(source)
        and source[start + 1] == quote
        and source[start + 2] == quote
    )
    if not triple:
        if raw:
            idx = start + 1
            while idx < len(source):
                if source[idx] == 0x5C:
                    idx += 2
                    continue
                if source[idx] == quote:
                    return idx + 1
                idx += 1
            raise ValueError(f"unterminated raw string literal at offset {start}")
        return quoted_literal_end(source, start, quote)

    idx = start + 3
    while idx + 2 < len(source):
        if source[idx] == 0x5C:
            idx += 2
            continue
        if (
            source[idx] == quote
            and source[idx + 1] == quote
            and source[idx + 2] == quote
        ):
            return idx + 3
        idx += 1
    raise ValueError(f"unterminated triple-quoted string literal at offset {start}")


def python_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from Python source code."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    while idx < n:
        if (
            source[idx : idx + 2].lower() in (b"rf", b"fr", b"rb", b"br")
            and idx + 2 < n
            and source[idx + 2] in (0x22, 0x27)
        ):
            raw = b"r" in source[idx : idx + 2].lower()
            idx = python_string_end(source, idx + 2, raw=raw)
            continue
        if (
            source[idx : idx + 1].lower() in (b"r", b"u", b"f", b"b")
            and idx + 1 < n
            and source[idx + 1] in (0x22, 0x27)
        ):
            raw = source[idx : idx + 1].lower() == b"r"
            idx = python_string_end(source, idx + 1, raw=raw)
            continue
        b = source[idx]
        if b in (0x22, 0x27):
            idx = python_string_end(source, idx, raw=False)
        elif b == 0x23:
            end = hash_comment_end(source, idx)
            line = source[:idx].count(b"\n") + 1
            text = source[idx:end].decode("utf-8", errors="replace")
            comments.append(CommentToken(text=text, line=line, offset=idx))
            idx = end
        else:
            idx += 1
    return comments


def shell_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract `#` comments from POSIX/bash shell scripts outside quotes."""
    comments: list[CommentToken] = []
    idx = 0
    n = len(source)
    if source.startswith(b"#!"):
        idx = hash_comment_end(source, 0)
    in_single = False
    in_double = False
    while idx < n:
        b = source[idx]
        if in_single:
            if b == 0x27:
                in_single = False
            idx += 1
            continue
        if in_double:
            if b == 0x5C and idx + 1 < n:
                idx += 2
                continue
            if b == 0x22:
                in_double = False
            idx += 1
            continue
        if b == 0x5C and idx + 1 < n:
            idx += 2
            continue
        if b == 0x27:
            in_single = True
            idx += 1
            continue
        if b == 0x22:
            in_double = True
            idx += 1
            continue
        if b == 0x23 and (idx == 0 or source[idx - 1] in b" \t\r\n;|&("):
            end = hash_comment_end(source, idx)
            line = source[:idx].count(b"\n") + 1
            text = source[idx:end].decode("utf-8", errors="replace")
            comments.append(CommentToken(text=text, line=line, offset=idx))
            idx = end
            continue
        idx += 1
    return comments


def extract_comments(source_bytes: bytes, lang: str) -> list[CommentToken]:
    """Extract all comment tokens from source bytes for the given language."""
    norm = lang.lower()
    if norm in ("go", ".go"):
        return go_comment_tokens(source_bytes)
    if norm in ("rust", "rs", ".rs"):
        return rust_comment_tokens(source_bytes)
    if norm in ("c", "h", "m", ".c", ".h", ".m"):
        return c_comment_tokens(source_bytes)
    if norm in ("shader", ".gdshader", ".gdshaderinc"):
        return c_comment_tokens(source_bytes)
    if norm in ("shell", "sh", ".sh"):
        return shell_comment_tokens(source_bytes)
    if norm in ("python", "py", ".py"):
        return python_comment_tokens(source_bytes)
    if norm in ("gdscript", "gd", ".gd"):
        return gdscript_comment_tokens(source_bytes)
    if norm in ("javascript", "js", ".js", ".jsx", ".mjs", ".cjs"):
        return javascript_comment_tokens(source_bytes)
    if norm in ("typescript", "ts", ".ts", ".tsx", ".mts", ".cts"):
        return javascript_comment_tokens(source_bytes)
    raise ValueError(f"unsupported source language: {lang}")
