"""Behavior tests for tools/check_layers.py and tools/layers.json."""

from __future__ import annotations

import copy
import json
import subprocess
import sys
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
TOOLS_DIR = REPO_ROOT / "tools"
sys.path.insert(0, str(TOOLS_DIR))
import check_layers


def _pkg(
    name: str,
    deps: list[dict[str, object]] | None = None,
    *,
    manifest: str | None = None,
    lib_name: str | None = None,
) -> dict[str, object]:
    return {
        "name": name,
        "manifest_path": manifest or f"/repo/crates/{name}/Cargo.toml",
        "targets": [
            {
                "name": lib_name or name,
                "src_path": f"/repo/crates/{name}/src/lib.rs",
            }
        ],
        "dependencies": deps or [],
    }


def _clean_workspace() -> list[dict[str, object]]:
    ext = "registry+https://github.com/rust-lang/crates.io-index"
    return [
        _pkg("domain"),
        _pkg("engine", [{"name": "sha2", "source": ext, "kind": None}]),
        _pkg(
            "world",
            [{"name": "domain", "source": None}, {"name": "engine", "source": None}],
        ),
        _pkg(
            "protocol",
            [{"name": "domain", "source": None}, {"name": "zstd", "source": ext}],
        ),
        _pkg(
            "storage",
            [{"name": "domain", "source": None}, {"name": "zstd", "source": ext}],
        ),
        _pkg("client", [{"name": "world", "source": None}]),
        _pkg("server", [{"name": "world", "source": None}]),
        _pkg(
            "godot",
            [
                {"name": "client", "source": None},
                {"name": "godot", "rename": "godot_api", "source": ext},
            ],
        ),
    ]


class CheckLayersTests(unittest.TestCase):
    def setUp(self) -> None:
        self.config = json.loads((TOOLS_DIR / "layers.json").read_text("utf-8"))

    def test_real_workspace_passes_and_lists_all_crates(self) -> None:
        res = subprocess.run(
            [sys.executable, str(TOOLS_DIR / "check_layers.py"), "--list"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        for crate in self.config["crates"]:
            self.assertIn(f"{crate} [", res.stdout)

    def test_production_edges_use_real_names_and_exclude_only_dev(self) -> None:
        pkg = _pkg(
            "godot",
            [
                {
                    "name": "engine",
                    "rename": "math",
                    "kind": "build",
                    "target": "cfg(windows)",
                },
                {"name": "storage", "optional": True, "kind": None},
                {"name": "godot", "rename": "godot_api", "source": "registry+crates"},
                {"name": "server", "kind": "dev"},
            ],
        )
        ws, ext = check_layers.production_dependencies(
            pkg, {"engine", "storage", "server", "godot"}
        )
        self.assertEqual(ws, {"engine", "storage"})
        self.assertEqual(ext, {"godot"})

    def test_rejects_upward_and_tool_layer_dependencies(self) -> None:
        config = copy.deepcopy(self.config)
        config["crates"]["helper"] = {
            "layer": "tool",
            "workspace_deps": ["domain"],
            "external_deps": [],
        }
        packages = _clean_workspace() + [
            _pkg("helper", [{"name": "domain", "source": None}])
        ]
        self.assertEqual(check_layers.validate_metadata(config, packages), [])

        packages[0]["dependencies"].append({"name": "protocol", "source": None})
        packages[5]["dependencies"].append({"name": "helper", "source": None})
        errors = check_layers.validate_metadata(config, packages)
        self.assertTrue(
            any(
                "domain (foundation) cannot depend on protocol (codec)" in e
                for e in errors
            )
        )
        self.assertTrue(
            any("client (runtime) cannot depend on helper (tool)" in e for e in errors)
        )

    def test_rejects_layout_lib_name_required_exact_and_external_violations(
        self,
    ) -> None:
        packages = _clean_workspace()
        packages[0]["manifest_path"] = "/repo/other/domain/Cargo.toml"
        packages[1]["targets"][0]["name"] = "wrong_engine"
        packages[2]["dependencies"] = [{"name": "domain", "source": None}]
        packages[5]["dependencies"] = []
        packages[6]["dependencies"].append(
            {"name": "rand", "source": "registry+crates"}
        )
        packages.append(_pkg("stray"))

        errors = check_layers.validate_metadata(self.config, packages)
        joined = "\n".join(errors)
        self.assertIn("domain: mismatched crate directory", joined)
        self.assertIn("engine: src/lib.rs target 'wrong_engine'", joined)
        self.assertIn("world requires exact production deps (missing: engine)", joined)
        self.assertIn("client must depend on workspace crate world", joined)
        self.assertIn("server cannot depend on external crate rand", joined)
        self.assertIn("unclassified Rust workspace member: stray", joined)


if __name__ == "__main__":
    unittest.main()
