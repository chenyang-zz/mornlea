# Development governance Specification

## Purpose

Keep shared standards discoverable without duplicating them in tool-specific guides.

## Requirements

### Requirement: Shared guidance has a single index

The root [AGENTS.md](../../../AGENTS.md) SHALL link to each shared standard in [instructions](../../../instructions/). Scoped guides MAY describe local ownership and invariants. Tool-specific entry points MUST resolve to the same guidance.

#### Scenario: A contributor opens the repository

- **WHEN** the contributor follows the root index
- **THEN** the architecture, engineering, documentation and validation standards MUST be accessible without an installed skill or a hosted service

### Requirement: Documented contracts match their sources

The [compatibility matrix](../../../docs/notes/compatibility.md) and its Chinese counterpart SHALL agree with the protocol, storage, ABI and benchmark constants. Maintained language pairs MUST identify the same commands, links and versions.

#### Scenario: A contract version changes

- **WHEN** a documented version differs from the source constant
- **THEN** the documentation audit MUST report the mismatch
