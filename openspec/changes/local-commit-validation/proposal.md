## Why

The maintainer wants local validation before commit, no GitHub Actions, and no project-installed agent skills or slash commands. The last development head also failed to build and treated a benchmark timing observation as a failed report.

## What Changes

- Check the staged paths with an installed Git hook (`scripts/ci/pre-commit`, formatting staged Rust files with `rustfmt` and all staged Python files with the `packages/agent` Ruff lock). Keep full host checks available on demand.
- Keep project rules in directory guides and documentation.
- Restore macOS packaging and the existing informational timing policy. Keep data loss, invalid evidence, and incomplete work fatal.
- Reject self-referential restore paths consistently across installed Python interpreters. (The earlier pinned macOS SDK selection for the embedded Godot Python / Py4Godot build is superseded after Py4Godot removal; Godot now uses pure Rust `godot-rust` nodes in `packages/engine/crates/godot`.)

## Impact

Only developer tooling, audits, release assembly, offline restore validation, and benchmark diagnostics change. No gameplay, save, protocol, ABI, benchmark identity, scheduling, or threshold changes. Existing global tools and unrelated working files remain outside scope.
