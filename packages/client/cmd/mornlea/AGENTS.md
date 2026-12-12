# Graphical client command

`packages/client/cmd/mornlea` routes local play, remote TCP, visual capture, motion demos, benchmarks, and optional development capture from `main.go`.

- Keep local and remote play on the same login and validation path. Local Memory transport must not bypass server authority.
- Keep subpackage imports one way. `main` may import all four subpackages. `benchmark`, `capture`, and `devcapture` may import `app`. `app` must not import them.
- Capture and benchmark run headless with deterministic configuration. Development capture is an optional loopback service for an interactive client.
- Keep visual coverage in the layer that renders it. World rendering uses capture goldens. WebView UI uses its frontend visual checks.

## Focused checks

`go test ./packages/client/cmd/mornlea -count=1` and `make archcheck`. For a subpackage change, run that package's focused check.
