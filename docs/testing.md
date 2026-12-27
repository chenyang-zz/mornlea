# Testing and local checks

Never run full workspace test suites. Do not run `cargo test --workspace`, unscoped `pytest`, or repository-wide test wrappers. Select the affected crate, test file, or test case explicitly.

## Targeted checks

Run commands from the repository root. Preview which checks cover your current working tree with `python3 tools/check_changed.py --dry-run`.

| Scope | Command |
| --- | --- |
| Staged formatting and whitespace (no tests) | `.githooks/pre-commit` |
| Crate layer dependencies | `python3 tools/check_layers.py` |
| Source comment language and task IDs | `python3 tools/check_comments.py` |
| Local Markdown links | `python3 tools/check_docs.py` |
| Source file line limit and module layout | `python3 tools/check_source.py` |
| Preview targeted checks for changes | `python3 tools/check_changed.py --dry-run` |
| Tooling unit tests (single file example) | `python3 -m unittest tools/tests/test_layers.py` |
| Rust numerical engine | `rustup run 1.97.1 cargo test --locked -p engine` |
| Rust protocol crate | `rustup run 1.97.1 cargo test --locked -p protocol` |
| Rust storage codecs | `rustup run 1.97.1 cargo test --locked -p storage` |
| Rust Godot extension crate | `rustup run 1.97.1 cargo test --locked -p godot@0.1.0` |
| Server contract integration test | `rustup run 1.97.1 cargo test --locked -p server --test server_contract` |
| Server persistence failure test | `rustup run 1.97.1 cargo test --locked -p server --test persistence_failure` |
| Workspace runtime corpus test | `rustup run 1.97.1 cargo test --locked --test runtime_corpus` |
| Companion agent unit test | `cd agent && uv run --locked pytest tests/test_planner.py` |
| Rust and Python companion process contract | `MORNLEA_AGENT_PYTHON="$PWD/agent/.venv/bin/python" rustup run 1.97.1 cargo test --locked -p server --test agent_process` |
| Godot project structure and assets | `tools/godot/validate-project.sh && tools/godot/sync-assets.sh --check` |
| Godot HUD bar check (after debug extension build) | `tools/godot/godot.sh --headless --path godot --script res://tests/scripts/hud_bar_check.gd` |
| Godot texture pack probe (after debug extension build) | `tools/godot/godot.sh --headless --path godot --script res://tests/scripts/texture_pack_check.gd` |

To narrow pytest further, pass a node ID or `-k <expression>`.

## Pre-commit hooks

Run `make install-hooks` once per clone. It sets `core.hooksPath=.githooks` locally and refuses to overwrite custom hooks. Verify the setting with `git config --local --get core.hooksPath`, and undo it with `git config --local --unset core.hooksPath`.

`.githooks/pre-commit` checks staged files in a temporary copy of the Git index:

- Runs `rustfmt` (using Rust 1.97.1) on staged `.rs` files.
- Runs `ruff format` (using the `agent/` lock) on staged `.py` and `.pyi` files.
- Checks staged whitespace errors.

The hook runs no builds and no tests. Formatting errors, whitespace errors, or concurrent index changes block the commit. If you pass explicit paths to `git commit` and formatting rewrites them, re-run the commit after reviewing the updated files.

## Static checkers

Repository guardrails live in `tools/` and use Python 3 standard library modules only:

- `python3 tools/check_layers.py` validates workspace dependencies against `tools/layers.json` ([layers.md](layers.md)).
- `python3 tools/check_comments.py` enforces English-only source comments and Python docstrings and blocks task IDs in comments.
- `python3 tools/check_docs.py` validates local Markdown links across repository docs.
- `python3 tools/check_source.py` checks staged files by default, or accepts `--base <ref>` and `--all`:
  - New, copied, and renamed production source files may contain at most 500 physical lines (including comments and blank lines). Existing files already above 500 lines can still be edited, and once reduced to 500 lines or fewer they must stay within the limit.
  - When a `remote/` directory exists in the commit, place new submodules at `remote/transport.rs` rather than `remote_transport.rs` or `remote/remote_transport.rs`. The base file `remote.rs` may sit beside `remote/`.
  - Test files follow the module placement rule only.

Unit tests for these checkers live under `tools/tests/` (`test_layers.py`, `test_comments.py`, `test_docs.py`, `test_source.py`, `test_pre_commit.py`, `test_rust_cache.py`, `test_sync_assets.py`).

## Godot HUD fixtures

After building the debug GDExtension (`tools/godot/build-extension.sh --profile debug`), test the HUD without a server using `godot/tests/scripts/hud_preview.gd`:

```bash
# Headless verification
tools/godot/godot.sh --headless --path godot --script res://tests/scripts/hud_preview.gd -- --verify

# Interactive Linux Mesa software preview
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe tools/godot/godot.sh --path godot --script res://tests/scripts/hud_preview.gd
```

