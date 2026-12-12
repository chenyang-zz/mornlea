# Development capture service

`devcapture` serves screenshots and short recordings from an interactive client through HTTP. `main` wires it to the app capture coordinator.

- Bind only to loopback addresses. Reject non-loopback configuration before listening.
- Keep one capture request outstanding. Frame requests and delivery must not block the app frame loop. Validate recording limits before capturing frames.
- Keep capture errors and HTTP responses stable. Stop the service idempotently and remove its port file.
- Do not depend on the offline `capture` or `benchmark` packages.

## Focused checks

`go test ./packages/client/cmd/mornlea/devcapture -race -count=1`.
