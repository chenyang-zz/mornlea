## Why

The maintainer wants local validation before commit, no GitHub Actions, and no project-installed agent skills or slash commands. The last development head also failed to build and treated a benchmark timing observation as a failed report.

## What Changes

- Replace both Actions workflows with an installed Git hook and a reproducible local command. Keep the actual native, quality, race, integration, frontend, and relevant Godot checks.
- Remove repository skills and their commands. Keep project rules in AGENTS.md, docs, and OpenSpec.
- Restore macOS packaging and the existing informational timing policy. Keep data loss, invalid evidence, and incomplete work fatal.
- Select the pinned macOS SDK for Godot and reject self-referential restore paths consistently across the installed Python interpreters.

## Impact

Only developer tooling, audits, release assembly, offline restore validation, and benchmark diagnostics change. No gameplay, save, protocol, ABI, benchmark identity, scheduling, or threshold changes. Existing global tools and unrelated working files remain outside scope.
