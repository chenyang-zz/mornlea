"""Behavior tests for tools/check_docs.py."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TOOLS_DIR = REPO_ROOT / "tools"
sys.path.insert(0, str(TOOLS_DIR))
import check_docs


class CheckDocsTests(unittest.TestCase):
    def test_valid_links_external_urls_and_code_blocks_are_accepted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs" / "notes").mkdir(parents=True)
            (root / "docs" / "notes" / "guide.md").write_text(
                "# Guide\n", encoding="utf-8"
            )
            (root / "docs" / "my file.txt").write_text("ok\n", encoding="utf-8")
            doc = root / "docs" / "index.md"
            text = (
                "[Guide](notes/guide.md#section)\n"
                '[Title](notes/guide.md "Guide Title")\n'
                "[Angle](<my file.txt>)\n"
                "[Encoded](my%20file.txt?raw=1)\n"
                "[Root](/docs/notes)\n"
                "[Web](https://example.invalid/missing)\n"
                "[Mail](mailto:dev@example.invalid)\n"
                "[Anchor](#local-heading)\n"
                "Inline `[Ignored](missing-inline.md)` and ``[Also](missing.md)``\n"
                "```markdown\n[Fenced](missing-fenced.md)\n```\n"
                "~~~\n[Tilde](missing-tilde.md)\n~~~\n"
            )
            self.assertEqual(check_docs.check_markdown_text(doc, text, root), [])

    def test_broken_relative_and_root_links_are_reported_with_lines(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs").mkdir()
            doc = root / "docs" / "broken.md"
            text = (
                "# Broken\n"
                "[Missing relative](nope.md#sec)\n"
                "[Missing root](/no/such/file.rs)\n"
            )
            doc.write_text(text, encoding="utf-8")
            errors = check_docs.check_markdown_text(doc, text, root)
            self.assertEqual(len(errors), 2)
            self.assertIn("docs/broken.md:2:", errors[0])
            self.assertIn("nope.md", errors[0])
            self.assertIn("docs/broken.md:3:", errors[1])
            self.assertIn("/no/such/file.rs", errors[1])

            res = subprocess.run(
                [sys.executable, str(TOOLS_DIR / "check_docs.py"), str(doc)],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 1)
            self.assertIn("broken link", res.stderr)


if __name__ == "__main__":
    unittest.main()
