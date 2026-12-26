"""Markdown link, command, path, version, and semantic-pair claim extractors."""

from __future__ import annotations

from pathlib import Path
import re
from typing import Any

MARKDOWN_LINK_PATTERN = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
INLINE_CODE_PATTERN = re.compile(r"`([^`\n]+)`")

BASELINE_VERSION_MAPPINGS = [
    {
        "name": "benchmark scenario",
        "doc_pattern": r"benchmark scenario v(\d+)",
        "source_path": "testdata/godot-pilot/baseline-manifest.json",
        "code_pattern": r'"benchmark_scenario_version"\s*:\s*(\d+)',
    },
]


def local_documentation_link_target(raw: str) -> str:
    """Extract local documentation link target path, excluding anchors and external schemes."""
    target = raw.split("#", 1)[0].strip()
    if not target or "://" in target or target.startswith("mailto:"):
        return ""
    if target.startswith("<") and target.endswith(">"):
        target = target[1:-1]
    return Path(target).as_posix()


def documentation_link_problems(repo_root: Path, relative: str, text: str) -> list[str]:
    """Inspect Markdown text for broken relative local links."""
    problems: list[str] = []
    for match in MARKDOWN_LINK_PATTERN.finditer(text):
        raw_target = match.group(1)
        target = local_documentation_link_target(raw_target)
        if not target:
            continue
        absolute = (repo_root / relative).parent / target
        if not absolute.exists():
            problems.append(
                f'{relative} has broken local link "{raw_target}": {target} does not exist'
            )
    return problems


def strip_historical_markdown_sections(text: str) -> str:
    """Strip historical markdown sections beneath headings indicating historical context."""
    lines = text.split("\n")
    output: list[str] = []
    skip_level = 0
    for line in lines:
        trimmed = line.lstrip(" ")
        count = 0
        while count < len(trimmed) and trimmed[count] == "#":
            count += 1
        if count > 0 and count < len(trimmed) and trimmed[count] == " ":
            level = count
            heading = trimmed[count + 1 :].strip()
            if skip_level > 0 and level <= skip_level:
                skip_level = 0
            lower = heading.lower()
            if "historical" in lower or "历史" in heading:
                skip_level = level
                continue
        if skip_level == 0:
            output.append(line)
    return "\n".join(output)


def normalize_documentation_command(text: str) -> str:
    """Normalize command text by removing comments and placeholder arguments."""
    if " #" in text:
        text = text.split(" #", 1)[0]
    fields = text.split()
    for index in range(len(fields) - 1):
        if fields[index] == "--name":
            fields[index + 1] = "<localized-name>"
    return " ".join(fields)


def is_documentation_command(text: str) -> bool:
    """Determine whether text represents an executable documentation command."""
    prefixes = [
        "$openspec-",
        "./scripts/",
        "GATES_",
        "VISUAL_OUT=",
        "corepack ",
        "gh ",
        "git ",
        "go ",
        "make ",
        "node ",
        "npm ",
        "npx ",
        "openspec ",
        "scripts/",
    ]
    return any(text.startswith(p) for p in prefixes)


def doc_command_claims(text: str) -> list[str]:
    """Extract normalized documentation commands from code fences and inline blocks."""
    text = strip_historical_markdown_sections(text)
    commands: list[str] = []
    in_fence = False
    for line in text.split("\n"):
        trimmed = line.strip()
        if trimmed.startswith("```"):
            in_fence = not in_fence
            continue
        if in_fence and is_documentation_command(trimmed):
            commands.append(normalize_documentation_command(trimmed))
        for match in INLINE_CODE_PATTERN.finditer(line):
            candidate = match.group(1).strip()
            if is_documentation_command(candidate):
                commands.append(normalize_documentation_command(candidate))
    return sorted(set(commands))


def normalize_localized_documentation_path(path: str) -> str:
    """Normalize Chinese localized documentation paths to their canonical form."""
    if path.endswith(".zh.md"):
        return path[:-6] + ".md"
    return path


def is_repository_path_claim(candidate: str) -> bool:
    """Check if candidate string represents a known repository path."""
    if not candidate or "://" in candidate:
        return False
    prefixes = [
        "apps/",
        "docs/",
        "openspec/",
        "packages/",
        "scripts/",
        "testdata/",
        ".codex/",
        ".claude/",
        ".github/",
    ]
    if any(candidate.startswith(p) for p in prefixes):
        return True
    exact = [
        "AGENTS.md",
        "CLAUDE.md",
        "Makefile",
        "README.md",
        "README.zh.md",
        "go.work",
    ]
    return candidate in exact


def doc_repo_path_claims(text: str) -> list[str]:
    """Extract referenced repository paths from inline code spans."""
    text = strip_historical_markdown_sections(text)
    claims: list[str] = []
    for match in INLINE_CODE_PATTERN.finditer(text):
        for field in match.group(1).split():
            candidate = field.strip("'\"(),:;[]")
            if candidate.startswith("./"):
                candidate = candidate[2:]
            if is_repository_path_claim(candidate):
                claims.append(normalize_localized_documentation_path(candidate))
    return sorted(set(claims))


