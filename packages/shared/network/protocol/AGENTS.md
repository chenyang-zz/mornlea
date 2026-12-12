# Network protocol messages

`protocol` owns sealed packet and message types, packet ID registries, and field validation. It does not own wire encoding, sessions, or transports.

- Use the registry accessors for packet IDs. Existing IDs and layouts are compatibility contracts. Append new IDs instead of changing existing ones.
- Validate every play packet for state, type, enum, numeric, and capacity bounds. Memory and wire decoding must use the same validation entry points.
- Keep chunk section validation canonical so the codec can enforce safe allocation bounds.
- Keep protocol tests focused on message shapes, IDs, and validation. Wire goldens and fuzzing belong in `codec`.

## Focused checks

`go test ./packages/shared/network/protocol -race -count=1` and `go test ./packages/shared/network/... -race -count=1`.
