"""Documentation manifest, bilingual pair synchronization, markdown link, and governance policy audits."""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

import yaml

from audit.common import get_repo_root, run_cmd
from audit.doc_architecture import (
    GODOT_PROJECT_ROOT as GODOT_PROJECT_ROOT,
    GODOT_RUST_CRATE_ROOT as GODOT_RUST_CRATE_ROOT,
    GRANDFATHERED_GO_REALTIME_PACKAGES as GRANDFATHERED_GO_REALTIME_PACKAGES,
    PILOT_BOOTSTRAP_GDSCRIPT as PILOT_BOOTSTRAP_GDSCRIPT,
    PILOT_GO_CLIENT_CORE_PACKAGE as PILOT_GO_CLIENT_CORE_PACKAGE,
    architecture_engine_access_from_texts as architecture_engine_access_from_texts,
    architecture_gdscript_violations as architecture_gdscript_violations,
    architecture_go_host_boundary_from_imports as architecture_go_host_boundary_from_imports,
    architecture_godot_engine_access_violations as architecture_godot_engine_access_violations,
    architecture_realtime_growth_violations as architecture_realtime_growth_violations,
    is_go_realtime_import as is_go_realtime_import,
    package_owns_go_realtime as package_owns_go_realtime,
)
from audit.doc_claims import (
    BASELINE_VERSION_MAPPINGS as BASELINE_VERSION_MAPPINGS,
    INLINE_CODE_PATTERN as INLINE_CODE_PATTERN,
    MARKDOWN_LINK_PATTERN as MARKDOWN_LINK_PATTERN,
    contains_han_char as contains_han_char,
    current_documentation_version_patterns as current_documentation_version_patterns,
    doc_command_claims as doc_command_claims,
    doc_local_link_claims as doc_local_link_claims,
    doc_repo_path_claims as doc_repo_path_claims,
    doc_version_claims as doc_version_claims,
    documentation_link_problems as documentation_link_problems,
    is_documentation_command as is_documentation_command,
    is_repository_path_claim as is_repository_path_claim,
    local_documentation_link_target as local_documentation_link_target,
    non_english_markdown_prose_lines as non_english_markdown_prose_lines,
    normalize_documentation_command as normalize_documentation_command,
    normalize_localized_documentation_path as normalize_localized_documentation_path,
    remove_explicit_localized_literals as remove_explicit_localized_literals,
    resolve_baseline_constant as resolve_baseline_constant,
    strip_historical_markdown_sections as strip_historical_markdown_sections,
    validate_documentation_semantic_pair as validate_documentation_semantic_pair,
    validate_visual_evidence_route as validate_visual_evidence_route,
)

DOCUMENTATION_MANIFEST_PATH = "docs/documentation-manifest.json"

DOCUMENTATION_CLASSIFICATIONS = {
    "bilingual",
    "generated",
    "historical",
    "legacy",
    "license",
    "machine",
    "plan",
}


def is_english_canonical_markdown(path: str) -> bool:
    """Check if path is a canonical English markdown path (ends with .md and no language suffix)."""
    return (
        path.endswith(".md")
        and not path.endswith(".zh.md")
        and not path.endswith(".en.md")
    )


def read_documentation_manifest(repo_root: Path | None = None) -> dict[str, Any]:
    """Read and decode documentation manifest from repository root."""
    if repo_root is None:
        repo_root = get_repo_root()
    path = repo_root / DOCUMENTATION_MANIFEST_PATH
    if not path.is_file():
        fallback = repo_root / "docs" / "manifest.json"
        if fallback.is_file():
            path = fallback
    data = path.read_text(encoding="utf-8")
    return json.loads(data)


