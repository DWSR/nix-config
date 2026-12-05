# Brief: nixtest-root-contracts

## Problem

Root tests assert real host configuration, cross-area composition, generated outputs, and Nix-specific source contracts. Replacing them with area-fixture cases would not preserve the production subject or some exact evaluator diagnostics.

## Current State

Root Node suites mix host/render assertions, source checks, generated artifacts, runtime tools, and subprocess behavior. Some negative tests are direct-only; a few depend on actual evaluation status or stderr. See [shared program research](../../steering/nixtest-migration-research.md).

## Desired Outcome

Every root-owned Nix contract is represented by a named Nixtest case using the actual host or composed subject. Diagnostic cases that require normal-store evaluation have a lazy, explicit companion probe; runtime behavior remains in the current suites.

## Approach

Use the adapter from `nixtest-foundation` with root-owned case modules. Export only the per-case probes required to preserve evaluator diagnostics and rendered artifacts. Preserve root public check names and exact test subjects; do not migrate CI-wide required-job routing or delete legacy assertions before the final cutover phase.

## Scope

- **In:** Nix contract cases in root `tests/` and `checks/integration/`, real host and cross-flake projections, root Nixtest selectors, lazy evaluator probes, and parity evidence for root suites.
- **Out:** Area fixture cases and locks, application/runtime behavior, changes to production host semantics, changes to external CI rulesets, global area matrix rewiring, and legacy test retirement.

## Boundary Candidates

- Root actual-host projections and diagnostic probes.
- Root cross-area/configuration checks and public-selector compatibility.
- Nix-specific source and rendered-artifact observations.
- Retained runtime test dependencies and entrypoints.

## Out of Boundary

- Substituting standalone area fixtures for deployed host or guest configurations.
- Running host activation, live infrastructure, or real secrets.
- Migrating the area-owned assertion suites.

## Upstream / Downstream

- **Upstream:** `nixtest-foundation` and the existing root flake outputs and feature configurations.
- **Downstream:** `nixtest-ci-cutover` consumes root selectors and diagnostic companions and gates deletion of matching legacy assertions.

## Existing Spec Touchpoints

- **Extends:** No production behavior spec. Feature specifications remain the assertion contract for their root integrations.
- **Adjacent:** [Program roadmap](../../steering/roadmap-nixtest-migration.md); `flake-repository-layout` owns selector and root/area composition compatibility.

## Constraints

- A false assertion record is not proof of a failing checked evaluator boundary. Preserve the actual error, warning status, diagnostic stream, and valid control where those are contractual.
- Keep case and probe selection lazy so listing unrelated checks does not evaluate host paths.
- Keep runtime suites, signer deadlines, package checks, and loopback/database gates in their existing owners.
