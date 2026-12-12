# Runtime oracle

`packages/tools/cmd/runtime-oracle` checks offline contract evidence and replays selected cases. It reads source files and does not load production packages or live authority.

## Ownership and boundaries

- `Discover` reads current registries and identities. `testdata/runtime-migration/contracts.json` is the frozen inventory, and its case assets hold the recorded inputs and expectations.
- The CLI in `main.go` only reconciles the frozen inventory with discovered sources and routes. It has no flags. Normal tests compare evidence without rewriting the frozen corpus.
- Production files use only the Go standard library. Test imports follow the allowlist in `packages/audit/audit/dependencies.py` and are checked by `packages/audit/tests/test_dependency.py`.
- `ReconcileWorking` validates an in-progress inventory and reports uncovered routes. `ReconcileComplete` also rejects any uncovered route. Both verify identities, provenance, digests, versions and registered consumer routes.
- Test producers receive case inputs and execute their registered operation. They do not receive the expected outcome used for comparison.
- Candidate exports require `RUNTIME_ORACLE_EXPORT_DIR`. Trace workspaces are temporary and outside the repository. `ExportTrace` validates the report and rejects repository paths, symlink paths and existing targets.

## Local entry points

- Run the inventory, protocol-closure and numerical-kernel contracts with `go test ./packages/tools/cmd/runtime-oracle -run '^(TestContractInventoryReconcilesFrozenCorpus|TestProtocolCorpusComplete|TestKernelOracle)$' -count=1`.
- Run the package suite with `go test ./packages/tools/cmd/runtime-oracle -race -count=1`.
- Inventory, trace isolation and kernel contracts live in `inventory.go`, `trace.go` and `kernel_test.go`. Protocol and storage producers have matching `*_test.go` files.
- The runtime contract inventory is defined in [the acceptance specification](../../../../openspec/specs/rust-runtime-foundation-acceptance/spec.md).