def current_governed_markdown(repo_root: Path | None = None) -> list[str]:
    """Enumerate all markdown files governed by the documentation manifest."""
    if repo_root is None:
        repo_root = get_repo_root()
    current: list[str] = []
    for entry in repo_root.iterdir():
        if entry.is_file() and entry.name.endswith(".md"):
            current.append(entry.name)

    current.extend(
        page.relative_to(repo_root).as_posix()
        for page in (repo_root / "instructions").rglob("*.md")
        if page.is_file()
    )

    current.extend(
        page.relative_to(repo_root).as_posix()
        for page in (repo_root / GODOT_PROJECT_ROOT).glob("README*.md")
        if page.is_file()
    )

    docs_root = repo_root / "docs"
    if docs_root.is_dir():
        for dirpath, dirnames, filenames in os.walk(docs_root):
            if "superpowers" in dirnames:
                dirnames.remove("superpowers")
            for filename in filenames:
                if filename.endswith(".md"):
                    rel = Path(dirpath, filename).relative_to(repo_root).as_posix()
                    current.append(rel)

    visual_root = repo_root / "testdata" / "visual-golden"
    if visual_root.is_dir():
        for entry in visual_root.iterdir():
            if entry.is_file() and entry.name.endswith(".md"):
                current.append(f"testdata/visual-golden/{entry.name}")

    current.sort()
    return current


def validate_documentation_manifest_shape(
    manifest: dict[str, Any], current: list[str]
) -> list[str]:
    """Validate documentation manifest schema and coverage against governed markdown files."""
    problems: list[str] = []
    if manifest.get("schema_version") != 1:
        problems.append(
            f"documentation manifest schema_version = {manifest.get('schema_version')}, want 1"
        )

    classified: dict[str, str] = {}
    ids: set[str] = set()

    for index, entry in enumerate(manifest.get("documents", [])):
        doc_id = entry.get("id", "")
        if not doc_id:
            problems.append(f"documents[{index}] has an empty id")
        elif doc_id in ids:
            problems.append(f'duplicate document id "{doc_id}"')
        ids.add(doc_id)

        classification = entry.get("classification", "")
        if classification not in DOCUMENTATION_CLASSIFICATIONS:
            problems.append(
                f'document "{doc_id}" has unknown classification "{classification}"'
            )

        paths = entry.get("paths", [])
        if not paths:
            problems.append(f'document "{doc_id}" has no current paths')

        english_path = entry.get("english_path", "")
        chinese_path = entry.get("chinese_path", "")
        revision = entry.get("revision", "")

        if classification == "bilingual":
            if not english_path or not chinese_path or not revision:
                problems.append(
                    f'bilingual document "{doc_id}" must declare english_path, chinese_path, and revision'
                )
            if english_path and not is_english_canonical_markdown(english_path):
                problems.append(
                    f'bilingual document "{doc_id}" English path "{english_path}" must be an unsuffixed *.md path'
                )
            if chinese_path and not chinese_path.endswith(".zh.md"):
                problems.append(
                    f'bilingual document "{doc_id}" Chinese path "{chinese_path}" must use the *.zh.md suffix'
                )

        if classification == "legacy" and (english_path or chinese_path or revision):
            problems.append(
                f'legacy document "{doc_id}" must not declare bilingual path or revision metadata'
            )

        for raw_path in paths:
            path = Path(raw_path).as_posix()
            if path == "." or path.startswith("../") or Path(raw_path).is_absolute():
                problems.append(
                    f'document "{doc_id}" has invalid repository-relative path "{path}"'
                )
                continue
            if path.endswith(".en.md"):
                problems.append(
                    f'English-suffixed documentation path "{path}" is forbidden'
                )
            if path in classified:
                previous = classified[path]
                problems.append(
                    f'document path "{path}" is classified by both "{previous}" and "{doc_id}"'
                )
                continue
            classified[path] = doc_id

    for path in current:
        if path not in classified:
            problems.append(
                f'current Markdown document "{path}" is not classified in {DOCUMENTATION_MANIFEST_PATH}'
            )

    for path, doc_id in classified.items():
        if path not in current:
            problems.append(
                f'document "{doc_id}" classifies "{path}", which is outside the current governed Markdown set'
            )

    return problems


def verify_doc_manifest(repo_root: Path | None = None) -> list[str]:
    """Read documentation manifest, validate its structure, and verify that all classified files exist on disk."""
    if repo_root is None:
        repo_root = get_repo_root()
    manifest = read_documentation_manifest(repo_root)
    current = current_governed_markdown(repo_root)
    problems = validate_documentation_manifest_shape(manifest, current)

    for entry in manifest.get("documents", []):
        for path in entry.get("paths", []):
            norm_path = Path(path).as_posix()
            full_path = repo_root / norm_path
            if not full_path.is_file():
                problems.append(
                    f'classified document path "{norm_path}" must exist as a file'
                )

    return problems


