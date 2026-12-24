"""JavaScript and TypeScript comment lexer."""

from __future__ import annotations

from dataclasses import dataclass

JS_REGEX_KEYWORDS = {
    b"await",
    b"case",
    b"delete",
    b"in",
    b"instanceof",
    b"new",
    b"of",
    b"return",
    b"throw",
    b"typeof",
    b"void",
    b"yield",
}


@dataclass(frozen=True)
class CommentToken:
    """Represents an extracted comment token from a source file."""

    text: str
    line: int
    offset: int


def quoted_literal_end(source: bytes, start: int, quote: int) -> int:
    """Find the exclusive end offset of a quoted literal with backslash escapes."""
    idx = start + 1
    n = len(source)
    while idx < n:
        b = source[idx]
        if b == 0x5C:
            idx += 2
        elif b == quote:
            return idx + 1
        else:
            idx += 1
    raise ValueError(f"unterminated quoted literal at offset {start}")


def has_odd_backslash_run(source: bytes, end: int) -> bool:
    """Determine whether end index is preceded by an odd number of backslashes."""
    count = 0
    idx = end - 1
    while idx >= 0 and source[idx] == 0x5C:
        count += 1
        idx -= 1
    return count % 2 == 1


def line_comment_end(source: bytes, start: int, splice_line: bool) -> int:
    """Find the exclusive end offset of a slash-slash line comment."""
    idx = start + 2
    n = len(source)
    while idx < n:
        b = source[idx]
        if b not in (0x0A, 0x0D):
            idx += 1
            continue
        if splice_line and has_odd_backslash_run(source, idx):
            if b == 0x0D and idx + 1 < n and source[idx + 1] == 0x0A:
                idx += 2
            else:
                idx += 1
            continue
        return idx
    return n


def hash_comment_end(source: bytes, start: int) -> int:
    """Find the exclusive end offset of a hash line comment."""
    idx = start + 1
    n = len(source)
    while idx < n:
        if source[idx] in (0x0A, 0x0D):
            return idx
        idx += 1
    return n


def block_comment_end(source: bytes, start: int, nested: bool) -> int:
    """Find the exclusive end offset of a block comment."""
    depth = 1
    idx = start + 2
    n = len(source)
    while idx + 1 < n:
        pair = source[idx : idx + 2]
        if nested and pair == b"/*":
            depth += 1
            idx += 2
            continue
        if pair == b"*/":
            depth -= 1
            idx += 2
            if depth == 0:
                return idx
            continue
        idx += 1
    raise ValueError(f"unterminated block comment at offset {start}")


def slash_comment_at(
    source: bytes, start: int, nested_block: bool, splice_line: bool
) -> tuple[CommentToken | None, int]:
    """Inspect offset for line or block comment."""
    if start + 1 >= len(source) or source[start] != 0x2F:
        return None, start
    next_b = source[start + 1]
    if next_b == 0x2F:
        end = line_comment_end(source, start, splice_line)
        line = source[:start].count(b"\n") + 1
        text = source[start:end].decode("utf-8", errors="replace")
        return CommentToken(text=text, line=line, offset=start), end
    if next_b == 0x2A:
        end = block_comment_end(source, start, nested_block)
        line = source[:start].count(b"\n") + 1
        text = source[start:end].decode("utf-8", errors="replace")
        return CommentToken(text=text, line=line, offset=start), end
    return None, start


def is_ascii_whitespace(b: int) -> bool:
    """Check if byte is ASCII whitespace."""
    return b in (0x20, 0x09, 0x0A, 0x0D, 0x0C)


def is_js_identifier_part(b: int) -> bool:
    """Check if byte is part of a JavaScript identifier."""
    return (
        0x61 <= b <= 0x7A or 0x41 <= b <= 0x5A or 0x30 <= b <= 0x39 or b in (0x5F, 0x24)
    )


def javascript_regex_can_start(source: bytes, slash: int) -> bool:
    """Inspect previous token to determine if slash begins a regex literal."""
    idx = slash - 1
    while idx >= 0 and is_ascii_whitespace(source[idx]):
        idx -= 1
    if idx < 0:
        return True
    if source[idx] in b"([{=,:;!?&|~%^>*+-":
        return True
    if not is_js_identifier_part(source[idx]):
        return False
    end = idx + 1
    while idx >= 0 and is_js_identifier_part(source[idx]):
        idx -= 1
    word = source[idx + 1 : end]
    return word in JS_REGEX_KEYWORDS


def javascript_regex_end(source: bytes, start: int) -> int:
    """Find the exclusive end offset of a JavaScript regex literal."""
    in_class = False
    idx = start + 1
    n = len(source)
    while idx < n:
        b = source[idx]
        if b == 0x5C:
            idx += 2
        elif b == 0x5B:
            in_class = True
            idx += 1
        elif b == 0x5D:
            in_class = False
            idx += 1
        elif b == 0x2F:
            if in_class:
                idx += 1
                continue
            idx += 1
            while idx < n and is_js_identifier_part(source[idx]):
                idx += 1
            return idx
        elif b in (0x0A, 0x0D):
            raise ValueError(
                f"unterminated JavaScript regular expression at offset {start}"
            )
        else:
            idx += 1
    raise ValueError(f"unterminated JavaScript regular expression at offset {start}")


def javascript_template_end(
    source: bytes, start: int
) -> tuple[list[CommentToken], int]:
    """Scan template literal, extracting nested expression comments."""
    comments: list[CommentToken] = []
    idx = start + 1
    n = len(source)
    while idx < n:
        b = source[idx]
        if b == 0x5C:
            idx += 2
        elif b == 0x60:
            return comments, idx + 1
        elif b == 0x24:
            if idx + 1 < n and source[idx + 1] == 0x7B:
                nested, end = javascript_comments_in_range(
                    source, idx + 2, stop_at_right_brace=True
                )
                comments.extend(nested)
                idx = end
                continue
            idx += 1
        else:
            idx += 1
    raise ValueError(f"unterminated template literal at offset {start}")


def javascript_comments_in_range(
    source: bytes, start: int, stop_at_right_brace: bool
) -> tuple[list[CommentToken], int]:
    """Scan JavaScript range, optionally stopping at balanced right brace."""
    comments: list[CommentToken] = []
    brace_depth = 0
    idx = start
    n = len(source)
    while idx < n:
        b = source[idx]
        if b in (0x22, 0x27):
            idx = quoted_literal_end(source, idx, b)
        elif b == 0x60:
            nested, end = javascript_template_end(source, idx)
            comments.extend(nested)
            idx = end
        elif b == 0x2F:
            tok, end = slash_comment_at(
                source, idx, nested_block=False, splice_line=False
            )
            if tok is not None:
                comments.append(tok)
                idx = end
                continue
            if javascript_regex_can_start(source, idx):
                idx = javascript_regex_end(source, idx)
                continue
            idx += 1
        elif b == 0x7B:
            if stop_at_right_brace:
                brace_depth += 1
            idx += 1
        elif b == 0x7D:
            if not stop_at_right_brace:
                idx += 1
                continue
            if brace_depth == 0:
                return comments, idx + 1
            brace_depth -= 1
            idx += 1
        else:
            idx += 1
    if stop_at_right_brace:
        raise ValueError(f"unterminated template expression at offset {start}")
    return comments, n


def javascript_comment_tokens(source: bytes) -> list[CommentToken]:
    """Extract comments from JavaScript and TypeScript source code."""
    comments, end = javascript_comments_in_range(source, 0, stop_at_right_brace=False)
    if end != len(source):
        raise ValueError(f"scanner stopped at offset {end}")
    return comments
