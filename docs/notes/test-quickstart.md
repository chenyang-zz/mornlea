---
doc_id: test-quickstart
doc_revision: 2026-12-13.7
language: en
counterpart: test-quickstart.zh.md
---
# Focused tests

[简体中文](test-quickstart.zh.md)

Run these commands from the repository root. To narrow a test to one case, pass its node ID to pytest. Use `-k` within a file for related cases. For example, `uv run --project packages/audit --locked pytest packages/audit/tests/test_local_validation.py -k hook` exercises the commit hook.

| Scope | Command |
| --- | --- |
| Staged formatting and whitespace checks (no tests) | `scripts/ci/pre-commit` |
| Staged source length and module placement | `python3 scripts/ci/check-source.py` |
| Commit formatting | `uv run --project packages/audit --locked pytest packages/audit/tests/test_commit_formatting.py` |
| Go physics | `go test ./packages/shared/physics` |
| Rust protocol crate | `cd packages/engine && cargo test -p protocol --locked` |
| Storage codecs | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p storage` |
| Server persistence and restore | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test persistence_failure` |
| Changed Go packages and dependents since a branch point | `make test-race-changed` |
| Rust server contract | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test server_contract` |
| Godot HUD after building the debug extension | `scripts/godot/godot.sh --headless --path apps/mornlea-godot --script res://tests/scripts/hud_bar_check.gd` |
| Python planner | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| Documentation links | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

Go packages that link native libraries need `make rust` on a fresh checkout. Select the three companion process and cross-language cases with `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`.

## Test the Godot HUD without a server

On Linux with Mesa and the debug extension built, run `LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot --script res://tests/scripts/hud_preview.gd` for the interactive fixture. Use 1–9, clicks or the wheel to select. Tab toggles optional data, F swaps hands, H mirrors the layout and M gives input to a modal surface. C cycles survival, mount, locator, creative and spectator views. V changes effects and A moves the attack indicator. As a spectator, use a number or middle click to open, select and confirm. Scroll past disabled actions and use slot 9 to close. The fixture confirms requests locally. For automation add `--headless` before `--path` and append `-- --verify`.

Mount `res://features/ui/hud/canvas.tscn` independently. Call `apply_hud(patch)` with these optional dictionary groups. Omit a group to keep its value or pass an empty dictionary to clear it. A rejected patch returns false and leaves the previous view intact.

| Group | Contents |
| --- | --- |
| `inventory` | `selected` is a zero-based slot index. The nine `hotbar` entries each contain `item`, `count` and `durability`. |
| `survival` | `health`, `hunger`, `armor_points`, `oxygen` and `saturation_zero`. |
| `extras` | A replacement set of optional capabilities. `offhand` uses the same stack shape. `left_handed` and `underwater` are booleans. `experience` contains `level` and `progress`. Both `progress` and `attack` are floats in [0, 1]. |
| `vitals` | `max_health` is 1–60, `max_air` is a positive integer and `absorption` is 0–60. Optional booleans are `damage_cooldown`, `hardcore`, `regeneration`, `poisoned`, `withered`, `frozen` and `hunger_effect`. Supply `health` and `max_health` in `mount`. |
| `context` | Set `mode` to `survival`, `creative` or `spectator`. Supply `progress`, `charging` and `cooldown` in `jump`. Up to 32 `locator` markers take `yaw`, `distance`, `pitch` and `color`. Each of the 8 entries in `spectator.slots` is null or has `item`, `label`, `enabled` and `action`. Use `spectator_crosshair` to show the reticle. |

Override the item label with `inventory.selected_name` of up to 32 UTF-8 bytes. The default `extras.indicator` is `crosshair`. Choose `hotbar` or `off` to move or hide it. `attack_delay` and `living_target` control the full marker. `recent_experience` temporarily prioritizes XP over locator markers. Display options include `gui_scale` (0 for auto), `force_unicode`, `third_person` and `hide_hud`. Godot uses the window size and the HUD computes its integer scale.

