# Mornlea Godot client

This directory is the Godot 4.8 project root for the desktop client. Open `godot/` directly in Godot Project Manager rather than the repository root.

## CPU-only runtime

The Godot and Rust client runs on the CPU only in this phase. This covers simulation, mesh preparation, scene rendering, and the HUD. GPU adaptation, GPU tuning, and hardware GPU benchmarks are outside this phase.

On macOS (`Apple Software Renderer`) and Linux (`llvmpipe`), the client detects the software renderer and runs a multi-threaded CPU rasterizer for solid terrain, cutout foliage, water, far-LOD tiles, sky color, and atmospheric or enclosed distance fog. It presents the display-space `RGBA8` image on a `CanvasLayer(-1)` backdrop (`BGMode::CANVAS`) and shares a packed `RGBA8` depth texture (opaque depth in `RG`, water depth in `BA`) plus a fogged `RGBA8` water overlay texture so remaining 3D overlays, actors, particles, and mining cracks keep distance fog, occlude against opaque terrain, and composite behind water when submerged. Near-section updates apply synchronously on the software path, and the client reuses the rendered image until the camera, viewport, atmosphere, or visible geometry changes.

On Linux with Mesa, force software rendering with `LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe`. Confirm that the Godot startup log prints `llvmpipe`. Setting `gl_compatibility` alone does not select a CPU renderer. On hosts without an audio device, pass `--audio-driver Dummy` before `--path`.

