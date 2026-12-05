# Requirements Document

## Introduction

This specification defines a focused test foundation for the [Nix test migration](brief.md). Program-wide scope and Nixtest research are recorded in [the program brief](../../steering/nixtest-migration-brief.md) and [shared research](../../steering/nixtest-migration-research.md).

## Boundary Context

This feature establishes the runner contract and one representative area pilot. It does not convert other area or real-host suites, replace runtime checks, or require deployment credentials, host activation, or a live service.

## Requirements

### Requirement 1: Focused contract results

**Objective:** As a contributor, I want one selected contract suite to produce reliable named results, so that a passing check means its selected cases actually ran.

#### Acceptance Criteria

1. When an applicable contract suite is run, the check shall report an outcome for each selected named case.
2. When a case does not match its expectation, the check shall fail and identify its owner, suite, case, and mismatch.
3. If evaluation or case export fails before the cases run, the check shall fail and preserve the owning selector and evaluator diagnostic.
4. If an applicable suite selects no runnable cases, the check shall fail with an empty-selection diagnostic.
5. If a suite is not applicable on a selected system, the validation record shall identify the platform exclusion instead of reporting a pass.

### Requirement 2: Contract observations and diagnostics

**Objective:** As a reviewer, I want the test to observe the behavior the baseline asserted, so that an unrelated process or store error cannot satisfy a negative case.

#### Acceptance Criteria

1. When a case asserts a generated output, the contract result shall describe the generated output rather than only its input options.
2. When a case asserts an evaluator diagnostic, the result shall distinguish the expected outcome from an unexpected success and an unrelated failure.
3. When a negative case specifies required or forbidden diagnostic text, the check shall fail if those conditions are not met.
4. When a baseline case expects a warning with successful evaluation, the check shall preserve the successful status and its associated result.

### Requirement 3: Reproducible, test-only execution

**Objective:** As an operator, I want contract checks to be reproducible without changing deployed systems, so that adopting the runner has no production dependency impact.

#### Acceptance Criteria

1. When a contributor runs a contract check from a clean checkout, it shall use recorded dependency identities without updating locks or relying on a host-installed JS/TS test runner.
2. When the repository composes the pilot area's standalone inputs, it shall preserve the same recorded test-runner source identity.
3. The test runner and its source shall not appear in deployed profiles, host registry/search-path entries, or the guest's production dependency closure.
4. The contract check shall not require live infrastructure, actual secret values, or host activation.
5. When checks run offline, deployment prewarm alone shall suffice for non-test host operations, and a separate test-only staging step shall supply the test sources and paths without adding them to a deployed closure.

### Requirement 4: Native runner conformance

**Objective:** As a maintainer, I want the foundation check to prove its failure behavior on supported native runners, so that downstream suites can rely on the same contract.

#### Acceptance Criteria

1. When the runner receives valid named cases on a supported native system, it shall report those cases as passing.
2. When the runner receives a mismatching case, empty applicable suite, invalid export, or malformed observation, the check shall fail and identify the associated owner or case.
3. When a diagnostic process cannot start, times out, is terminated, or reports an unrelated failure, the check shall fail rather than treating the result as an expected rejection.
4. The check shall pass on the repository's supported native ARM Darwin and ARM Linux runners before an owner retires a legacy assertion.

### Requirement 5: Home Base pilot parity

**Objective:** As a maintainer, I want a representative area pilot to validate both ordinary Nix values and a negative option case, so that the runner is proven before area migration begins.

#### Acceptance Criteria

1. When the pilot checks a valid Home Base Tailscale Serve fixture, it shall preserve the baseline's rendered contract.
2. When the pilot uses an invalid option fixture, it shall identify the intended diagnostic and shall not accept an unrelated evaluator failure.
3. The pilot shall run as a focused area check without evaluating root host configurations or unrelated area suites.
4. Where the pilot is evaluated on ARM Darwin or ARM Linux, the result shall match the same expected fixture and diagnostic.
