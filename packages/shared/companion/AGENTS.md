# Companion domain

`packages/shared/companion` owns companion identity, dialogue and persona models, planning, task queues, terrain projection, and agent contract JSON. It may depend on `packages/shared/core` and `packages/shared/pathfind`.

- Keep HTTP and MCP serialization aligned with the shared contract schemas.
- Treat `testdata/runtime-migration` as read-only evidence. Optional generated drafts require `RUNTIME_ORACLE_EXPORT_DIR` outside the repository and must never overwrite existing output.
- Keep this package independent of `packages/tools/cmd/runtime-oracle`, server authority, and client rendering.

## Focused checks

`go test ./packages/shared/companion -race -count=1`.
