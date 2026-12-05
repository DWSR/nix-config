# Requirements Document

## Introduction

This specification migrates root-host and cross-flake Nix-contract cases to the [Nixtest foundation](../nixtest-foundation/brief.md). See [brief.md](brief.md) and the [shared program research](../../steering/nixtest-migration-research.md).

## Boundary Context

Root contract cases use actual root configurations or composed outputs. Area fixtures cannot stand in for a real host; root checks do not absorb area-owned test cases.

## Requirements

### Requirement 1: Real root subject coverage

**Objective:** As a host integrator, I want Nixtest cases to exercise the root subjects covered by legacy tests, so that local fixture success cannot mask host or cross-area regressions.

#### Acceptance Criteria

1. When a root JS/TS case asserts host or cross-flake Nix behavior, the migration shall provide an equivalent named root case.
2. When a baseline case exercises a real host, guest, or composed output, the replacement shall preserve that subject.
3. When a check uses a synthetic fixture alongside a real subject, the migration shall retain them as distinct case results.
4. If root host configuration is not applicable on a selected system, the validation record shall identify that exclusion without reporting a pass.

### Requirement 2: Evaluator diagnostic parity

**Objective:** As a reviewer, I want negative root cases to fail for the intended reason, so that incidental evaluator errors cannot satisfy a contractual diagnostic.

#### Acceptance Criteria

1. When a baseline case requires a particular evaluator rejection, the replacement shall preserve the relevant status and required diagnostic.
2. When a baseline case requires a successful warning or machine-readable result, the replacement shall preserve that status and result.
3. When a negative case requires forbidden-message checks, the check shall fail if a forbidden diagnostic is present.
4. If a diagnostic probe cannot start or reaches an unrelated error, the check shall report a failure rather than an expected rejection.

### Requirement 3: Root Nix source and artifact contracts

**Objective:** As a maintainer, I want tests of Nix documentation, source wiring, and rendered configuration to keep their real inputs, so that the migrated assertion detects drift in the artifact the user consumes.

#### Acceptance Criteria

1. When a baseline case checks a documented command or source-selection rule, the replacement shall inspect or evaluate that actual source.
2. When a baseline case checks a generated configuration or file, the replacement shall assert against that output rather than only its input attrset.
3. When a baseline source check contains positive and decoy controls, the replacement shall preserve the controls needed to distinguish the intended rule.
4. If a source or output assertion concerns executable behavior, built bytes, or permissions, it shall remain with the runtime suite.

### Requirement 4: Focused root selector compatibility

**Objective:** As a contributor, I want a root contract check to run independently of unrelated cold runtime checks, so that host wiring can be validated locally.

#### Acceptance Criteria

1. When a contributor selects one root Nix contract check, it shall not require unrelated application/runtime suites.
2. When a root check is exported, the repository shall preserve its baseline public selector and supported systems.
3. When a root contract requires separate evaluator execution, the local command shall identify the companion operation required for complete coverage.
4. If an applicable selection contains no runnable case, the check shall fail rather than pass.

### Requirement 5: Host and runtime safety boundary

**Objective:** As an operator, I want tests of host contracts not to mutate a host or its credentials, so that validation remains safe and reproducible.

#### Acceptance Criteria

1. The root contract checks shall not activate or switch a host configuration.
2. The root contract checks shall not require an actual secret value or live service credential.
3. When a root suite includes runtime tests, the migration shall retain them in their current harness and keep their execution inputs separate from the Nixtest-only projection.
4. When a root check uses a platform-specific runner, the validation result shall distinguish a blocked runner from a passed check.
