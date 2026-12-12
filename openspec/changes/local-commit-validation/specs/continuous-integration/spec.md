## ADDED Requirements

### Requirement: Local validation precedes a commit

The project SHALL supply a repository-local hook installer and staged-tree check. Automatic and manual GitHub Actions workflows SHALL be absent. The hook MUST select tests for the staged paths, reject failed checks and preserve unstaged work. Full host checks SHALL run only on request.

#### Scenario: Partial staging

- **GIVEN** an installed hook and an unstaged correction to an invalid staged change
- **WHEN** a developer attempts to commit
- **THEN** the staged version MUST fail validation and the correction MUST remain untouched

#### Scenario: Native validation

- **GIVEN** a supported host
- **WHEN** the staged tree is validated
- **THEN** static checks MUST run without native dependencies and native checks MUST use libraries built for this tree on the local platform
- **AND** work that depends on a different platform MUST NOT be claimed as verified
