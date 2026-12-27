# Configuration

Mornlea uses two independent configuration files: a JSON file for `mornlea-server` and an optional YAML file for the companion agent service in `agent/`.

## Server configuration

By default, `mornlea-server` resolves `<user-config-dir>/mornlea/config.json` in `crates/server/src/runtime/config/resolve.rs`:

- macOS: `~/Library/Application Support/mornlea/config.json`
- Linux: `${XDG_CONFIG_HOME:-$HOME/.config}/mornlea/config.json`
- Windows: `%AppData%\mornlea\config.json`

Pass `--config <path>` to read another file. On Unix, the parent configuration directory must have permissions `0700`.

When no default file exists, the server uses built-in defaults without creating or writing any file. Invalid JSON, a `version` other than `1`, wrong field types, or ambiguous case-insensitive keys stop loading. Unknown keys and clamped numbers log warnings to stderr.

### Server fields

The server freezes these groups on load:

- `physics`: movement constants.
- `sim`: gameplay tuning parameters.
- `fluidEnabled`: boolean controlling water generation, default `true`.
- `logging`: default log level and per-module overrides.
- `ai`: optional companion definitions and local agent connection.

Client-only keys (`audioVolume`, `texturePackPath`, `windowSize`, `render`, and `cameraMode`) are validated when present and ignored by the headless server. The Godot desktop client ignores `texturePackPath` and manages packs under `<user_data_dir>/texturepacks/` (see [texture-packs.md](texture-packs.md)). Keep `physics` and `sim` matched between server and client for consistent prediction.

### Enabling companions in `config.json`

An absent or empty `ai.companions` list disables companions. Up to four companions can be configured, each with a unique case-sensitive `name` and stable UUID `id`:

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
        "name": "Amu",
        "persona": "Calm and concise."
      }
    ]
  }
}
```

`ai.agentService.apiKeyEnv` stores an environment variable name, never the bearer token itself.

## Companion agent configuration

Copy [../config.example.yaml](../config.example.yaml) to a local file such as `config.yaml` and fill in your local values. The strict `v1` schema contains four sections:

- `config_version`: must be `v1`.
- `http`: loopback IP literal `bind` (for example `127.0.0.1`), `port`, `workers: 1` (no other value is accepted), and `bearer_token_env`.
- `storage`: `sqlite_path` pointing to a persistent SQLite file resolved relative to the YAML file. `:memory:`, URI paths, and directories are rejected.
- `provider`: OpenAI-compatible `base_url`, `model`, and `api_key_env`.
- `limits`: `model_calls` (default 3, hard limit 5), `tool_calls` (default 4, hard limit 8), and `timeout_seconds` (default 30, hard limit 60).

Keep credentials in environment variables only. Never store secret values in `config.json`, `config.yaml`, logs, error responses, or SQLite. Use the same bearer token in both processes:

```bash
export MORNLEA_AGENT_TOKEN='replace-with-random-local-token'
export MORNLEA_PROVIDER_KEY='replace-with-provider-key'
cd agent
uv sync --locked
uv run mornlea-agent serve --config /absolute/path/to/config.yaml
```

Wait until the authenticated `/readyz` endpoint reports ready before starting `mornlea-server`. The server does not launch or supervise the Python process.

## Debug panel

Start the client with `--dev` to toggle the `F3` debug panel. Select rows with the arrow keys, press Enter to edit or confirm, and press Esc to cancel or close. In remote TCP sessions, server-owned values are read-only.
