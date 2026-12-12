---
doc_id: limitations-guide
doc_revision: 2026-12-12.2
language: en
counterpart: limitations.zh.md
---
# Current limits

[简体中文](limitations.zh.md)

- **Platforms.** The default graphical client runs on macOS. The Linux amd64 build is a headless server. The Godot desktop client remains an optional [pilot](progress.md).
- **Desktop interactions.** The default desktop client can place doors and beds. Its [input handler](../../packages/client/cmd/mornlea/app/app_input.go) does not yet support opening doors, sleeping, moving water with buckets or placing torches.
- **Multiplayer.** The [LAN server](lan-server.md) accepts up to eight players. It provides no authentication, encryption or server browser. A connection requires an explicit address and a compatible [protocol](compatibility.md).
- **Worlds.** Existing chunks keep their stored content. Changing the seed does not regenerate an existing world. Restoring an older build can require the pre-upgrade backup.
- **Companions.** The [optional service](configuration.md) runs independently on the server host. Up to four companions share a world. The service cannot write directly to the world.
- **Rendering.** [Visual comparisons](visual-verification.md) cover specific world and UI cases. Motion clips require human review. GPU images require a working graphics backend.
