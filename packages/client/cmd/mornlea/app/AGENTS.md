# Client application

`app` assembles the interactive and headless client, owns its frame loop, and exposes the narrow host interfaces used by sibling command packages.

- Local play uses Memory streams and the same login path as remote play. Do not attach the client directly to authoritative server state or duplicate gameplay rules.
- Keep frame, render, and receive work bounded. Development capture must deliver frames without blocking the frame loop. Keep image encoding outside it.
- Keep application fields private and export only methods used by real consumers. Headless paths must not create a window or request audio.
- Reuse the application item icon catalog. Do not encode icons during a tick or UI document build.
- Route game panel input and drawing through the WebView UI. Preserve input suppression when focus or pointer capture changes.

## Focused checks

`go test ./packages/client/cmd/mornlea/app -race -count=1`.