def changed_repository_paths(repo_root: Path | None = None) -> set[str]:
    """Enumerate modified and untracked repository paths relative to root."""
    if repo_root is None:
        repo_root = get_repo_root()
    changed: set[str] = set()
    base = os.environ.get("MORNLEA_VALIDATION_BASE", "HEAD")
    for args in [
        ["diff", "--name-only", base, "--"],
        ["ls-files", "--others", "--exclude-standard"],
    ]:
        proc = run_cmd(["git", *args], cwd=repo_root)
        if proc.returncode == 0:
            for line in proc.stdout.strip().splitlines():
                line = line.strip()
                if line:
                    changed.add(Path(line).as_posix())
    return changed


def legacy_documentation_change_problems(
    manifest: dict[str, Any], changed: set[str] | dict[str, bool]
) -> list[str]:
    """Check that legacy documents in manifest have not changed without migrating to bilingual pairs."""
    problems: list[str] = []
    for entry in manifest.get("documents", []):
        if entry.get("classification") != "legacy":
            continue
        doc_id = entry.get("id", "")
        for path in entry.get("paths", []):
            is_changed = (
                changed.get(path, False)
                if isinstance(changed, dict)
                else (path in changed)
            )
            if is_changed:
                problems.append(
                    f'legacy document "{doc_id}" at {path} changed and must migrate to an English *.md and Chinese *.zh.md pair'
                )
    problems.sort()
    return problems


def read_documentation_front_matter(
    repo_root: Path, relative: str
) -> tuple[dict[str, Any], list[str]]:
    """Read and parse YAML front matter from a markdown file."""
    path = repo_root / relative
    if not path.is_file():
        return {}, [f"read {relative}: file does not exist"]
    text = path.read_text(encoding="utf-8")
    if not text.startswith("---\n"):
        return {}, [f"{relative} has no YAML front matter"]
    rest = text[4:]
    end = rest.find("\n---\n")
    if end < 0:
        return {}, [f"{relative} has unterminated YAML front matter"]
    try:
        data = yaml.safe_load(rest[:end])
        if not isinstance(data, dict):
            return {}, [f"decode {relative} front matter: invalid format"]
        return data, []
    except Exception as exc:
        return {}, [f"decode {relative} front matter: {exc}"]


def resolved_counterpart(owner_path: str, counterpart: str) -> str:
    """Resolve counterpart path relative to owner documentation path."""
    if not counterpart:
        return ""
    if "/" in counterpart:
        return Path(counterpart).as_posix()
    parent = Path(owner_path).parent
    if parent == Path("."):
        return counterpart
    return (parent / counterpart).as_posix()


