# TCP transport

`tcp` adapts sockets to the parent network stream interfaces. It must not define packet semantics, framing, or a separate login path.

- Use the shared codec and frame helpers so TCP and Memory obey the same packet contract.
- Keep one read owner and one write owner per stream. Waiting operations must respond to their context cancellation and clear installed deadlines before returning.
- Close partially initialized sockets on errors. Make `Close` idempotent and preserve context cancellation errors.
- This transport has no authentication or encryption and is intended for trusted LAN use.

## Focused checks

`go test ./packages/shared/network/tcp -race -count=1`.
