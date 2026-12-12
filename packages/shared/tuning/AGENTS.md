# Simulation tunables

`packages/shared/tuning` owns `Tunables`, defaults, clamping, and the atomic active snapshot. It is a low-level value package.

- Keep fields aligned with `packages/shared/config` keys and validate values at the tuning boundary.
- Replace the whole immutable snapshot atomically. Readers observe either the old or new value.
- Keep this package independent of server simulation and physics packages. Callers capture active values and pass them into a tick.

## Focused checks

`go test ./packages/shared/tuning -race -count=1` and `go test ./packages/shared/config -race -count=1`.