def validate_documentation_pair(repo_root: Path, entry: dict[str, Any]) -> list[str]:
    """Validate bilingual documentation pair consistency and front matter attributes."""
    problems: list[str] = []
    english_path = entry.get("english_path", "")
    chinese_path = entry.get("chinese_path", "")

    if not is_english_canonical_markdown(english_path):
        problems.append(
            f"{english_path} must be an unsuffixed *.md English canonical path"
        )
    if not chinese_path.endswith(".zh.md"):
        problems.append(
            f"{chinese_path} must use the *.zh.md Chinese counterpart suffix"
        )

    if entry.get("id") == "root-readme":
        for rel in [english_path, chinese_path]:
            if not (repo_root / rel).is_file():
                problems.append(f"read {rel}: file does not exist")
        return problems

    english_meta, english_problems = read_documentation_front_matter(
        repo_root, english_path
    )
    chinese_meta, chinese_problems = read_documentation_front_matter(
        repo_root, chinese_path
    )
    metadata_problems = [*english_problems, *chinese_problems]
    problems.extend(metadata_problems)
    if metadata_problems:
        return problems

    for path, meta in [(english_path, english_meta), (chinese_path, chinese_meta)]:
        if meta.get("doc_id") != entry.get("id"):
            problems.append(
                f'{path} doc_id = "{meta.get("doc_id")}", want "{entry.get("id")}"'
            )
        if meta.get("doc_revision") != entry.get("revision"):
            problems.append(
                f'{path} doc_revision = "{meta.get("doc_revision")}", want "{entry.get("revision")}"'
            )

    if english_meta.get("language") != "en":
        problems.append(
            f'{english_path} language = "{english_meta.get("language")}", want en'
        )
    if chinese_meta.get("language") != "zh-CN":
        problems.append(
            f'{chinese_path} language = "{chinese_meta.get("language")}", want zh-CN'
        )

    if (
        resolved_counterpart(english_path, english_meta.get("counterpart", ""))
        != chinese_path
    ):
        problems.append(
            f'{english_path} counterpart = "{english_meta.get("counterpart")}", want "{chinese_path}"'
        )
    if (
        resolved_counterpart(chinese_path, chinese_meta.get("counterpart", ""))
        != english_path
    ):
        problems.append(
            f'{chinese_path} counterpart = "{chinese_meta.get("counterpart")}", want "{english_path}"'
        )

    return problems


def verify_doc_pairs(repo_root: Path | None = None) -> list[str]:
    """Verify that all completed bilingual documentation pairs in manifest are synchronized."""
    if repo_root is None:
        repo_root = get_repo_root()
    manifest = read_documentation_manifest(repo_root)
    problems: list[str] = []
    for entry in manifest.get("documents", []):
        if entry.get("classification") != "bilingual":
            continue
        english_path = entry.get("english_path", "")
        chinese_path = entry.get("chinese_path", "")
        paths = entry.get("paths", [])
        if english_path in paths and chinese_path in paths:
            problems.extend(validate_documentation_pair(repo_root, entry))
    return problems


def active_openspec_markdown(repo_root: Path | None = None) -> list[str]:
    """Enumerate active OpenSpec markdown files, skipping only the frozen top-level archive directory."""
    if repo_root is None:
        repo_root = get_repo_root()
    changes_root = repo_root / "openspec" / "changes"
    archive_root = changes_root / "archive"
    paths: list[str] = []
    if changes_root.is_dir():
        for dirpath, _dirnames, filenames in os.walk(changes_root):
            curr_dir = Path(dirpath)
            if curr_dir == archive_root or archive_root in curr_dir.parents:
                continue
            for filename in filenames:
                if filename.endswith(".md"):
                    rel = (curr_dir / filename).relative_to(repo_root).as_posix()
                    paths.append(rel)
    paths.sort()
    return paths


def current_normative_documentation(repo_root: Path | None = None) -> list[str]:
    """Enumerate machine-readable and completed bilingual normative documents."""
    if repo_root is None:
        repo_root = get_repo_root()
    manifest = read_documentation_manifest(repo_root)
    paths: list[str] = []
    for entry in manifest.get("documents", []):
        classification = entry.get("classification")
        if classification == "machine":
            paths.extend(entry.get("paths", []))
        elif classification == "bilingual":
            en = entry.get("english_path", "")
            zh = entry.get("chinese_path", "")
            entry_paths = entry.get("paths", [])
            if en in entry_paths and zh in entry_paths:
                paths.extend([en, zh])
    return sorted(set(paths))


def documentation_link_scope(repo_root: Path | None = None) -> list[str]:
    """Enumerate Markdown files whose local links must resolve."""
    if repo_root is None:
        repo_root = get_repo_root()
    paths = [
        *current_normative_documentation(repo_root),
        *active_openspec_markdown(repo_root),
    ]
    return sorted(set(paths))


def verify_markdown_links(repo_root: Path | None = None) -> list[str]:
    """Verify that all relative markdown links in scope resolve to valid repository paths."""
    if repo_root is None:
        repo_root = get_repo_root()
    scope = documentation_link_scope(repo_root)
    problems: list[str] = []
    for rel in scope:
        text = (repo_root / rel).read_text(encoding="utf-8")
        problems.extend(documentation_link_problems(repo_root, rel, text))
    return problems
