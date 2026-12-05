# Brief: nixtest-ci-cutover

## Problem

New area and root Nixtest checks do not protect a change unless existing CI planning selects and builds them. Removing legacy assertions before that route is live could leave regressions uncovered.

## Current State

CI uses an area/system check matrix and a root selector inventory with full and scoped modes, plus dedicated runner lanes and a shared `Required result`. The Node assertions still provide current coverage. See [shared program research](../../steering/nixtest-migration-research.md).

## Desired Outcome

Every migrated area and root contract is exercised by the existing required job for the paths that affect it. Legacy Nix assertions and unused JS-only setup are retired only after mapped replacement execution and surviving runtime tests pass.

## Approach

After area and root selectors exist, update the current inventories and planner/workflow together. Keep the existing runners and required status; do not add another required lane. Maintain a case-level ledger, route root companions with their owning check, and delete only rows marked parity-proven.

## Scope

- **In:** Area/root routing inventories and triggers, scoped/full execution, companion validation and failure propagation, root follows and downstream lock consistency, public selector compatibility, parity-ledger reconciliation, removal of dead Nix assertion cases/support, and final contributor commands/evidence.
- **Out:** New CI provider or external branch-protection change, new required job, replacement of runtime tests or app/package behavior, unrelated CI scope repairs, production/test architecture redesign, and migration of any contract without replacement evidence.

## Boundary Candidates

- Area matrix and existing dedicated area jobs.
- Root full/scoped selectors and diagnostic companion apps.
- Per-owner case parity and retained-runtime gate.
- Post-cutover source and lock audit.

## Out of Boundary

- Changing external GitHub required-check settings or enabling unsupported builders.
- Reporting blocked, evaluate-only, or baseline-failing paths as passing.
- Removing JS dependencies still used by a runtime suite or package.

## Upstream / Downstream

- **Upstream:** `nixtest-area-contracts` and `nixtest-root-contracts` supply selectable checks, root probes, and coverage ledgers.
- **Downstream:** Contributors and current CI/Fabro validation; no further migration spec is implied.

## Existing Spec Touchpoints

- **Extends:** No existing CI feature spec. Keeps current `flake-repository-layout` routing and selector guarantees intact.
- **Adjacent:** [Program roadmap](../../steering/roadmap-nixtest-migration.md) defines migration order and blockers.

## Constraints

- Keep the required status and native platform matrix. Route failures through existing jobs, including the native ARM Linux Fly runtime lane and root Darwin host lane.
- Verify full and scoped planning, selector triggers, and companion-failure handling. Blocked owners retain their legacy assertions.
- Remove runtime manifests, helpers, or tools only after verifying no surviving test or package uses them.
