# Requirements Document

## Introduction

This specification migrates area-owned Nix-contract cases in JS/TS test suites to the [Nixtest foundation](../nixtest-foundation/brief.md). See [brief.md](brief.md) and the [shared program research](../../steering/nixtest-migration-research.md).

## Boundary Context

An area case tests the feature fixture owned by that area. Root tests of real hosts or composed outputs stay with the root-contract specification; built-artifact, process, service, and application assertions stay in their runtime harnesses.

## Requirements

### Requirement 1: Area Nix contract coverage

**Objective:** As an area maintainer, I want every in-scope Nix contract case represented by Nixtest, so that legacy assertions can be retired without losing behavior coverage.

#### Acceptance Criteria

1. When a JS/TS case in an area-owned suite asserts an area Nix contract, the migration shall provide an equivalent named case in that area.
2. When the baseline registers generated or platform-gated cases, the migration shall account for every registered case and its applicability.
3. When a baseline case checks a positive or negative fixture, the replacement shall preserve the same fixture subject and expected result.
4. When the baseline case asserts a specific evaluator message, the replacement shall preserve the intended message and distinguish unrelated evaluation errors.

### Requirement 2: Area ownership and isolation

**Objective:** As a contributor, I want to run the migrated contract suite inside its area boundary, so that unrelated flakes and root hosts are not required for local validation.

#### Acceptance Criteria

1. When a contributor selects an area contract check, it shall evaluate only that area and its declared inputs.
2. When the area needs a sibling source, it shall resolve that source through a declared dependency and the documented full source capture.
3. When the root composes an area check, the composed contract shall use the same test-runner source identity as the standalone area.
4. If a test cannot run on the selected platform, the validation result shall identify it as excluded or blocked rather than passed.

### Requirement 3: Runtime suite preservation

**Objective:** As an area maintainer, I want runtime tests to remain in their current harness, so that migrating Nix contracts does not remove packaged-tool or application behavior coverage.

#### Acceptance Criteria

1. When a legacy file mixes Nix assertions with runtime cases, the migration shall retain all runtime cases and their required fixtures.
2. When a retained runtime suite uses a JS/TS manifest or helper, the repository shall keep it while a surviving test or package depends on it.
3. When a packaged artifact, process, service, database, loopback interaction, or application/plugin behavior is under test, the migration shall not classify that behavior as an area Nix contract solely because Nix built the subject.

### Requirement 4: Comparable area check behavior

**Objective:** As a reviewer, I want a selected area check to give actionable failures, so that a regression in the new assertions is visible.

#### Acceptance Criteria

1. When an area case mismatches, the check shall report its area, suite, and case and return a failing result.
2. If a required case selection is empty or export fails, the check shall fail instead of succeeding with no cases.
3. When an area suite asserts rendered values, it shall compare the live or declared generated output that the baseline covered.
4. When a case depends on a platform predicate, the suite shall preserve that predicate in its result classification.

### Requirement 5: Per-area parity evidence

**Objective:** As an area maintainer, I want the migration's coverage and platform evidence recorded per owner, so that each suite has a clear cutover state.

#### Acceptance Criteria

1. When an area case is marked migrated, its record shall link the baseline case to a named replacement and focused check.
2. When an area check is unavailable on a supported runner, the record shall name the command and blocker without reporting a pass.
3. The area suite shall remain beside its legacy runtime coverage until the downstream cutover selects the replacement and validates both paths.
