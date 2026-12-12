# Simulation package map

This directory contains only this guide. Production state and behavior live in `contract`, `realm`, `entity`, and `runtime`. Shared tunables live in `packages/shared/tuning`.

- `contract` owns immutable cross-package DTOs. `realm` owns world state and the tick mutation. `entity` owns player and mob state and settlement. `runtime` is the only package that composes them.
- Keep dependencies one way. `runtime` may depend on the other simulation packages. `realm` and `contract` must not depend on `entity` or `runtime`. Do not add forwarding code to the parent directory.
- Each tick uses one `realm.Mutation` and commits once at the end. Keep settlement deterministic and atomic on failure.

## Focused checks

`go test ./packages/server/sim/... -race -count=1` and `make archcheck`.
