---
doc_id: openspec-workflow
doc_revision: 2026-12-12.1
language: en
counterpart: openspec.zh.md
---
# OpenSpec workflow

Mornlea uses OpenSpec to define change scope, observable requirements, design, implementation tasks, and archival context. Agree on what and how to verify before coding, then preserve stable behavior in canonical specifications.

## Setup

The repository uses the `spec-driven` schema. Project context and artifact rules are in `openspec/config.yaml`, and repository rules are in `AGENTS.md`. Run `openspec validate --all --strict --no-interactive` for local validation.

```bash
npm install -g @fission-ai/openspec@1.7.0
openspec --version
```

## When to use it

Use OpenSpec for new milestones or systems, cross-package features/refactors, protocol/save/concurrency/resource-ownership changes, compatibility or performance-boundary changes, and work expected to last more than two days. Spelling, formatting, and disposable validation scripts may be direct changes.

## Standard flow

Proposals state context, goals, non-goals, observable outcome, affected packages and documents, and compatibility, concurrency, and performance impact. Specifications use English normative `SHALL`/`MUST` requirements with decidable Given/When/Then scenarios. Designs describe ownership, dependency direction, boundaries, risks, rollback, rejected alternatives, and validation. Tasks name exact files and commands and remain independently verifiable.

1. Inspect relevant code, tests, and history when context or requirements are unclear.
2. Run `openspec new change <change-name>`. Use `openspec status --change <change-name> --json` to see which artifact is ready and `openspec instructions <artifact> --change <change-name> --json` to get its instructions. Write the proposal, delta specs, design, tasks, and ledger inside the change.
3. Run `openspec instructions apply --change <change-name> --json` and read the returned `contextFiles` and project context. Resolve missing artifacts when the CLI reports `blocked`. When it reports `ready`, follow `tasks.md` and implement changes test-first under the orchestration policy in `AGENTS.md`. When it reports `all_done`, verify acceptance evidence before proceeding to archive.
4. Confirm that implementation matches the specifications and that the change passed its required checks. Validate and archive the change.

```bash
openspec status --change <change-name>
openspec validate --all --strict --no-interactive
openspec archive <change-name>
```

When delta specifications must be published before archival, read `openspec instructions specs --change <change-name> --json`. Apply the selected deltas to the canonical specifications and run strict validation. Record the round's architecture retrospective in the ledger as described in `AGENTS.md`.

Archival merges delta requirements into `openspec/specs/<capability>/spec.md` and moves the complete change to `openspec/changes/archive/`. Do not bulk-rewrite historical changes or plans.

## Planning within OpenSpec

For new or materially revised multi-step plans, the main Agent fully resolves architecture and functional decomposition. Workers implement explicit contracts. Keep the design, interfaces, and trade-offs in `design.md`, task status in `tasks.md`, and linked executable task briefs inside the same change.

A task brief names exact files and dependencies, consumed and produced types, the algorithm and failure and resource boundaries, concrete failing tests and expected outputs, commands, exclusions, and rollback. Before dispatch, verify coverage, matching interfaces, and acyclic dependencies against `openspec/config.yaml`. The main Agent owns architecture, test-oracle selection, and boundary behavior. Existing authorization and the selected execution method control. Verify implementation separately from plan readiness.

## Daily commands

```bash
openspec list
openspec list --specs
openspec status --change <change-name>
openspec show <change-name>
openspec validate --all --strict --no-interactive
openspec doctor
```

Active and canonical planning artifacts are English. Current explanatory documents use an English `*.md` canonical file with synchronized Chinese `*.zh.md` counterpart. Archived changes remain historical evidence.

## Local validation

Run `make install-hooks` to install the local Git pre-commit validation. Run `make local-check` to validate the local baseline without committing.
