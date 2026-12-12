# 脚本指南

## 开发契约

Hook、gate、发布和 agent 自动化脚本改变的是仓库开发契约，而不只是本地便利命令。修改前应核对调用方、运行环境、失败语义和现有文档。

失败时修复根因；不得删除步骤、吞掉错误、放宽真实 overflow 或数据丢失门禁，也不得使用无 spec 绕过变量规避 Hook。

## Local hooks and checks

`make install-hooks` activates `scripts/ci/pre-commit` for this clone. The hook runs `make local-check` against a temporary checkout of the index. See [the local script guide](ci/AGENTS.md). The legacy agent integrations are unregistered. Continue to test their code with `node --test scripts/agent-hooks/guard.test.mjs`.

`scripts/agents/gates.sh` is an iteration helper. It builds Rust before Go vet and the full Python audit. It also runs formatting, comment, OpenSpec and Go race checks. Use the pre-commit entry point for complete validation. Run focused shell or Node tests when changing scripts.

## Previous runtime package

`rust-server-opt-in.sh prepare-previous` owns the sealed tracked-source export,
actual native/Go builds, streamed artifact identities, and atomic package
record. It never starts a runtime or opens a world. Failed partial packages
remain for inspection; activation and rollback consume packages separately.
Its child build always uses the package-owned `native-target` directory and
overrides inherited `CARGO_TARGET_DIR` environment and Make command-line
assignments, preserving caller artifact ownership and unrelated Make settings.

Activation requires an explicit `--previous-manifest` package record as well as
independently checked previous binary/hash inputs. The package stays disjoint
from mutable run, world and backup trees. Every resume revalidates its exact
record, source, oracle, binary and native bindings before stopping a writer.
Rollback runs the actual sealed Go all-family verifier only after quiescence,
with a 60-second owned-child timeout, bounded strict report and independent
before/after world hashes. It verifies current compatible saves or the installed
backup before starting Go; failures retain diagnostic logs/reports and restored
artifacts for inspection. An already live previous writer is probed idempotently
without offline verification.

## Offline restore ownership (`rust-server-restore.py`)

`rust-server-restore.py` is the private offline restore consumer of
`rust-server-opt-in.sh`. Its original native flock remains held through bounded
streamed copy/hash work, atomic directory exchange, no-replace retirement and
all durable manifest checkpoints. Canonical, staged and retired roots share the
original lock inode; a separate copied stage lock must also be held before any
stale-stage deletion or lock rebinding. A live stage writer refuses restoration.

Linux uses libc `renameat2` with exchange/no-replace flags; Darwin uses
`renamex_np` with swap/exclusive flags. Unavailable or failed native operations
retain artifacts and refuse; there is no retire-before-install fallback.
Original directory identity and role hashes qualify crash continuation even
when the original and backup hashes agree. Legacy installed worlds with separate
lock lineages refuse rather than rebinding another writer's lock.

The private `_restore` boundary callback is test-only construction around actual
filesystem operations. The CLI never enables callbacks or environment fault
bypasses. The sealed Go verifier and previous runtime acquire their own native
leases after the helper releases its guard; this is not descriptor transfer.
`activation_restore_lease.rs` under the server persistence-failure suite pins
actual held-lease refusal, paused native boundaries, directory-role crash
continuation, secondary lock lifetime and typed failure artifacts. The
`uncertain_retirement_barrier_is_retried_before_installed_publication` case
qualifies retry barriers for a world parent distinct from the manifest parent.
Run the activation/verifier/package suites with explicit fixtures and an owned
Linux child supervisor. Focus the helper topic with:

```bash
cargo test --manifest-path packages/engine/Cargo.toml -p mornlea_server --test persistence_failure --locked activation::activation_restore_lease::
bash -n scripts/rust-server-opt-in.sh
```

Also compile Python into a disposable cache, run server all-target clippy and
check workspace formatting. These gates preserve the inherited fixture and
process ownership requirements.

## Native client data derivation

`client-native-data.go` is a build-ignored offline compatibility generator.
Run `go run scripts/client-native-data.go` from the root to emit the complete
Rust mesh/collision tables; `-check` verifies the tracked file without mutation.
It uses the repository-pinned rustfmt and fails on generation or parity errors.
Retire it when Rust owns the canonical registry with accepted replacement parity
evidence. The runtime client consumes tracked constants and never runs Go.
