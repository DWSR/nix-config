# Brief: nixtest-area-contracts

## Problem

Area flakes own many Nix module, render, package-metadata, and source-contract assertions in JS/TS test files. Their evaluation subjects and input pins belong to each area's isolated flake.

## Current State

Area tests share files and setup with runtime suites, and the area checks intentionally keep evaluation within their owner. See the [shared program research](../../steering/nixtest-migration-research.md) for owner families, special entrypoints, and mixed-test traps.

## Desired Outcome

Every in-scope area-owned Nix contract has a named Nixtest case in its owning area, with the original fixture, platform rule, expected error, and standalone/composed pin identity preserved. The foundation's Home Base pilot counts as its first migrated case; this feature covers the remaining baseline cases. Runtime assertions stay in their existing harnesses.

## Approach

Migrate by area ownership after `nixtest-foundation` passes. Keep area fixtures and lock updates local; classify assertions by tested behavior, split mixed suites without dropping support needed by retained runtime cases, and leave root CI routing and root-host subjects to downstream specs.

## Scope

- **In:** Nix-contract cases in the area-owned JS/TS suites under builders, fabro, fabro-vm, home-base, macos-desktop, agentmemory, pi, mcp, omlx, and opencode; area selectors/locks, per-owner parity records, and standalone/composed evaluation evidence. Reuse existing native Nix fixtures such as LiteLLM/Fly where appropriate; do not rewrite them.
- **Out:** Root `tests/` host and cross-flake assertions, production behavior, broad root CI routing, public runtime suites, build artifact bytes/permissions, loopback and database/process behavior, plugin/application semantics, and upstream package tests.

## Boundary Candidates

- Core reusable modules and HM fixtures.
- Area-specific package metadata and generated Nix values.
- Diagnostic cases and source checks that assert a Nix packaging contract.
- Runtime case preservation in each existing owner.

## Out of Boundary

- Replacing Node in runtime-only tests or removing tools required by their surviving harnesses.
- Root composition aliases, actual host configurations, top-level companion apps, and final required-job cutover.

## Upstream / Downstream

- **Upstream:** `nixtest-foundation` for the pinned runner, manifest, and observation contracts; area-owned flakes and current test fixtures.
- **Downstream:** `nixtest-ci-cutover` for required area matrix routes, baseline-to-replacement evidence, and safe retirement.

## Existing Spec Touchpoints

- **Extends:** No existing behavior spec; the area modules remain governed by their feature specs.
- **Adjacent:** [Program roadmap](../../steering/roadmap-nixtest-migration.md); `flake-repository-layout` defines area isolation, lock sharing, and composed selectors.

## Constraints

- Use declared inputs and the full source capture when sibling paths are required; do not make an area import the root flake or another area's private test tree.
- Each area's standalone flake and composed root resolution must agree on Nixtest source identity and `dir`.
- Preserve system exclusions and runtime checks as distinct outcomes. Do not mark an unbuilt platform as passed.
