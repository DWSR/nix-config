# Roadmap: Nixtest migration

## Overview

Replace JS/TS assertions about Nix contracts with Nixtest cases across the root flake and area flakes. Preserve runtime and application tests, their dependencies, and the existing CI required result. The program-wide scope and researched baseline are in [nixtest-migration-brief.md](nixtest-migration-brief.md) and [nixtest-migration-research.md](nixtest-migration-research.md).

## Approach Decision

- **Chosen:** Establish and prove a locked test-only runner and adapter, migrate area-owned tests and real root-host contracts in separate ownership slices, then integrate routing and retire only parity-proven legacy assertions.
- **Why:** The source inventory includes 144 test files, mixed runtime suites, independent root and area lock contexts, and a handful of checks whose actual stderr is contractual. Owner-local checks preserve fixture/host boundaries; a staged cutover lets each legacy gate stay in place until its replacement has executed in the required job.
- **Rejected alternatives:** A single ~30-slice implementation spec crosses too many independent owners. Translating every JS/TS suite would move application behavior into a Nix runner and expand the user-approved scope.

## Scope

- **In:** Replacing repository-owned Nix evaluation, module, host wiring, generated-value, declarative package, and Nix-specific source-contract assertions; pinning and exercising Nixtest; and preserving required signals through parity, routing, and cleanup.
- **Out:** Tests of built bytes, permissions, executable behavior, services, databases, Git, runtime/plugin/application behavior, upstream package tests, and tests already written in Nix. These remain in their current harnesses.

## Constraints

- Pin Nixtest at the researched immutable revision and provide the caller's locked `pkgs`; preserve per-area standalone resolution and composed root consistency.
- Keep test-only source and store paths out of deployed profiles, the host registry/search path, and the Fabro guest prewarm closure. Use worker-local staging for offline test runs.
- Require parity and selected CI evidence before retiring each legacy assertion. Preserve Intel evaluate-only and all existing platform qualifications as blocked/excluded, never a pass.

## Boundary Strategy

- **Why this split:** Runner and isolation can be proven with one pilot. Area flakes own isolated test subjects and locks; root owns real host/cross-area contracts. CI routing and global cleanup wait until both implementations exist.
- **Shared seams to watch:** Root pin/follows and area locks; root aliases to composed area checks; test-only input exclusion in registry and recursive prewarm; root and area case ledgers; the shared CI matrix, root selector map, and `Required result`. Area migration work leaves root CI wiring to the cutover spec.

## Specs (dependency order)

`updated_at`: 2026-12-09.

- [x] nixtest-foundation -- Establish the test-only pin, literal-manifest runner adapter, observation and diagnostic protocol, isolation, and a Home Base pilot. Dependencies: none. **Status:** merged; the Home Base pilot and evaluator are wired into CI.
- [x] nixtest-area-contracts -- Migrate Nix contract cases owned by area flakes, preserving separate runtime suites. Dependencies: nixtest-foundation. **Status:** implemented and validated; per-owner parity records and reconciliation artifacts are ready for `nixtest-ci-cutover`.
- [x] nixtest-root-contracts -- Migrate root real-host and cross-flake Nix contract assertions, with lazy probes for contractual evaluator diagnostics. Dependencies: nixtest-foundation. **Status:** tasks-approved; implementation not started.
- [x] nixtest-ci-cutover -- Route migrated check selectors through existing required jobs, prove parity for each owner, and retire only mapped legacy contract assertions. Dependencies: nixtest-area-contracts, nixtest-root-contracts. **Status:** tasks-approved; implementation not started.
