# Client benchmarks

`benchmark` runs fixed headless workloads and writes performance reports. It depends on `app` and must not depend on `capture`.

- Keep world, input, and render workload independent of user configuration. Do not create a window, request audio, or construct WebView state.
- Performance thresholds are informational. Missing samples, dropped samples, identity errors, overflow, and report I/O failures remain hard failures. Preserve atomic report replacement.
- Keep the app consumer interface limited to methods the benchmark uses.

## Focused checks

`go test ./packages/client/cmd/mornlea/benchmark -race -count=1`. Multiplayer integration uses `make test-multiplayer`.
