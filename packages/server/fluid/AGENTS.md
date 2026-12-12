# Fluid simulation

`packages/server/fluid` owns bounded fluid scheduling and the Go wrapper for Rust fluid kernels. Tunables come from the caller.

- Route production evaluation and rescans through `packages/shared/nativeabi`. Do not add a Go fallback.
- Keep Go and Rust input layouts in sync and validate coordinates before narrowing values. A layout change requires matching versioned layouts and cross-language coverage.
- Preserve deterministic scheduling, bounded work, and differential checks against the frozen test oracle.

## Focused checks

`go test ./packages/server/fluid -race -count=1` and `go test ./packages/server/sim/realm -run TestRescanDifferential -race -count=1`. For Rust kernel changes, run `make rust`.