Subscribe to `slot_requested(index)` and `swap_requested()`. Use `set_ui_blocked(true)` for a menu and `clear_hud()` on disconnect or reset. To run the HUD and mining feedback without the desktop scene, pass `res://config/rust_feature_catalog.tres` as the first argument to `activate_rust_catalog` on the feature host. The adapter forwards confirmed inventory and survival changes, and requests slot selection through the host. The Rust session currently supplies no `extras`, `vitals` or `context`. Successive selections follow the pending target. Only confirmations move the outline. Call `reject_slot(index)` after a failed submission. Listen to `spectator_requested(action)` and `bubble_popped(volume, pitch)` for spectator actions and bubble sounds.

The [desktop scene](../../apps/mornlea-godot/README.md) loads the Rust hotbar through `metadata/rust_entry_scene_path`. The host negotiates one pull per step when it activates the catalog. A feature that implements both frame callbacks receives the scene view.

| Active consumers | Bridge method | Mesh jobs per step |
| --- | --- | --- |
| Standalone HUD and mining feedback | `pull_ui_frame` | 0 |
| Scene and compatible HUD | `pull_scene_ui_frame` | Adaptive, up to 32 |
| Scene only | `pull_scene_frame` | Adaptive, up to 32 |
| Typed consumer that needs the full frame, or a bridge without the requested UI method | `pull_typed_frame` | Adaptive, up to 32 |

The UI view requires explicit `metadata/accepts_ui_frame = true`. It includes `session`, `input`, `player-view`, `inventory-ui` and `world-ui`. Rust validates one complete snapshot before returning `scene_frame` and `ui_frame` together. The host checks both views against the step's epoch, frame index and confirmed revision before it submits terrain or updates either consumer. A failed pull or invalid view keeps the previous publication. The host waits until the next step to pull again.

Call `set_hud_sprites(textures)` to replace the manual override layer with `Texture2D` or `AtlasTexture` values. Keys include `hotbar`, `hotbar_selection`, `crosshair`, `item/1`, `heart/full` and `food/half`. Each key uses a manual override first, then a [local icon](../../apps/mornlea-godot/README.md#local-hud-icons), then built-in art. An empty dictionary clears manual overrides and restores the startup selection. Invalid input preserves the previous set. See the [sprite mapping](../../packages/engine/crates/godot/src/hud/paint/sprites.rs) and [panel dimensions](../../packages/engine/crates/godot/src/hud/paint/sprites/panels.rs).

From `packages/engine`, run `cargo test --locked -p godot@0.1.0 --lib -- hud::paint::sprites::`. Tests generate temporary images and JARs for version selection, path containment, per-icon fallback and compositing. Static PNGs can be up to 256 KiB and one to four times the logical size at integer scales. A JAR can contain up to 131072 entries and occupy up to 128 MiB. Pin a version if your versions directory exceeds 1024 entries.

For the [CPU-only runtime](../../apps/mornlea-godot/README.md#cpu-only-runtime), use Mesa llvmpipe on an isolated Linux display of at least 1920 × 1080. The HUD pixel check needs a framebuffer. Omit `--headless` and confirm that the startup log names `llvmpipe`.

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot --audio-driver Dummy --rendering-method gl_compatibility --script res://tests/scripts/hud_render_check.gd
```

The check covers 72 selection positions at 8 window sizes and reticle inversion on 2 backgrounds.

See [visual comparisons](visual-verification.md) and [local pre-commit checks](../continuous-integration.md).

## Rust worktree cache

Run `make install-rust-cache` once per user on macOS or Linux (arm64 or x86-64). It downloads [Kache 2.5.1](https://github.com/kunobi-ninja/kache/releases/tag/v2.5.1), verifies the archive's SHA-256 and installs it under `${XDG_CACHE_HOME:-$HOME/.cache}/mornlea/rust`. No global Cargo configuration or login service is installed.

Worktrees containing [the Cargo configuration](../../.cargo/config.toml) automatically reuse matching compiler outputs with `make rust` and Cargo commands run from the repository root or its subdirectories. Keep each worktree's `CARGO_TARGET_DIR` separate so parallel builds have independent locks and native libraries. An explicit `RUSTC_WRAPPER` takes precedence. Without Kache or with `KACHE_DISABLED=1`, the project wrapper runs the compiler directly.

Run `make rust-cache-stats` to check hits and disk use. The [local store](../../scripts/engine/kache.toml) has an 8 GiB eviction budget. On filesystems with copy-on-write support such as APFS, restored files can share disk blocks even when `du` counts them in each worktree. Other filesystems may need copies. The budget excludes worktree outputs. Installation leaves existing builds in place.
