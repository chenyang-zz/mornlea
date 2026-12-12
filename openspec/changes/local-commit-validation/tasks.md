# Local baseline implementation plan

- [x] 1.1 Reproduce formatter drift with Rust 1.97.1. Apply only rustfmt to the eleven reported files in mornlea_server and mornlea_godot. Verify with cargo fmt --check and git diff --check.
- [x] 1.2 Reproduce the client link and stale notice failure with make build. Check both libraries and the three Pastelcraft files in bin. Verify the deployment with a headless Go test.
- [x] 1.3 In packages/client/cmd/mornlea/benchmark exercise late receipt, cancellation and all 200 sequences. Repair multiplayer_benchmark_server.go and run go test ./packages/client/cmd/mornlea/benchmark -run 'Test(BenchmarkServer|FormatTickBoundary|ScenarioV7EightSession)' -count=1.
- [x] 2.1 In packages/audit/tests/test_documentation.py reject tracked skills and commands. Remove the scoped files, update guides and run the documentation audit.
- [x] 2.2 Test the hook with a temporary Git repository, partial staging, a failing check and a conflicting hook. Replace both workflows with scripts/ci local commands, update Makefile, rollback checks, audits and canonical documentation. Run make ci-preflight and the native asset tests.
- [x] 2.3 Install locally, run make local-check and verify git diff --check. Check all five Go modules with go vet and make test-race, Rust quality, applicable integration and Godot checks, and openspec validate --all --strict --no-interactive. Record any platform gaps.