Use `--headless` to check input through confirmed HUD updates. Use the [CPU framebuffer HUD pixel check](../docs/testing.md#cpu-framebuffer-pixel-check) to verify rendered pixels.

## Open the project

The project requires Godot 4.8 Standard. Verify the pinned official archive checksums without downloading them:

```bash
tools/godot/fetch.sh --verify-only
```

Open and import the project headlessly:

```bash
# Linux x86_64
tools/godot/godot.sh --headless --path godot --editor --quit-after 120

# macOS
tools/godot/godot.sh --headless --path godot --editor --quit
```

On Linux, Godot 4.8's EditorHelp documentation callback can outlive immediate shutdown after a cold import. The 120-frame bound lets that callback finish before exit.

You may set `MORNLEA_GODOT_BIN` to an absolute path for a matching Godot 4.8 executable. On macOS, `tools/godot/godot.sh` also accepts `/Applications/Godot.app` when its version matches `tools/godot/version.env`.

The main scene starts in pure GDScript (`godot/app/bootstrap/bootstrap.gd` and `godot/app/bootstrap/setup_required.gd`) with built-in Godot nodes only. Native libraries are optional when opening the editor. Bootstrap reports missing bridge files, incompatible Godot or extension descriptors, the detected desktop target, and the build command without loading `app/host/app_root.tscn` or connecting to a server.

Build and verify the macOS Apple Silicon Rust GDExtension (`crates/godot`):

```bash
tools/godot/build-extension.sh --target aarch64-apple-darwin --profile debug --verify
```

Exercise the missing-native diagnostic path without modifying your checkout:

```bash
tools/godot/openable-smoke.sh --without-native
```

## Join a Rust server from the main scene

On macOS, build the debug GDExtension and import the project first because release verification checks the debug slot. `tools/godot/macos-cpu.sh` opens an 800x450 window on screen 0 using a temporary OpenGL selector compiled with Apple clang for that Godot process. Confirm that the startup log prints `Apple Software Renderer`:

```bash
tools/godot/build-extension.sh --profile release --verify
tools/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

On Linux with Mesa, join a running server at its loopback TCP address after building the GDExtension:

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe tools/godot/godot.sh --path godot -- --mornlea-rust-server=127.0.0.1:25565
```

Omit `--mornlea-rust-server` for an offline launch. The production catalog opens `crates/client` and activates eleven features offline. A later `AppRoot.request_connect(address)` connects through the same host. The first join creates `user://player.uuid` for subsequent logins.

The scene requests a view distance of 4. Each step requests up to 64 messages and 32 mesh jobs. Native Rust scene and HUD features consume one validated `PresentationFrame` directly inside `crates/godot` with near and far-LOD terrain enabled when `MornleaWorldFeature` is mounted. HUD-only catalogs request zero mesh jobs. Rebuild the GDExtension whenever you change `crates/godot` or its workspace dependencies.

The desktop HUD forwards number keys `1` to `9`, clicks, and scroll gestures to the Rust session. The selection outline moves only when the server confirms the slot. See [docs/testing.md](../docs/testing.md#godot-hud-fixtures) for standalone HUD tests and bridge view methods.

## Linux x86_64 distribution

Linux builds share the same production feature catalog as macOS. The target triple is `x86_64-unknown-linux-gnu` and the Godot export preset is `Mornlea Linux x86_64`.

The export pipeline verifies generated assets with Python (`tools/godot/sync_assets.py`) and ships the single Rust GDExtension (`libmornlea_godot.so`). Install Rust 1.97.1, Python 3, `patchelf`, `binutils`, `ripgrep`, `unzip`, and `shasum`, then build and export:

```bash
tools/godot/fetch.sh --target linux-x86_64
make godot-build
make godot-export-linux
```

The default output directory is the ignored `build/godot-linux/` directory. Distribute that directory as one unit containing `mornlea.x86_64`, `mornlea.pck`, and `libmornlea_godot.so`. The ELF artifacts require glibc 2.34 or newer and a system `libstdc++` providing `GLIBCXX_3.4.32` (GCC 13.2 or newer). Launch `mornlea.x86_64` directly without Python, `LD_LIBRARY_PATH`, installers, or network downloads.

`tools/godot/fetch.sh` verifies editor and export template SHA-256 digests against `tools/godot/version.env`.

`make godot-build` compiles debug and release GDExtension artifacts. `make godot-export-linux` checks project closure and generated assets, exports the release bundle, and verifies Bootstrap readiness (`host=rust session=host-owned`), eleven active features (`session`, `actors`, `chat`, `containers`, `menus`, `platform.desktop.lifecycle`, `platform.desktop.audio`, `platform.desktop.input`, `player_view`, `ui`, and `world`), and clean teardown headlessly. To export into another absolute path outside source directories:

```bash
tools/godot/export-linux.sh --verify --output /absolute/path/mornlea-linux
```

The exporter stages and verifies the new bundle before swapping it into place. It rejects nonempty directories without its ownership marker (`.mornlea-linux-distribution`) and preserves an existing owned bundle if staging or verification fails. `distribution.env` records tool pins and the source revision.

## Asset synchronization

`godot/assets/generated/` holds the tracked RGBA8 terrain atlas, the registered Noto Sans CJK SC font, license and provenance records, and `manifest.json`. Materialize or check those files with:

```bash
tools/godot/sync-assets.sh
tools/godot/sync-assets.sh --check
```

The checker validates the layer-major, mip-major RGBA8 atlas layout, the font import sidecar, copied Pastelcraft license files, per-file SHA-256 digests, and the aggregate checksum. Do not add hand-authored files under `godot/assets/generated/`. The checker rejects missing, changed, symbolic-link, and undeclared files.

## Rust host and project checks

Host orchestration and presentation features live in pure Rust (`godot-rust` 0.5.6, `api-4-8`) under `crates/godot/src/host/` and `crates/godot/src/features/`. Embedded Python (`*.py`, `*.pyi`) is forbidden inside `godot/`. Production GDScript is limited to `godot/app/bootstrap/bootstrap.gd` and `godot/app/bootstrap/setup_required.gd`.

Run project closure, desktop-only fixture, script ownership, Rust crate, and lifecycle smoke checks with:

```bash
tools/godot/validate-project.sh
tools/godot/validate-project.sh --desktop-only-fixtures
tools/godot/validate-project.sh --script-ownership
rustup run 1.97.1 cargo test --locked -p godot@0.1.0
tools/godot/smoke.sh --iterations 10 --isolated
```

## Rust feature host contract

After Bootstrap finishes its dependency check, `MornleaAppRoot` and `MornleaFeatureHost` in `crates/godot/src/host/` plan and manage feature lifecycles. `godot/config/feature_catalog.tres` is an explicit allowlist of coarse `feature.tres` manifests rather than a directory scan. Each manifest declares host protocol `1.0`, one project-local entry scene, dependencies, required semantic families, required or optional failure semantics, a budget class, and a reset policy.

Lifecycle order is deterministic. The host validates the catalog, instantiates features in dependency order, validates each node, binds the crate-internal `MornleaClientBridge`, activates for an epoch, resets when needed, and deactivates in reverse order. A required feature failure stops assembly and releases already active features. An optional feature failure disables only that feature and its dependents.

## Architecture boundary

Godot owns desktop windowing, keyboard and mouse capture, rendering resources, and audio devices. `crates/client` owns the protocol session, confirmed mirrors, prediction, reconciliation, semantic frame state, and bounded network work. `crates/godot` connects `crates/client` to Godot and implements native feature nodes. Numerical kernels remain in `crates/engine`, and `crates/server` remains the sole gameplay authority.

Extend the client through coarse `godot/features/`, `godot/platform/desktop/`, `godot/config/`, and `godot/addons/mornlea_bridge/`. Keep Bootstrap feature-agnostic. Mobile, Web, console, touch, sensors, and embedded Python are out of scope.

Generated editor caches and native binaries are ignored by Git. Script and shader `.uid` sidecars are tracked once Godot generates them.

## Rust session qualification smoke

To exercise the Rust session host against a disposable loopback `crates/server` process on macOS arm64:

```bash
tools/godot/smoke.sh --core rust --exercise-session --iterations 100
```

This builds `crates/godot` with the `runtime-qualification` feature and runs 100 isolated Godot processes. Each process opens a session, observes all ten semantic families and prepared terrain, tests mining overlay transitions, submits semantic input, resets and reconnects, checks a retained frozen frame, and releases consumers before closing the core. Logs and server counts are saved under `/private/tmp/mornlea-rust-session-smoke.*`, and network access is sandboxed to that server's IPv4 loopback port.

Always call `deactivate_features` and wait for a successful core close before re-activating a catalog. A refused close retains ownership and blocks re-activation until a retry succeeds.
