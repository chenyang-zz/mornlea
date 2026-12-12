# continuous-integration Specification

## Purpose

Define reproducible checks that protect local commits, preserve unstaged work and identify the platform and content under test.

## Requirements

### Requirement: Local validation precedes a commit

The project SHALL supply a repository-local hook installer and staged-tree check. Automatic and manual GitHub Actions workflows SHALL be absent. The hook MUST reject failed checks and preserve unstaged work.

#### Scenario: Partial staging

- **GIVEN** an installed hook and an unstaged correction to an invalid staged change
- **WHEN** a developer attempts to commit
- **THEN** the staged version MUST fail validation and the correction MUST remain untouched

#### Scenario: Native validation

- **GIVEN** a supported host
- **WHEN** the staged tree is validated
- **THEN** static checks MUST run without native dependencies and native checks MUST use libraries built for this tree on the local platform
- **AND** work that depends on a different platform MUST NOT be claimed as verified

### Requirement: Hook installation and candidate isolation

The installer SHALL affect only this clone, be repeatable and refuse conflicting hook settings. The hook MUST validate a temporary checkout of the index, preserve the caller's files and reject changes to the index during validation.

#### Scenario: A developer has a custom hook

- **GIVEN** an existing hooks path or an active hook in the default directory
- **WHEN** installation would shadow it
- **THEN** installation SHALL fail without changing the hook configuration

#### Scenario: A generated file differs

- **WHEN** a local check modifies a tracked output in the candidate
- **THEN** the hook MUST reject the commit and remove the temporary checkout

### Requirement: Static and native checks are ordered

Every candidate SHALL pass tool checks, formatting, strict OpenSpec validation, agent-hook tests, comment and architecture audits, package inventory, frontend type checking, tests and build comparison. The Rust gate MUST include locked builds, Clippy, tests and previous-runtime compatibility. Native generators MUST run after the host build.

#### Scenario: A required command fails

- **WHEN** a tool, build, audit, comparison, test or integration fails
- **THEN** local validation MUST return failure without silent retries or accepting cached results as proof of success

### Requirement: Host checks preserve artifact identity and coverage

Native artifacts SHALL be verified against the candidate revision, platform, relative paths and digests before use by platform consumers. Linux amd64 MUST check the server bundle and supported package inventory. macOS MUST exercise the desktop distribution and client integration. Both MUST run applicable Go vet and race coverage, server and companion integration, and the native asset audit.

#### Scenario: A manifest belongs to a different candidate

- **WHEN** the host verifies a mismatched artifact
- **THEN** the consumer MUST fail before staging the library or executing a dependent check

#### Scenario: The real-time probe runs

- **WHEN** a macOS candidate runs client integration
- **THEN** it SHALL exercise the bounded eight-session probe outside race instrumentation
- **AND** incomplete reports, lost inputs and actual overflows MUST remain failures

### Requirement: Godot checks follow project inputs

The local runner MUST check project structure and rollback boundaries. On macOS arm64, a change to the Godot project, native or shared inputs, assets, relevant Go modules, builds or validation scripts SHALL also require editor and Python runtime preparation, native build, Python checks, headless smoke and exported offline verification.

#### Scenario: Legacy startup remains independent

- **WHEN** invoking the ordinary build, run, test or companion targets
- **THEN** they MUST remain independent of the Godot editor and runtime
