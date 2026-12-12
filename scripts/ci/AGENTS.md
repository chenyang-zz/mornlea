# Local validation scripts

## Scope

This directory owns the Git pre-commit hook, platform selection, native artifact verification, tool prerequisites, package inventory and local checks. The Make targets keep their existing names for direct use.

## Boundaries

- Native artifact manifests are candidate-SHA and platform bound. Treat every
  downloaded artifact as untrusted until `verify-native-artifact.sh` completes.
- Manifest paths are repository-relative and must resolve below the explicit
  repository root. Verification must finish before any library copy or native
  dependent command.
- Scripts fail closed on invalid arguments, malformed files, missing tools, and
  I/O failures. Caches and locally built products never substitute for a
  verified candidate artifact.
- Keep platform ownership explicit: Linux server bundles and macOS client
  libraries have different required file sets. Do not add cross-platform
  fallback lookup or rebuild behavior.

## Entry points and validation

- `pre-commit` creates a temporary checkout from the index and checks it with `make local-check`. Keep validation independent of unstaged files.
- `local-check.sh` runs the applicable host checks and routes Godot inputs.
- `platform-id.sh` identifies the host platform.
- `package-native-artifact.sh` writes deterministic manifest v1 files.
- `verify-native-artifact.sh` validates manifest v1 files and stages verified
  dynamic libraries in the engine `deps` directory.
- `run-rust-quality.sh` prepares the locked Agent and sealed previous runtime
  in an owned temporary directory before the unchanged workspace Rust gate.
- Add real-script regression coverage in `packages/audit`; run `bash -n` for
  changed shell scripts and the focused audit test before full local checks.
