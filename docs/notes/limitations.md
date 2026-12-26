---
doc_id: limitations-guide
doc_revision: 2026-12-26.1
language: en
counterpart: limitations.zh.md
---
# Current limits

[简体中文](limitations.zh.md)

- **Platforms.** The Godot desktop client (`apps/mornlea-godot/`) targets macOS, Windows, and Linux desktop only and currently runs in CPU-only software rendering mode. The Rust headless server (`packages/engine/crates/server`) currently accepts loopback addresses only. See [development status](progress.md).
- **Desktop interactions.** Desktop client interaction coverage is still being expanded across the Godot features. Some survival actions (such as opening doors, sleeping, moving water with buckets, or placing torches) are not yet wired into every desktop input path.
- **Multiplayer.** The [LAN server](lan-server.md) accepts up to eight players. It provides no authentication, encryption or server browser. A connection requires an explicit address and a compatible [protocol](compatibility.md).
- **Worlds.** Existing chunks keep their stored content. Changing the seed does not regenerate an existing world. Restoring an older build can require the pre-upgrade backup.
- **Companions.** The [optional service](configuration.md) runs independently on the server host. Up to four companions share a world. The service cannot write directly to the world.
- **Rendering.** [Visual comparisons](visual-verification.md) cover specific world and UI cases. Motion clips require human review. GPU images require a working graphics backend.
