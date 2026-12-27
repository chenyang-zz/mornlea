---
doc_id: godot-client-project
language: en
counterpart: README.zh.md
doc_revision: 2026-12-26.2
---

# Mornlea Godot Client

This directory is the stable Godot project root for the desktop client pilot and any later approved full migration. Open this directory itself in Godot Project Manager; do not open the repository root. The project remains here through later migration stages so scene UIDs, `res://` paths, tooling, and release identities do not need a second relocation.

## CPU-only runtime

The Godot and Rust application runs on the CPU only in this phase. This applies to simulation, mesh preparation, scene rendering and the HUD. This phase requires no GPU support, GPU tuning or benchmarks on GPU hardware.

On macOS (`Apple Software Renderer`) and Linux (`llvmpipe`), the client detects the software renderer and rasterizes solid terrain and cutout plants at the viewport resolution. Godot uses the resulting depth for water, actors and mining cracks. The client reuses the image until the camera, viewport, light or visible geometry changes.

On Linux with Mesa, use llvmpipe to render on the CPU. The command for joining a Rust server below selects the software driver. Check the Godot startup log for `llvmpipe`. The `gl_compatibility` setting alone does not select a CPU renderer. On hosts without an audio device, add `--audio-driver Dummy` before `--path`.

Use `--headless` to measure input through confirmed HUD updates. Use the [HUD pixel check](../../docs/notes/test-quickstart.md) to verify rendered output.

## Open the project

The project requires Godot 4.7.2 Standard. Verify the pinned official artifacts without downloading them:

```bash
scripts/godot/fetch.sh --verify-only
```

Open and import the project without a foreground window:

```bash
# Linux x86_64
scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit-after 120

# macOS
scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit
```

Godot 4.7.2's Linux EditorHelp documentation callback can outlive immediate shutdown after a cold import. The bounded 120-frame import allows that callback to settle before the editor exits.

You may set `MORNLEA_GODOT_BIN` to an absolute path for an exact Godot 4.7.2 executable. The wrapper also accepts the official `/Applications/Godot.app` installation when its version matches the project pin.

The permanent main scene uses pure GDScript (`app/bootstrap/bootstrap.gd`, `app/bootstrap/setup_required.gd`) and built-in Godot nodes only. Native artifacts are optional while opening the editor. Bootstrap reports missing project-bridge files, incompatible Godot or extension descriptors, the detected desktop target, and the exact preparation command. This diagnostic path neither loads `app/host/app_root.tscn` nor connects to a server.

Build and verify the macOS Apple Silicon Rust GDExtension (`packages/engine/crates/godot`):

```bash
scripts/godot/build-extension.sh --target aarch64-apple-darwin --profile debug --verify
```

Exercise the clean-state diagnostic path without modifying the project checkout:

```bash
scripts/godot/openable-smoke.sh --without-native
```

## Join a Rust server from the main scene

On macOS, first build the debug GDExtension and import the project as described above; release verification checks the debug library slot. The following launcher opens an 800 × 450 window on screen 0. It builds a temporary OpenGL selector with Apple clang and loads it only in this Godot process. The standard editor uses the release bridge in a temporary project copy. Check for `Apple Software Renderer` in the startup log.

```bash
scripts/godot/build-extension.sh --profile release --verify
scripts/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

The production catalog opens Rust `client` and activates six features offline. On Linux with Mesa, join a running server at its numeric TCP address after building the GDExtension.

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot -- --mornlea-rust-server=127.0.0.1:25565
```

For an offline launch, omit the user arguments. A later `AppRoot.request_connect(address)` uses the same host. The first join creates `user://player.uuid` for subsequent logins.

The scene requests a view distance of 2. Each `step` requires `messages`, `meshes` and `far_terrain`. The host requests up to 64 messages and 32 mesh jobs. Pure Rust scene and HUD features consume one validated `PresentationFrame` directly inside `packages/engine/crates/godot` with near terrain only. HUD-only catalogs request no mesh jobs. Only qualification probes calling `apply_typed_frame` set `far_terrain` to `true`. Rebuild the native bridge when updating the host.

The desktop HUD sends number keys 1–9, clicks and scroll gestures to the Rust session. The selection outline moves when the server confirms the slot. The [HUD test guide](../../docs/notes/test-quickstart.md) covers standalone activation, the shared scene and HUD snapshot, and compatibility with older bridges.

## Linux x86_64 distribution

Linux builds use the same production feature catalog as the macOS project. The qualified target is `x86_64-unknown-linux-gnu`; the Godot export preset is `Mornlea Linux x86_64`. This packages the existing desktop pilot features and does not establish full game feature parity.

The export tool uses Go and the host engine library to verify the generated atlas at build time. The running game loads the single Rust GDExtension (`libmornlea_godot.so`).

Prepare Go 1.26, Rust 1.97.1, `patchelf`, `binutils`, `ripgrep`, `unzip`, and `shasum`. Then prepare the host-native Rust libraries and official Godot editor/templates, and export and verify the production main scene headlessly:

```bash
make rust
scripts/godot/fetch.sh --target linux-x86_64
make godot-build
make godot-export-linux
```

The default output is the ignored `build/godot-linux/` directory. Distribute that entire directory: `mornlea.x86_64`, `mornlea.pck`, and the Rust GDExtension (`libmornlea_godot.so`) are one unit. The current ELF artifacts require glibc 2.34 or newer and a system `libstdc++` providing `GLIBCXX_3.4.32` (GCC 13.2 or newer). Launch the exported executable directly; no system Python, embedded Python, `LD_LIBRARY_PATH`, runtime installer, or network download is needed.

