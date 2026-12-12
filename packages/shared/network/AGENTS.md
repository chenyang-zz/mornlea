# Network protocol and transports

`packages/shared/network` owns shared stream interfaces, login, endpoints, and Memory transport. `protocol` owns messages and validation, `codec` owns wire bytes and framing, and `tcp` owns sockets.

- Memory and TCP must use the same login, packet validation, and authoritative server path. Do not add a local shortcut.
- Validate packets before encoding and after decoding. Treat sent messages and slices as immutable.
- Preserve frozen packet IDs and layouts. A protocol change needs compatible codecs, login rejection, Memory/TCP parity, and golden or fuzz coverage.
- TCP currently has no authentication or encryption. Describe it only as a trusted-LAN transport.
- Keep dependencies one way and register any new internal package edge in `packages/audit`.

## Focused checks

`go test ./packages/shared/network/... -race -count=1` and `make archcheck`.
