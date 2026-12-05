# Requirements Document

## Introduction

This specification integrates completed area and root migrations into the repository's [existing required checks](brief.md). It governs when legacy Nix-contract assertions can be retired.

## Boundary Context

This specification changes in-repository CI planning and migration cleanup only. It does not modify externally managed required-check settings, enable new runners, or remove runtime/application tests.

## Requirements

### Requirement 1: Per-case parity before retirement

**Objective:** As a maintainer, I want every migrated case linked to observed replacement evidence, so that retiring the old assertion cannot create a coverage gap.

#### Acceptance Criteria

1. When a legacy Nix-contract case is retired, the coverage record shall identify the baseline case, owner, subject, expected behavior, and replacement selector/case.
2. When a case is retired, the replacement shall have executed with a passing valid control and the intended failure cases on the applicable runner.
3. When a baseline case is blocked or lacks a parity proof, the cutover shall retain the legacy case and record the blocker.
4. When a platform is intentionally unsupported or excluded, the record shall state the platform and command without reporting a pass.

### Requirement 2: Existing CI routing

**Objective:** As a contributor, I want a change to an area or root contract to select its replacement check in current CI, so that the committed result protects the migrated coverage.

#### Acceptance Criteria

1. When a change touches a migrated area suite or input, the existing area/system plan shall select its focused contract check and any declared diagnostic companion on applicable runners.
2. When a change touches a migrated root suite, host input, or evaluator probe, the root plan shall select the associated check and any required companion operation.
3. When the Fly-related Nix contract or its fixture changes, the existing native ARM Linux Fly job shall execute its Nix check while retaining the loopback deployment gates.
4. When CI runs the full plan or a scoped plan, both shall select the same required migrated coverage for a given input change.

### Requirement 3: Required failure propagation

**Objective:** As an operator, I want a missing or failing replacement check to fail the existing required result, so that skipped routing cannot appear green.

#### Acceptance Criteria

1. If a planned contract selector is missing, its CI job is skipped unexpectedly, or its execution fails, the required result shall fail.
2. If a root or area companion is declared but absent or unsuccessful, the owning CI selection shall fail.
3. When a contract check reports evaluation-only, platform-excluded, or blocked evidence, the result shall not count it as a pass.
4. When CI has no applicable suite for a changed selector, it shall report the explicit exclusion or routing reason rather than silently treating zero tests as passed.

### Requirement 4: Runtime suite preservation

**Objective:** As a maintainer, I want cleanup to retain mixed Node/runtime coverage, so that this migration removes only Nix-contract assertions.

#### Acceptance Criteria

1. When a JS/TS file contains both migrated Nix cases and in-scope runtime cases, cleanup shall preserve the runtime cases and their fixture inputs.
2. The repository shall retain any JS/TS manifest, helper, or runtime dependency used by a surviving package or test.
3. When a runtime case depends on a generated report or package, its existing gate shall continue to exercise that dependency after Nix-contract retirement.

### Requirement 5: Final cutover audit and instructions

**Objective:** As a contributor, I want a final inventory and concise command guide, so that I can run the remaining Nix contracts without relying on the retired harness.

#### Acceptance Criteria

1. When the migration is complete, the inventory shall account for every in-scope baseline assertion as migrated or retained with a reason.
2. The contributor documentation shall list focused commands, required companion commands, supported systems, platform blockers, and offline staging requirements.
3. When a clean checkout runs a contract check without lock updates, it shall use the recorded dependency sources.
4. If a JS/TS Nix-contract assertion or an unused test-only harness remains, the final audit shall identify the owner and reason.
