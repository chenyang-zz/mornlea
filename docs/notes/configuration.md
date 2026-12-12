---
doc_id: configuration-guide
doc_revision: 2026-12-12.2
language: en
counterpart: configuration.zh.md
---
# Game configuration

[简体中文](configuration.zh.md)

The client and server read `os.UserConfigDir()/mornlea/config.json` or a file selected with `--config <path>`. A missing default file uses built-in values without creating a file. Invalid JSON or an unknown version stops loading.

## Client settings

```json
{
  "version": 1,
  "audioVolume": 0.7,
  "texturePackPath": "packs/my-pack",
  "windowSize": "1280x720"
}
```

- `audioVolume` ranges from 0 to 1. The [settings screen](../../packages/client/cmd/mornlea/app/app_settings.go) applies saved volume and supported window sizes immediately.
- `texturePackPath` is a single line of at most 1024 UTF-8 bytes. Relative paths start at the configuration directory. An empty path selects the bundled pack. Restart after changing [texture packs](../texture-packs.md).
- `render` controls field of view, mouse sensitivity, view distance and distant terrain. `viewDistance` is file-only and takes effect on restart. `logging` supports a default level and per-module overrides.

## Server and companions

`physics` sets movement constants and `sim` sets gameplay parameters. Match them on [LAN clients](lan-server.md) for consistent prediction. `fluidEnabled` defaults to true and controls water generation. The server ignores window, audio and graphics settings.

An empty or missing `ai.companions` list disables companions. Each of up to four entries uses a unique name and stable UUID. Go connects to a separate loopback service.

```json
{
  "version": 1,
  "ai": {
    "agentService": {
      "endpoint": "http://127.0.0.1:8080",
      "apiKeyEnv": "MORNLEA_AGENT_TOKEN"
    },
    "taskTimeoutMinutes": 10,
    "companions": [
      {
        "id": "550e8400-e29b-41d4-a716-446655440000",
        "name": "阿木",
        "persona": "沉稳、简短地回答。"
      }
    ]
  }
}
```

The Python service uses a [separate YAML file](../../config.example.yaml), one worker and persistent SQLite storage. Keep provider settings there and secrets in the environment. Use the same local token for both processes. Replace the placeholders before running the service.

```bash
export MORNLEA_AGENT_TOKEN='replace-with-random-local-token'
export MORNLEA_PROVIDER_KEY='replace-with-provider-key'
cd packages/agent
uv sync --locked
uv run mornlea-agent serve --config /absolute/path/to/agent.yaml
```

Start the game server after the authenticated `/readyz` check succeeds. The game server does not start or supervise Python.

## Debug panel

`--dev` enables the [F3 panel](../../packages/client/cmd/mornlea/app/debug_panel.go). File settings apply with or without the panel. Select a row with the arrow keys. Enter edits or confirms a value. Esc cancels the edit or closes the panel. In a remote session, server-owned values are read-only.
