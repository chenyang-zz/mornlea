# Mornlea

Mornlea is an independent voxel survival game built on a single Rust workspace (`crates/`), a Godot desktop client (`godot/`), and an optional Python companion agent (`agent/`). Read [docs/architecture.md](docs/architecture.md), [docs/layers.md](docs/layers.md), and [docs/compatibility.md](docs/compatibility.md) before changing system boundaries.

## Workspace layout

- `Cargo.toml`, `rust-toolchain.toml`, `crates/`: root Rust workspace (Rust 1.97.1) with `domain`, `engine`, `world`, `protocol`, `storage`, `client`, `server`, and `godot`.
- `godot/`: Godot 4.8 desktop client driven by pure Rust (`godot-rust`).
- `agent/`: optional Python 3.12 companion agent service (`app/`, `harness/`, `tests/`, `uv.lock`).
- `contracts/companion-agent/`: shared loopback HTTP v1 and MCP v1 JSON schemas.
- `assets/`, `testdata/`, `tests/`: Pastelcraft and model sources, active runtime corpus (`testdata/runtime-migration/`), and workspace corpus test (`tests/runtime_corpus.rs`).
- `tools/`, `.githooks/`: zero-dependency Python checkers, CI, Godot, server, and cache scripts, plus Git hooks.
- `docs/`: single-source English documentation ([docs/README.md](docs/README.md)).

## Check Horizon first

Before every feature or architecture change, inspect the relevant source, tests, `Cargo.toml`, and `tools/layers.json` in [Horizon](https://github.com/horizon-rust/horizon). Prefer the local sibling checkout at `../horizon` before fetching over the network, and cite the inspected paths and revision SHA (`git -C ../horizon rev-parse HEAD`) in your plan or summary. If `../horizon` is missing or needs newer commits, clone or update it with `git clone --depth 1 --single-branch https://github.com/horizon-rust/horizon.git ../horizon` or `git -C ../horizon pull --ff-only`.

- Before scoping new gameplay or parity work, review the verified Horizon parity gap tracker and phased roadmap in [Issue #104](https://github.com/chenyang-zz/mornlea/issues/104) (also referenced in [docs/status.md](docs/status.md)).
- Adapt Horizon's approach directly when it meets the request and fits Mornlea's architecture and [compatibility contracts](docs/compatibility.md).
- When the request goes further or conflicts with Mornlea's constraints, compare extending Horizon's approach with at least one alternative and explain the tradeoff.
- If no equivalent exists or upstream source is unreachable, state what you checked and proceed from Mornlea's requirements.
- Check upstream licenses and preserve required notices before reusing code. Keep Mornlea's assets independent.
- For the Godot HUD, compare `crates/horizon-client-render/src/hud_layout.rs` and `crates/horizon-client/src/game.rs` at [5c0aadc](https://github.com/horizon-rust/horizon/tree/5c0aadc25eb9ee84298178141739fe4a4227a1d6). Bind confirmed Rust state to the UI, and test unavailable capabilities with standalone presentation fixtures.

## Architecture and boundaries

- `crates/server` is the sole authority for world, player, entity, inventory, and companion state.
- Memory and TCP transports share the same `crates/protocol` codecs, login admission, validation, and `crates/server` simulation path.
- Workspace crate dependencies must obey `tools/layers.json` ([docs/layers.md](docs/layers.md)). Verify changes with `python3 tools/check_layers.py`.
- The desktop client in `godot/` uses pure Rust (`godot-rust` in `crates/godot`) and targets the [CPU-only runtime](godot/README.md#cpu-only-runtime) with software rendering.
- Production GDScript is limited to `godot/app/bootstrap/bootstrap.gd` and `godot/app/bootstrap/setup_required.gd`. Embedded Python is forbidden inside `godot/`.
- GPU adaptation and hardware GPU benchmarks are outside this phase.
- The optional companion agent in `agent/` communicates only over `contracts/companion-agent/` loopback HTTP v1 and MCP v1 contracts.
- The companion agent returns candidate plans, dialogue proposals, and memory summaries. It cannot write to the world or bypass server validation.
- Run the companion agent with one Uvicorn worker and one SQLite writer. Read credentials only from environment variables, and never write credentials to configuration files, logs, errors, or SQLite.
- C ABI entry points (`crates/engine/include/mornlea_engine.h`) and GDExtension entry points must contain Rust panics, validate pointers, lengths, alignment, overlap, and output capacity before access, and leave no partial output on error.
- Cross-thread messages and buffers are immutable after send. Keep blocking disk, network, agent, and GPU I/O off server tick, render, and network paths.

## Code and Git hygiene

- Keep edits scoped to the task. Never rewrite shared Git history or bypass Git hooks.
- Push branches, open PRs, and update issues on your own judgment once a change is complete and verified.
- Write source comments and Python docstrings in English to explain ownership, lifetimes, compatibility, or non-obvious decisions.
- Never put task IDs in comments. Verify with `python3 tools/check_comments.py`.
- Keep production source files at most 500 physical lines and follow module placement rules. Verify with `python3 tools/check_source.py`.
- Use single-line English commit messages and PR titles in the format `type(scope): subject`, where `type` is `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, or `chore`, with lowercase imperative wording and no trailing period.
- Follow [.github/PULL_REQUEST_TEMPLATE.md](.github/PULL_REQUEST_TEMPLATE.md) for PR bodies.

## Testing and hooks

- **Never run full test suites.** Run only the crate, test file, or test case that covers your change.
- Examples: `rustup run 1.97.1 cargo test --locked -p server --test server_contract` or `cd agent && uv run --locked pytest tests/test_planner.py`.
- Never run `cargo test --workspace`, unscoped `pytest`, or repository-wide test wrappers.
- Preview affected checks with `python3 tools/check_changed.py --dry-run`.
- Run `make install-hooks` once per clone to set `core.hooksPath=.githooks`.
- `.githooks/pre-commit` formats staged Rust and Python files and checks staged whitespace. Git hooks never run tests.
- Keep automated checks headless unless a CPU framebuffer pixel check requires a virtual display.
- Timing numbers are informational. Missing samples, overflow, lost data, and I/O failures are hard errors.
- Report only the platforms and checks you actually ran and verified.

## Common checks

- `python3 tools/check_layers.py`: verify crate dependency layers against `tools/layers.json`.
- `python3 tools/check_comments.py`: check English comments, docstrings, and banned task IDs.
- `python3 tools/check_docs.py`: verify local Markdown links across repository docs.
- `python3 tools/check_source.py`: verify the 500-line source limit and module placement.
- `python3 tools/check_changed.py --dry-run`: preview targeted tests for working tree changes.
- See [docs/testing.md](docs/testing.md) for crate, Godot HUD, CPU pixel, and worktree cache commands.

## Documentation

- Describe shipped behavior from code and tests in single-source English Markdown under `docs/`.
- Do not add bilingual mirror files, YAML front-matter, or documentation manifests.
- Verify local Markdown links with `python3 tools/check_docs.py`.