In the interactive fixture, use `1` to `9`, clicks, or the mouse wheel to select slots. Press `Tab` to toggle optional data, `F` to swap hands, `H` to mirror the layout, `M` to block input behind a modal overlay, `C` to cycle survival, mount, locator, creative, and spectator modes, `V` to cycle status effects, and `A` to move the attack indicator. In spectator mode, use number keys or middle-click to open, select, and confirm, scroll past disabled entries, and pick slot 9 to close.

You can mount `res://features/ui/hud/canvas.tscn` directly and call `apply_hud(patch)` with the optional dictionary groups below. Omit a group to keep its value, or pass `{}` to clear it. Rejected patches return `false` without mutating state.

| Group | Fields |
| --- | --- |
| `inventory` | Zero-based `selected` slot index, optional `selected_name` (max 32 UTF-8 bytes), and 9 `hotbar` items (`item`, `count`, `durability`). |
| `survival` | `health`, `hunger`, `armor_points`, `oxygen`, and `saturation_zero`. |
| `extras` | Replacement set of optional capabilities: `offhand`, `left_handed`, `underwater`, `experience` (`level`, `progress` in `[0, 1]`), `attack` in `[0, 1]`, `indicator` (`crosshair`, `hotbar`, or `off`), `attack_delay`, `living_target`, and `recent_experience`. |
| `vitals` | `max_health` (`1` to `60`), positive `max_air`, `absorption` (`0` to `60`), optional effect flags (`damage_cooldown`, `hardcore`, `regeneration`, `poisoned`, `withered`, `frozen`, `hunger_effect`), and `mount` (`health`, `max_health`). |
| `context` | `mode` (`survival`, `creative`, or `spectator`), `jump` (`progress`, `charging`, `cooldown`), up to 32 `locator` markers (`yaw`, `distance`, `pitch`, `color`), 8 `spectator.slots` (`null` or `item`, `label`, `enabled`, `action`), and `spectator_crosshair`. |

Display options accept `gui_scale` (`0` for auto), `force_unicode`, `third_person`, and `hide_hud`. Subscribe to `slot_requested(index)`, `swap_requested()`, `spectator_requested(action)`, and `bubble_popped(volume, pitch)`. Call `set_ui_blocked(true)` when a menu is open, `reject_slot(index)` when a slot request fails, and `clear_hud()` on disconnect or reset. Call `set_hud_sprites(textures)` with a replacement dictionary of `Texture2D` or `AtlasTexture` values, using keys from [../crates/godot/src/hud/paint/sprites.rs](../crates/godot/src/hud/paint/sprites.rs). Pass `{}` to restore project defaults.

Native Rust feature nodes receive one validated crate-internal `PresentationFrame` per step from `MornleaFeatureHost` without Variant conversion. `MornleaClientBridge` also exposes Godot-callable view methods for external scripts and qualification probes:

| Active consumer | Bridge method | Mesh jobs per step |
| --- | --- | --- |
| Standalone HUD and mining feedback | `pull_ui_frame` | 0 |
| Scene and compatible HUD | `pull_scene_ui_frame` | Adaptive, up to 32 |
| Scene only | `pull_scene_frame` | Adaptive, up to 32 |
| Qualification probe needing full Variant frame | `pull_typed_frame` | Adaptive, up to 32 |

## CPU framebuffer pixel check

The `--headless` dummy renderer does not produce GPU or framebuffer pixels. For the [CPU-only runtime](../godot/README.md#cpu-only-runtime), run the HUD pixel check with Mesa `llvmpipe` on a virtual Linux display of at least 1920x1080 without `--headless`:

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe tools/godot/godot.sh --path godot --audio-driver Dummy --rendering-method gl_compatibility --script res://tests/scripts/hud_render_check.gd
```

Confirm that the startup log prints `llvmpipe`. The script verifies 72 selection positions across 8 window sizes and reticle inversion against 2 backgrounds. Pixel checks do not prove audio playback or server authority.

## Rust worktree cache

Run `make install-rust-cache` once per user on macOS or Linux (arm64 or x86-64). The installer downloads Kache 2.5.1, verifies its SHA-256 digest, and installs it under `${XDG_CACHE_HOME:-$HOME/.cache}/mornlea/rust` without modifying global Cargo settings.

Worktrees with [../.cargo/config.toml](../.cargo/config.toml) reuse matching compiler outputs automatically during Cargo builds. Keep each worktree's `CARGO_TARGET_DIR` separate so parallel builds keep independent locks and build artifacts. An explicit `RUSTC_WRAPPER` overrides Kache, and `KACHE_DISABLED=1` invokes `rustc` directly.

Inspect hit rates and store size with `make rust-cache-stats`. [../tools/rust-cache/kache.toml](../tools/rust-cache/kache.toml) caps store eviction at 8 GiB.
