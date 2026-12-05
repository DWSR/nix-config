# Program brief: Nix test migration

## Problem

> Create a spec in a worktree for rewriting all of the nix tests away from typescript/javascript to use https://gitlab.com/TECHNOFAB/nixtest instead.

Contributors maintain Nix evaluation and configuration assertions in Node test harnesses. Evaluator subprocesses and JSON projections make it harder to see which fixture, locked inputs, and system an assertion exercises.

## Current State

Root and area flakes already publish checks. Some Node suites consume Nix values or eval reports; others mix those assertions with real builds, subprocesses, or application logic. [Research](nixtest-migration-research.md) records the baseline and migration seams.

## Desired Outcome

Every repository-owned Nix contract currently asserted in JavaScript or TypeScript has an equivalent Nixtest case. Focused local runs and the existing required gates catch the same regressions without Node for those contracts.

## Approach

Move Nix contract cases into their owning flakes in slices. Prove parity before retiring each legacy case. Split mixed suites by behavior rather than translating runtime tests or moving all case ownership to the root.

## Scope

- **In:** Nix library and module behavior, host and cross-flake wiring, generated values and config, declarative package provenance, and source checks of Nix-specific contracts. This includes positive, negative, disabled, and system-gated cases, even when they share a file with runtime assertions.
- **Out:** Assertions about built bytes or permissions, running packaged tools or scripts, loopback services, SQLite, Git, application or plugin logic, and upstream package tests. Keep their existing coverage, including shared setup used by surviving tests.

## Boundary Candidates

- A shared Nixtest substrate and pin policy.
- Area-owned fixtures and independent checks.
- Root-owned checks of actual host declarations and cross-area composition.
- CI routing, parity evidence, and retirement of unused legacy harness code.

## Out of Boundary

- Changing production behavior, flake layout, Nix engine, host activation, or externally managed CI rulesets.
- Converting tests already written in Nix or removing Node from packages, profiles, or runtime suites that use it.

## Upstream / Downstream

- **Upstream:** [TECHNOFAB/nixtest](https://gitlab.com/TECHNOFAB/nixtest), the locked root and area flakes, and the existing check routing inventory.
- **Downstream:** Contributors, affected-area and root CI, and Fabro validation consumers.

## Existing Spec Touchpoints

- **Extends:** No existing spec. Replaces the assertion harness, not the flake split or feature contracts.
- **Adjacent:** [flake-repository-layout](../specs/flake-repository-layout/brief.md) owns area isolation, pins, and public selector compatibility. Feature specs remain the behavioral reference for their tests.

## Constraints

- Preserve existing selectors, fixture versus real-host coverage, and runner/platform classification.
- Keep the Nixtest dependency test-only. Do not introduce a deployment, real credential, or ambient dependency resolution into the Nix contract lane.

## Decomposition

The implementation sequence and boundaries are recorded in [roadmap-nixtest-migration.md](roadmap-nixtest-migration.md). This file remains the program-level problem and scope; child briefs and approved contracts are their feature source of truth.
