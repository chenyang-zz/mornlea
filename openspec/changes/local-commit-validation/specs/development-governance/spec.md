## ADDED Requirements

### Requirement: Repository guidance is independent of installed skills

The project SHALL keep guidance in directory guides and documentation without requiring a tool-specific workflow.

#### Scenario: Clean checkout

- **GIVEN** a new clone with no user-specific skill configuration
- **WHEN** a contributor reads the development procedure
- **THEN** they MUST be able to find the validation and review commands without installing a project skill
