# Rust gameplay server verification

The opt-in `--serve` binary owns one world on loopback. The LAN default remains Go. See the [English guide](../../../../../docs/notes/lan-server.md) and [Chinese guide](../../../../../docs/notes/lan-server.zh.md).

## Supported outcomes

The [checker](check_supported_inventory.py) joins every ID in the [Go inventory](../../../../../testdata/runtime-migration/server/capability-inventory.json) to Rust tests. It takes 71 bindings from the [historical mapping](../../../../../zcode-37-r3-evidence/inventory-binding-v2.json). Seven event rows now use projection tests covering chat, forgotten chunks, companion spawn and despawn, and remote player spawn, state and despawn. Historical test results do not count toward this run.

On the working tree based on `4ce494b9c`, all 78 outcomes mapped to 70 distinct passing Rust tests. A test can cover multiple outcomes. The checker prints one row per outcome and fails on duplicate IDs, missing rows, failed tests, or any selector without exactly one passing result. This checks the supported inventory. The full suites also cover source fixture digests, replay determinism, malformed input, transport parity and recovery.

| Family | Covered | Total |
| --- | ---: | ---: |
| Commands | 23 | 23 |
| Control packets | 9 | 9 |
| Companion actions | 4 | 4 |
| Events | 30 | 30 |
| Save families | 7 | 7 |
| Tick phases | 5 | 5 |

## Integration evidence

| Boundary | Observable check |
| --- | --- |
| Process and disk | `server_contract::executable_serve` restarts a world twice. Each run advances one scheduled tick and one unpublished final step. Invalid default configuration fails before metadata creation. Corrupt mob files survive refusal byte for byte. |
| Player and observer TCP | A TCP client sees the other player enter and leave, a generated neighboring chunk and a passive mob restored from disk. After SIGTERM the test reopens both player records and checks that the mob survived at a newer save revision. A read-only socket decodes the saved center chunk at revision 9. `eight_players_and_one_observer_share_the_bounded_encoder` checks all nine recipients with at most eight outstanding encoding requests. |
| Actors | `persistence_failure::source_mob_persistence::actual_disk` exercises native ticks, autosave, death, removal and disk reopen. `serve_companion_moves_and_state_reaches_client` observes a saved task move a companion on the wire and checks its persisted position. |
| Agent and shutdown | `agent_process::startup::configured_shutdown_commits_pending_memory_to_python_and_disk` starts the Python gateway, acquires a lease, drains a pending proposal and reopens the same operation, summary and revision on disk. The helper supplies a controlled model. `agent_process::finalization` covers a lost commit reply. |
| Fluids | `server_replay::fluids` checks the shared rescan target, per-dimension update limits, scope transitions, carried neighbor faces and sealed sources. Loaded chunks feed the same native rescan kernel as Go. The process smoke uses both configured maxima. |
| Overload | `host_overload` advances the production pacing loop with a manual clock. It checks 20 steps in a second, one immediate catch-up, no backlog, settled world time and the delivery order of interleaved one-shot actions from two sessions. |
| Spawn dimension | `server_contract::runtime_companion` checks the Go-compatible refusal before mutation, credential and load ordering, and startup without configured companions. Additional dimensions remain a gameplay decision. |

## Local results on 2026-12-12

On Darwin arm64 with Rust 1.97.1, the locked workspace run passed 4,873 tests across 88 groups. After the shutdown lease change the full server run passed 2,390 tests, including packaging the previous source at `d042982d` and reading it offline. Neither run had failures or ignored tests. The final test refinements passed all 330 server contract cases and 861 server library cases. These counts overlap.

The planner tests check that a retry uses a new request ID for the original operation and that a matching reply updates the live memory revision and leaves nothing to commit on shutdown. Formatting, all-target Clippy with warnings denied, the four Go package checks and the server Agent race integration passed. The Go integration filter matched no tests in `shared/companion`.

## Repeat locally

From the repository root, install the locked Agent environment and run the inventory. Rustup selects the workspace toolchain when the checker starts Cargo.

```sh
(cd packages/agent && uv sync --locked)
export MORNLEA_AGENT_PYTHON="$PWD/packages/agent/.venv/bin/python"
python3 openspec/changes/rust-authoritative-server/evidence/closeout/check_supported_inventory.py
```

For the complete Rust gate, `make ci-rust-quality` prepares the sealed previous runtime and runs formatting, Clippy and workspace tests. For the Go controls and specification checks, run the following commands.

```sh
make rust
go test ./packages/shared/config ./packages/server/server/... ./packages/server/fluid/... -count=1
make companion-agent-integration
openspec validate --all --strict --no-interactive
```
