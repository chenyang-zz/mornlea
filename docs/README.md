# Mornlea documentation

All documentation describes shipped behavior in single-source English Markdown.

## Architecture and contracts

- [Architecture](architecture.md) explains the Rust workspace, server authority, Godot host, ten semantic families, companion agent boundary, and C ABI.
- [Crate layers](layers.md) defines the workspace layer rules enforced by `tools/layers.json` and `tools/check_layers.py`.
- [Compatibility](compatibility.md) documents the unversioned wire protocol, Rust save records, engine C ABI, atomic backup and restore, and Pastelcraft asset sync.
- [Status and limitations](status.md) summarizes shipped capabilities, current limits, and open items, including the Horizon parity gap tracker in [Issue #104](https://github.com/chenyang-zz/mornlea/issues/104).

## Playing and operating

- [Gameplay](gameplay.md) covers controls, crafting recipes, survival mechanics, combat, and companion chat commands.
- [Configuration](configuration.md) documents `config.json` for `mornlea-server` and `config.example.yaml` for the optional companion agent.
- [Server](server.md) explains how to run `mornlea-server --serve`, use CLI flags, and run backup and restore workflows.
- [Texture packs](texture-packs.md) describes texture pack format v1, alpha channel rules, and the Pastelcraft asset pipeline.
- [Godot desktop client](../godot/README.md) explains the CPU-only runtime target, opening the project, joining a server, Linux x86_64 exports, and asset checks.

## Contributing

- [Testing and checks](testing.md) lists targeted test commands, `.githooks/pre-commit`, static checkers, HUD presentation fixtures, CPU pixel checks, and the Rust worktree cache.
- [Contributor rules](../AGENTS.md) defines repository standards, Horizon inspection rules, and verification boundaries.
