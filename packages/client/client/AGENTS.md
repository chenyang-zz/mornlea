# Client mirror and native bridge

`packages/client/client` owns the client mirror, prediction, UI state bridge, and client ABI bridge.

- Treat server snapshots and events as authoritative. Reconcile predictions from newer authority and replay unacknowledged input. Keep gameplay settlement in the server.
- Keep the Rust client ABI layout, Go bridge, header, and ABI version in sync. Validate capacities and overflow on both sides. Do not add a production fallback.
- Close renderers, workers, receivers, and windows on every exit path. Headless capture and benchmarks must not create a window or request audio.
- Reuse application-owned item metadata for UI icons. Keep icon and envelope limits aligned with the bridge schema.

## Focused checks

`go test ./packages/client/client -race -count=1`.