The editor and template archives are SHA-256 checked against `scripts/godot/version.env`. The Linux editor digest was obtained after checking the official release SHA-512 manifest.

`make godot-build` builds debug and release Rust GDExtension artifacts. `make godot-export-linux` requires those prepared artifacts, validates source/resource closure and generated assets, then activates and closes the production catalog from the release bundle. Verification requires Bootstrap readiness (`host=rust session=host-owned`), the six active features (session, actors, desktop input, player view, UI, and world), the two explicitly disabled audio/lifecycle skeletons, and clean host and Rust teardown. All automated checks run headlessly. To export already prepared artifacts into a different absolute directory:

```bash
scripts/godot/export-linux.sh --verify --output /absolute/path/mornlea-linux
```

The exporter stages and verifies the replacement before publishing it. It rejects nonempty output directories without its ownership marker and keeps a previously owned bundle usable if staging or validation fails. `distribution.env` records tool/runtime pins and source revision, including whether local changes were present.

## Asset synchronization

`apps/mornlea-godot/assets/generated` holds the tracked RGBA8 terrain atlas, registered Noto Sans CJK font, license and provenance records, and deterministic `manifest.json`. Verify or materialize a copy with:

```bash
scripts/godot/sync-assets.sh
scripts/godot/sync-assets.sh --check
```

The checker validates the layer-major, mip-major RGBA8 atlas layout, the font import sidecar, retained material license records, per-file SHA-256 digests, and the aggregate output checksum. Do not add hand-authored files under `assets/generated/`; the checker rejects missing, changed, symbolic-link, and undeclared files.

## Rust host and project checks

Host orchestration and presentation features live in pure Rust (`godot-rust` 0.5.5) under `packages/engine/crates/godot/src/host/` and `packages/engine/crates/godot/src/features/`. Embedded Python (`*.py`, `*.pyi`, `addons/py4godot`) is structurally forbidden inside `apps/mornlea-godot/`, and production GDScript is limited to `app/bootstrap/bootstrap.gd` and `app/bootstrap/setup_required.gd`.

Run project closure, script ownership, desktop-only fixture checks, Rust unit/integration tests, and repeated lifecycle smoke with:

```bash
scripts/godot/validate-project.sh
scripts/godot/validate-project.sh --desktop-only-fixtures
scripts/godot/validate-project.sh --script-ownership
cargo test --manifest-path packages/engine/Cargo.toml -p godot@0.1.0 --locked
scripts/godot/smoke.sh --iterations 10 --isolated
```

## Rust feature host contract

After Bootstrap completes the dependency handoff, `MornleaAppRoot` and `MornleaFeatureHost` (implemented in `packages/engine/crates/godot/src/host/`) own catalog planning and feature lifecycle. `config/feature_catalog.tres` is the explicit allowlist; it names coarse `feature.tres` manifests instead of scanning directories. Manifests declare host protocol `1.0`, one project-local entry scene, stable dependencies, versioned bridge-family requirements, required or optional failure semantics, a budget class, and a reset policy.

The lifecycle is deterministic: validate the catalog, instantiate in sorted dependency order, validate each feature node, bind the crate-internal `MornleaClientBridge`, activate for an epoch, reset, and deactivate in reverse order. An incompatible or failed required feature stops assembly and releases already active features. An optional feature is disabled with an observable result, and dependents cannot silently activate through it.

## Architecture boundary

Godot owns desktop windowing, keyboard/mouse collection, presentation, pilot UI, and Godot resource lifecycles. Rust `client` owns the Godot main scene's wire protocol session, mirrors, prediction, semantic frame state and bounded network processing. Rust `godot` (`packages/engine/crates/godot`) bridges `client` to Godot and implements host and feature presentation nodes via `godot-rust`. Numerical mesh, lighting, collision, raycast, and physics remain in engine ABI v11. The server remains authoritative for world and player state.

Future functionality extends the same root through coarse `features/`, `platform/desktop/`, `config/`, and the single `addons/mornlea_bridge/` boundary. Bootstrap must remain feature-agnostic. Mobile, Web, console, touch, sensors, mobile lifecycle, and embedded Python support are outside this project.

Generated editor cache and native bridge binaries are ignored. Script and shader `.uid` sidecars are intentionally tracked once Godot generates them.

## Rust core qualification

[F3 completion evidence](../../openspec/changes/rust-client-core/completion-handoff.md) records accepted source `2cea2020091168ea5a6845517bc49ccbdbae0268`, actual Memory/TCP integration, and 100 native session processes. That historical qualification predates both main scene integration and the removal of embedded Python.

The Rust session host is exercised through an explicit test catalog. On the qualified Darwin arm64 environment, with headless runtime execution authorized:

```bash
scripts/godot/smoke.sh --core rust --exercise-session --iterations 100
```

This rebuilds the checked native producer with `runtime-qualification` and uses the actual Rust server library in a disposable loopback process. Every Godot process opens a session, observes all ten families and prepared terrain, exercises mining overlay warmup and stage transitions, submits semantic input, resets and reconnects, checks a retained frozen native frame, and releases consumers before the owning core. The runner retains source/artifact identities, per-process logs and server counts under `/private/tmp/mornlea-rust-session-smoke.*`. Its sandbox allows only that server's IPv4 loopback port. The qualification-only native probe is absent from ordinary builds.

Call `deactivate_features` and wait for a successful Rust core close before re-activating a catalog. A refused close retains retirement ownership and blocks another activation until an explicit retry succeeds.