def doc_local_link_claims(text: str) -> list[str]:
    """Extract local markdown link target claims."""
    text = strip_historical_markdown_sections(text)
    claims: list[str] = []
    for match in MARKDOWN_LINK_PATTERN.finditer(text):
        target = local_documentation_link_target(match.group(1))
        if target:
            claims.append(normalize_localized_documentation_path(target))
    return sorted(set(claims))


def current_documentation_version_patterns(mapping: dict[str, Any]) -> list[str]:
    """Return version matching regex patterns for a given baseline mapping."""
    patterns = [mapping["doc_pattern"]]
    if mapping["name"] == "benchmark scenario":
        patterns.append(r"benchmark scenario 为 v(\d+)")
    return patterns


def doc_version_claims(text: str) -> list[str]:
    """Extract contract version claims matching baseline patterns."""
    text = strip_historical_markdown_sections(text)
    claims: list[str] = []
    for mapping in BASELINE_VERSION_MAPPINGS:
        for pattern in current_documentation_version_patterns(mapping):
            for match in re.finditer(pattern, text):
                claims.append(f"{mapping['name']}=v{match.group(1)}")
    return sorted(set(claims))


def validate_documentation_semantic_pair(
    doc_id: str,
    english_path: str,
    chinese_path: str,
    english: str,
    chinese: str,
) -> list[str]:
    """Validate that English and Chinese documentation share identical semantic claims."""
    checks = [
        ("command", doc_command_claims),
        ("repository path", doc_repo_path_claims),
        ("local link", doc_local_link_claims),
        ("version", doc_version_claims),
    ]
    problems: list[str] = []
    for name, extract in checks:
        en_claims = extract(english)
        zh_claims = extract(chinese)
        if en_claims != zh_claims:
            problems.append(
                f"{doc_id} {name} claims differ between {english_path} and {chinese_path}:\n"
                f"English: {en_claims}\n"
                f"Chinese: {zh_claims}"
            )
    return problems


def resolve_baseline_constant(source_text: str, code_pattern: str) -> str:
    """Extract constant value, resolving indirect constant definitions up to 4 hops."""
    match = re.search(code_pattern, source_text)
    if not match:
        raise ValueError(f"Pattern {code_pattern!r} did not match source text")

    val = match.group(1).strip()
    max_hops = 4
    for _ in range(max_hops):
        if val.isdigit():
            return val
        indirect_pattern = (
            rf"(?m)^\s*(?:const\s+)?{re.escape(val)}\s+(?:uint32\s*=\s*|\s*=\s*)(\w+)"
        )
        next_match = re.search(indirect_pattern, source_text)
        if not next_match:
            next_match = re.search(
                rf"\b{re.escape(val)}\s+uint32\s*=\s*(\w+)", source_text
            )
            if not next_match:
                raise ValueError(f"Indirect constant {val} not found in source text")
        val = next_match.group(1).strip()

    if not val.isdigit():
        raise ValueError(
            f"Constant {val} could not be resolved to digits within {max_hops} hops"
        )
    return val


def contains_han_char(text: str) -> bool:
    """Check if character sequence contains any CJK Han character."""
    for char in text:
        cp = ord(char)
        if (
            0x4E00 <= cp <= 0x9FFF
            or 0x3400 <= cp <= 0x4DBF
            or 0x20000 <= cp <= 0x2A6DF
            or 0x2A700 <= cp <= 0x2B73F
            or 0x2B740 <= cp <= 0x2B81F
            or 0x2B820 <= cp <= 0x2CEAF
            or 0xF900 <= cp <= 0xFAFF
            or 0x2F800 <= cp <= 0x2FA1F
        ):
            return True
    return False


def remove_explicit_localized_literals(line: str) -> str:
    """Strip localized(...) string wrapper literals from code prose."""
    marker = 'localized("'
    while True:
        start = line.find(marker)
        if start < 0:
            return line
        rest = line[start + len(marker) :]
        end = rest.find('")')
        if end < 0:
            return line
        line = line[:start] + rest[end + 2 :]


def non_english_markdown_prose_lines(text: str) -> list[str]:
    """Scan markdown for lines containing non-English Han prose outside code fences and literals."""
    findings: list[str] = []
    in_fence = False
    for line_number, line in enumerate(text.split("\n"), 1):
        trimmed = line.strip()
        if trimmed.startswith("```") or trimmed.startswith("~~~"):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        prose = INLINE_CODE_PATTERN.sub("", line)
        prose = remove_explicit_localized_literals(prose)
        if contains_han_char(prose):
            findings.append(f"line {line_number}: {trimmed}")
    return findings


def validate_visual_evidence_route(
    path: str,
    pilot: bool = False,
    update: bool = False,
    has_handoff: bool = False,
) -> str | None:
    """Validate visual artifact destination path against routing and handoff policies."""
    norm = Path(path).as_posix()
    tracked = "testdata/visual-golden/"
    if norm.startswith(tracked + "godot/"):
        return "renderer-specific tracked visual classes are forbidden"
    if pilot and norm.startswith(tracked):
        return "pilot evidence must stay outside tracked visual baselines"
    if pilot and not norm.startswith("build/visual/godot-pilot/"):
        return "Godot pilot evidence must use the dedicated build output"
    if update and norm.startswith(tracked) and not has_handoff:
        return "tracked producer update requires an approved handoff"
    return None
