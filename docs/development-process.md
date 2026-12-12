---
doc_id: development-process
doc_revision: 2026-12-12.1
language: en
counterpart: development-process.zh.md
---
# Mornlea development process

`docs/feature-backlog.md`, role cards in `docs/agents/`, and task briefs reference this process. Code, tests, and `openspec/specs/` are authoritative.

## Workflow policy

OpenAI-native orchestration is isolation-first. A verified OpenAI ChatGPT/Codex controller has standing authorization to choose direct, delegated, or mixed execution. Prefer a fresh agent for bounded repository discovery, multi-file reasoning, specialized review, or a long trace whose main-context retention cost exceeds its handoff cost; keep only tiny, tightly coupled, or cheaper-to-finish work in the controller. Parallel speed and unused capacity are not sufficient by themselves, and no more than three subagents may run concurrently. Give each worker a concise task brief and a fresh or minimal context. A non-OpenAI or unknown-provider controller must use strict `subagent-driven-development`, including independent implementation and review. Every mode preserves scope, ownership, test-first work, validation, and authorization boundaries.

At the end of each implementation round, review verified architecture findings and update the owning specification, architecture document, or `AGENTS.md` with stable cross-task conventions. Record `Architecture guidance: no change` in the ledger when existing guidance covers the findings.

## Controller-owned design and worker plans

For every new or materially revised multi-step implementation plan, the main Agent settles architectural and functional behavior before dispatch. Decide module ownership, exact APIs and field types, data flow, lifecycle and state transitions, compatibility, failure policy, algorithms, and resource limits. The main Agent owns design and integration and may delegate evidence gathering and review. A migration preserves observable behavior while the main Agent designs the target-language ownership and data structures.

Each worker receives exact editable/read-only files, predecessor interfaces, concrete implementation steps and code/algorithm examples, failing tests with expected results, validation commands, exclusions and rollback/integration ownership. The main Agent checks requirement coverage, matching types and an acyclic dependency graph. Broad milestones must become actual independently testable nodes; a missing design decision is not a ready task. A worker returns a contract discrepancy to the main Agent rather than inventing a policy.

Keep decisions in the active OpenSpec `design.md`, status in `tasks.md`, and detailed linked briefs inside that change. Verify each brief against the task rules in `openspec/config.yaml` before dispatch. Existing user authorization and higher-priority runtime rules control. Get explicit user authorization for external writes.

For a new or materially changed boundary shared by independent tasks, use the [interface-first parallel development guide](interface-first-parallel-development.md) to land one accepted contract before dispatch and to separate contract, provider and real integration evidence.

## Stages

### Roles and claim discipline

The controller coordinates and rules on work; it may implement directly under the provider policy, but must not bypass required review. A planner maintains planning material and does not claim tasks or modify feature code. A reviewer independently checks the task’s changed behavior. Claim only one `ready` backlog row, change it to `claimed`, record `<agent> @ <branch>` and the exclusive file set, and do not transfer a claim without controller ruling. `queued` and `design candidate` rows are not claimable.

### 0. Claim
Read `docs/feature-backlog.md` and `openspec/config.yaml`; claim only a `ready` row. Record the owner and exclusive file set, claim one row at a time, and preserve unrelated dirty worktree changes.

### 1. Clarify
Classify the work as `spike`, `bounded`, or `architectural`. Inspect code, tests, history, and the task source. Establish scope, success criteria, and constraints. Obtain any required design approval from the user in the current conversation. If requirements change, update OpenSpec artifacts first.

### 2. Isolate and specify
Substantial work uses an isolated worktree/branch. Complex features, new modules, cross-package refactors, save/protocol, concurrency, or performance-contract changes require `proposal.md`, delta specs, `design.md`, `tasks.md`, and `ledger.md`, validated with:

```bash
openspec validate --all --strict --no-interactive
```

Spelling, formatting, and disposable experiments may be direct with proportionate validation.

### 3. Implement
Follow `tasks.md` and red → green → refactor. Keep tests with code, one topic per test file, one shared-helper center per package, and synchronize cross-language constants in one task. For delegation, provide a concise brief containing only the task, necessary evidence and paths, baseline SHA, relevant change artifacts, constraints, ownership, integration point, and exact validation; do not copy the whole controller transcript. An OpenAI ChatGPT/Codex controller decides whether a separate reviewer adds enough context isolation or risk reduction; it is not required to use a one-round implementation/one-round review pattern. Non-OpenAI or unknown-provider controllers retain the strict fresh-implementer and independent-review pattern. Record progress, review when performed, evidence, and `Ruling: <decision> — <reason> — <mistake addressed>` in `ledger.md`; copy unresolved items into proposal.md’s “Deferred and abandoned” section. Reuse evidence by baseline SHA only when unchanged; focused review checks changed behavior, while full race remains a gate.

### 4. Branch review and gates

Run `make install-hooks` in each clone to install the Git pre-commit validation. Run `make local-check` directly to check the local baseline without committing. For OpenSpec closeout, run the applicable local checks.

```bash
make rust
make local-check
make dev-check
make test-race
openspec validate --all --strict --no-interactive
```

Add applicable benchmark, fuzz/golden, visual, and platform gates. Benchmarks are informational. Overflow, data loss, invalid report identity, and I/O errors fail validation. Repair a failing required check and rerun it and any dependent checks. Keep the task open while a required check fails.

### 5. Closeout
Confirm `go test -list` sets when splitting files. Sync delta specs and archive each change after it passes required checks. Record the candidate source SHA, validation evidence, and review verdict in the change ledger. Update scoped guidance and progress with verified facts. Preserve historical evidence and unresolved items.

## Parallelism and conflicts
Protocol, save-schema, engine/client ABI, and benchmark-scenario upgrades are mutually exclusive. Versioned core gameplay is serial. Parallel work is allowed only when file ownership and version impact do not overlap. Freeze scope after claiming and reconcile OpenSpec artifacts before changing it.

The interface-first guide defines the additional dependency and ownership checks for parallel task readiness; it does not alter agent delegation policy.

## Quick reference

| Stage | Action | Key output |
|---|---|---|
| 0 | Claim | owner and exclusive file set |
| 1 | Clarify | approved design decision |
| 2 | Specify | validated OpenSpec change |
| 3 | Implement | tested change and ledger |
| 4 | Gate | review and validation evidence |
| 5 | Close | synchronized and archived change |
