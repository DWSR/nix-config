# Requirements Document

## Introduction

The dendritic repository migration changes root configuration ownership while preserving the published flake and deployed-host contracts. See [brief.md](brief.md) for scope and assumptions.

## Boundary Context

Standalone area flakes remain supported and independently testable; this specification changes root composition, not area internals, service behavior, or host activation.

## Requirements

### Requirement 1: Feature-owned root composition

**Objective:** As a maintainer, I want feature-local configuration across the supported hosts so that a feature's contributions can be reviewed together.

#### Acceptance Criteria
1. When a root feature is added or changed, the repository shall provide a named, discoverable ownership location for its root configuration contributions.
2. When a feature applies to multiple host configuration classes, the repository shall compose its applicable contributions without copying the feature's configuration into each host profile.
3. When a host is evaluated, the repository shall include only the feature groups selected for that host and shall not enable a feature solely because its declaration exists.
4. If a feature group is selected for an unsupported host or system, the repository shall fail evaluation with the group and host or system identified.
5. The repository shall keep package definitions, fixtures, entry points, and standalone area-flake internals outside the root feature-module import set.

### Requirement 2: Public output and host equivalence

**Objective:** As an operator, I want existing commands and configurations to keep working through each migration slice.

#### Acceptance Criteria
1. When a migration slice lands, the root flake shall retain the baseline host, check, app, package, formatter, overlay, library, and default dev-shell selectors on their existing systems.
2. When a published selector is evaluated, the root flake shall preserve its behavior, source pins, and production package provenance except for changes separately approved outside this specification.
3. When a deployed host is evaluated after a slice, the host shall retain its selected services, module settings, Home Manager bindings, builder topology, registry aliases, and secret paths, ownership, modes, and consumer bindings.
4. If two contributors claim the same public selector, root evaluation shall fail with the selector and both claimants identified.
5. If a required published selector disappears, verification shall report its name and shall not report the slice as passing.

### Requirement 3: Independent area-flake contracts

**Objective:** As a contributor, I want area-scoped changes and tests to remain independent of root host evaluation.

#### Acceptance Criteria
1. When an area is evaluated from a checkout, its standalone checks shall remain addressable without evaluating unrelated areas or root hosts.
2. When root composition consumes an area export, it shall retain the area's public selector identity and declared dependency pin context.
3. When a shared dependency pin changes, verification shall detect divergence between the standalone area and composed root dependency identities and identify the affected owner.
4. The root flake shall not require an area to consume root host configuration to run its standalone fixtures.

### Requirement 4: Coverage, CI, and platform truthfulness

**Objective:** As a reviewer, I want migration regressions caught without losing scoped test runs.

#### Acceptance Criteria
1. When a root check is moved, the repository shall retain its existing selector, assertions, and supported-system gate.
2. When a check asserts deployed-host wiring, the check shall continue to evaluate the actual host declaration rather than an area fixture.
3. When a changed path affects feature composition, CI shall select root integration validation while retaining area-scoped dispatch for area-local changes.
4. If a required verification cannot run on an available runner or builder, the verification record shall name the command and blocker without reporting a pass.
5. When a slice is reviewed, the repository shall compare its public selector inventory and affected host/check evaluations against the committed baseline.

### Requirement 5: Staged adoption and contributor contract

**Objective:** As a maintainer, I want a bounded migration and a consistent rule for future features.

#### Acceptance Criteria
1. While the root is partially migrated, each published selector shall have one effective owner and all existing root commands shall remain available.
2. When the migration is complete, the root composition shall not depend on the previous monolithic output assembler for active public selectors.
3. When a contributor adds a root feature, the repository shall document where feature contributions, host selection, standalone area implementation, and integration checks belong.
4. The repository shall document the root-module import boundary and the exceptions for non-module Nix files.
5. The migration shall not activate hosts, deploy services, read secret values, or change credentials.
