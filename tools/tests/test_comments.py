"""Behavior tests for tools/check_comments.py."""

from __future__ import annotations

import subprocess
import sys
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TOOLS_DIR = REPO_ROOT / "tools"
sys.path.insert(0, str(TOOLS_DIR))
import check_comments


class CheckCommentsTests(unittest.TestCase):
    def test_rust_skips_strings_raw_literals_lifetimes_and_parses_nested_blocks(
        self,
    ) -> None:
        src = (
            b"fn f<'a>(x: &'a str) {\n"
            b'    let a = "string // \xe4\xb8\xad\xe6\x96\x87 A-01";\n'
            b'    let b = r#"raw /* \xe4\xb8\xad\xe6\x96\x87 B-02 */"#;\n'
            b'    let c = br"byte // \xe4\xb8\xad\xe6\x96\x87";\n'
            b"    let ch = '\\'';\n"
            b"    let uni = '\xe4\xb8\xad';\n"
            b"    // \xe6\xb3\xa8\xe9\x87\x8a line\n"
            b"    /* outer /* nested B-09 */ tail */\n"
            b"}\n"
        )
        findings = check_comments.scan_bytes("sample.rs", src, "rust")
        self.assertEqual(len(findings), 2)
        self.assertIn("sample.rs:7: Han text:", findings[0])
        self.assertIn("sample.rs:8: task ID B-09:", findings[1])

    def test_python_checks_comments_and_docstrings_but_ignores_strings(self) -> None:
        src = (
            '"""Module doc with \u4e2d\u6587."""\n'
            'TEXT = "string # \u4e2d\u6587 C-12"\n'
            "def f() -> None:\n"
            '    """Function doc C-12."""\n'
            "    # clean UTF-8 SHA-256 CRC-32C B-200\n"
            "    # bad A-01\n"
        ).encode("utf-8")
        findings = check_comments.scan_bytes("sample.py", src, "python")
        joined = "\n".join(findings)
        self.assertIn("sample.py:1: Han text:", joined)
        self.assertIn("sample.py:4: task ID C-12:", joined)
        self.assertIn("sample.py:6: task ID A-01:", joined)
        self.assertEqual(len(findings), 3)

    def test_c_gdscript_and_shell_scanners_handle_language_syntax(self) -> None:
        c_src = (
            'const char *s = "// \u4e2d\u6587";\n// splice \\\n\u4e2d\u6587 F-99\n'
        ).encode("utf-8")
        c_findings = check_comments.scan_bytes("native.c", c_src, "c")
        self.assertEqual(len(c_findings), 2)
        self.assertTrue(all(f.startswith("native.c:3:") for f in c_findings))

        gd_src = (
            'var s = "# \u4e2d\u6587"\n'
            'var t = """\n# \u4e2d\u6587\n"""\n'
            "# \u4e2d\u6587 D-04\n"
        ).encode("utf-8")
        gd_findings = check_comments.scan_bytes("ui.gd", gd_src, "gdscript")
        self.assertEqual(len(gd_findings), 2)
        self.assertTrue(all(f.startswith("ui.gd:5:") for f in gd_findings))

        sh_src = (
            "#!/usr/bin/env bash\n"
            'arr=(a b); echo "${#arr[@]}" "# \u4e2d\u6587"\n'
            "echo '# \u4e2d\u6587'\n"
            "# shell comment E-05 \u4e2d\u6587\n"
        ).encode("utf-8")
        sh_findings = check_comments.scan_bytes("hook.sh", sh_src, "shell")
        self.assertEqual(len(sh_findings), 2)
        self.assertTrue(all(f.startswith("hook.sh:4:") for f in sh_findings))

    def test_cli_accepts_tools_and_pre_commit_hook(self) -> None:
        res = subprocess.run(
            [
                sys.executable,
                str(TOOLS_DIR / "check_comments.py"),
                "tools",
                ".githooks/pre-commit",
            ],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("Comment check passed", res.stdout)


if __name__ == "__main__":
    unittest.main()
