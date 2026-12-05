# Brief: nixtest-foundation

## Problem

The repository lacks a native, locked runner for Nix contract cases. Root and area flakes have separate dependency contexts, and ordinary check derivations cannot reliably assert all evaluator diagnostics or inspect every generated file without IFD.

## Current State

The Node harnesses provide assertions over area fixtures, generated outputs, and root host projections. There is no Nixtest pin or shared check adapter. See the [program research](../../steering/nixtest-migration-research.md) for the baseline and upstream behavior.

## Desired Outcome

An owner can define named Nix contract cases, run a focused check without an ambient JS runner, and observe a meaningful failure for mismatches, diagnostics, or empty selection. A Home Base pilot proves the adapter on both supported native ARM lanes and remains separate from deployed outputs.

## Approach

Pin Nixtest at the program-selected immutable source in root and the Home Base pilot, provide caller `pkgs`, serialize the normalized manifest as literal JSON, and keep artifact/evaluator observations explicit. Exclude the test-only dependency from production registry and guest prewarm outputs. Stage test sources separately for offline validation.

## Scope

- **In:** Root and Home Base test-only pin/lock proof; adapter, literal manifest, observation and diagnostic runner; conformance fixtures; production registry/prewarm exclusion; selected check commands; Home Base value and option-diagnostic pilot.
- **Out:** Bulk area migration, real-host root diagnostics, CI-wide routing, and retirement of existing Node assertions. Runtime suites and their dependencies remain unchanged.

## Boundary Candidates

- Locked Nixtest package input and pin verifier.
- Owner-local check adapter and shared protocol conformance.
- Test observation staging and process diagnostics.
- Registry/prewarm exclusion and one area pilot.

## Out of Boundary

- New production package/profile outputs or test input in the host registry, search path, or deployed guest closure.
- Changing the Nix engine, production modules, or existing runtime tests.

## Upstream / Downstream

- **Upstream:** The pinned upstream Nixtest source, root and Home Base check environments, and the existing flake-layout CI jobs.
- **Downstream:** `nixtest-area-contracts` and `nixtest-root-contracts` reuse the proven adapter and pin policy; `nixtest-ci-cutover` consumes the pilot selectors.

## Existing Spec Touchpoints

- **Extends:** None. This implements the foundation phase of the [program roadmap](../../steering/roadmap-nixtest-migration.md).
- **Adjacent:** `flake-repository-layout` owns the general root/area lock and selector conventions; this feature adds a test-only dependency without changing those boundaries.

## Constraints

- Test-only locked inputs do not enter deployed profiles, registry/search paths, guest prewarm, or activation.
- A manifest export failure, empty applicable suite, wrong diagnostic, process failure, or missing staged input is a failure, never a skip.
- Native execution evidence is required on `aarch64-darwin` and `aarch64-linux`; unsupported Intel results remain explicitly evaluate-only or blocked.
