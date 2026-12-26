## Decisions

Use a Git hook installed in local configuration. A manual checklist could miss commits. Checking the working directory would test unstaged files. Materialize the index tree in an isolated local checkout with its own Git metadata. Keep only dependency and compilation caches reusable. Refuse an existing custom hook path or conflicting hook. A failing command stops the commit. The installer is repeatable.

Choose tests by changed path for routine commits. Keep the full host checks available on demand. Exclude only the native generator exercise from the initial static audit, then run it after the host build. Keep distinct Linux and Darwin native checks. Route Godot checks by changed inputs. Do not invent a cross-platform success or trigger a remote run.

Keep validation rules in the shared project instructions. Remove project-specific skill mirrors and wrappers, with no change to global configuration. Do not change historical evidence.

For benchmark input admission use the original bounded run context. Keep the scheduled 50 ms observation, queue depth and receipt split. An advanced tick, missing schedule, rejected sequence, incomplete sample set or real overflow still fails. No versioned interface changes.

## Reversal

Each repair is independently reversible. Restore the previous hook setting before removing the local entry point. Recover project configuration from its prior commit if needed. Never restore unrelated deletions during rollback.

The real probe uses Host.Pause before publishing the signal and Host.Resume after receipt handling and admission. A slow collection can miss a ticker event, but it cannot silently consume a simulation step without its inputs. The host and the default product scheduler are unchanged.

The pre-commit formatter (`scripts/ci/pre-commit`) formats staged Rust sources with `rustfmt` and all staged Python files with the `packages/agent` Ruff lock (`uv run --locked --only-dev --project packages/agent ruff format`). Following removal of Py4Godot and embedded CPython from `apps/mornlea-godot`, the earlier pinned macOS SDK selection for the embedded Godot Python build is superseded; Godot native validation covers the pure-Rust `godot-rust` extension (`packages/engine/crates/godot`) while retaining only `app/bootstrap/{bootstrap,setup_required}.gd` as production GDScript. The temporary Git checkout uses a child of the actual parent commit, so Git cleanliness assertions still work. Pass the parent to change-sensitive documentation checks and to the Godot path filter. Native audit tests follow the verified host build.
