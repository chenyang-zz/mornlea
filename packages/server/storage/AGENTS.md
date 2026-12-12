# Server storage

`packages/server/storage` owns disk and memory stores, world metadata, backup, locks, and store assembly. Format codecs live in the `chunk`, `player`, `companion`, `hostile`, and `passive` subpackages. `region` owns region format primitives.

- Keep package dependencies one way. Domain packages must not import the root storage package. Keep network DTO conversion in the server layer.
- Read only supported older formats and write the current format. Reject future schemas and malformed or oversized data before allocating. Keep each domain's versioned golden in its own package.
- Preserve atomic file replacement and report whether a failed operation committed. `Close` must stop new work, release resources, and report close errors.
- Keep backup copies serialized with region commits so backups contain complete committed files.

## Focused checks

`go test ./packages/server/storage -race -count=1`, `go test ./packages/server/storage/... -race -count=1`, and `make archcheck`.
