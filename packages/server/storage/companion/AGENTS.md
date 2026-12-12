# Companion storage

`companion` owns the `companions.ai` codec, identity and lifecycle persistence, task queues, and stored companion values. File replacement and store orchestration remain in the parent storage package.

- Read supported legacy schemas and write the current schema. Reject future, corrupt, duplicate, unsorted, or oversized records before producing partial output.
- Keep persisted task limits aligned with `packages/shared/companion`. Persist only approved body and task data. Do not store names, task text, or persona.
- Keep versioned fixtures in this package and migrate legacy lifecycle data through the codec migration path.

## Focused checks

`go test ./packages/server/storage/companion -race -count=1` and `go test ./packages/server/storage -run 'CompanionStore|DiskCompanion' -race -count=1`.
