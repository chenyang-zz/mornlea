# Client module guide

This guide covers the Go module in `packages/client/`. More specific ownership is documented in subtree guides.

## Ownership

- `client` owns the client mirror, reversible input prediction, message receipt, and the client C ABI bridge.
- `runtime` owns platform-independent session stepping; `presentation` owns presentation values.
- `render`, `mesh`, `lod`, `assets`, and `audio` prepare CPU-side presentation data. The Rust client owns GPU rendering.
- `cmd/mornlea` assembles the graphical application and its capture and benchmark tools.

## Boundaries

- The server remains the only authority for world and player state. Client predictions never confirm outcomes.
- Client library packages must not import `packages/server`. Server access for local-host assembly belongs in `cmd/mornlea`.
- Only `packages/client/client` touches the client C ABI. Only `packages/shared/nativeabi` touches the engine ABI.
- Keep package dependencies aligned with `packages/audit/audit/dependencies.py`; do not duplicate its allowlist here.
- Do not add a GPU backend to Go or retain borrowed Rust memory after an ABI call.

## Focused checks

- Client library: `go test ./packages/client/client -race -count=1`
- Application subtree: `go test ./packages/client/cmd/mornlea/... -race -count=1`
- Package boundaries: `make archcheck`
- Render and asset changes: `make visual-check`
