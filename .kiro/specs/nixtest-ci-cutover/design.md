# Design: Nixtest CI cutover

## Overview

The cutover connects completed area and root selectors to existing CI routing and retires only case-mapped Nix assertions after replacement execution. Existing runtime checks continue to provide their current behavior coverage.

### Goals

- Route every migrated check through an existing required job in both full and scoped plans.
- Make a missing/failing companion visible to the shared required result.
- Reconcile the parity ledger before deleting legacy Nix cases or unused helpers.

### Non-Goals

- New CI providers or required jobs, external branch-protection changes, and unsupported runners.
- Deleting runtime tests or broadening Nix test migration scope.

## Boundary Commitments

- **This spec owns:** CI matrices and triggers, root selector/companion validation, composed root `follows`, full/scoped execution, ledger reconciliation, migration cleanup, and contributor run guidance.
- **Out of boundary:** Test case implementation (area/root specs), production host behavior, external GitHub settings, and unrelated CI inventory repairs. This spec verifies the in-repository `Required result` job; it does not gate retirement on external branch-protection configuration.
- **Allowed dependencies:** Completed area and root check selectors, their owner ledgers, the existing `area-checks` matrix, root planner/catalog, current native runners, and `Required result`.
- **Revalidation triggers:** Any new selector, file trigger, companion field, lock edge, system mapping, or cleanup changes the routing regression matrix and must be retested in scoped/full CI.

## Architecture

### Existing Architecture Analysis

CI validates a complete area/system inventory before applying a change plan. Root checks use `.github/ci-root-checks.json` and full/scoped modes; selected root checks build in the existing Darwin job. Area rows use native runners. The shared `Required result` rejects a planned failed or unexpectedly skipped job. No test-file auto-discovery exists.

### Architecture Pattern & Boundary Map

Update the inventory and planner as one contract. Area selectors route through the current area matrix and dedicated lanes. Root selectors pair with an optional, validated companion app. Retirement is case-by-case and downstream of observed CI evidence; runtime checks remain routed alongside as before.

```mermaid
flowchart LR
    Change[Changed paths] --> Plan[Scoped or full plan]
    Plan --> Area[Area check matrix]
    Plan --> Root[Root check selector]
    Root --> App[Required companion app]
    Area --> Result[Required result]
    Root --> Result
    App --> Result
    Ledger[Owner parity ledger] --> Retire[Retire mapped Nix cases]
    Result --> Retire
```

## File Structure Plan

| Path | Responsibility |
|---|---|
| `.github/workflows/ci.yml` | Extend existing area check arrays and run selected root companions in full/scoped modes; keep current required job. |
| `.github/ci-root-checks.json` | Declare root selector owners, exact trigger paths, and optional companion app names. |
| `scripts/ci-plan.py`, `tests/ci-workflow/` | Validate selector/companion mapping and path planning, including missing/failing companion cases. |
| `scripts/flake-scope.py`, `tests/flake-layout/` | Validate shared root/area Nixtest source identity and `dir`, area selector inventory, and composed `follows`. |
| `flake.nix`, `flake.lock` | Add root follows edges for migrated areas and keep one test-source identity in the composed graph. |
| `tests/fly-app/fixture/flake.lock` | Preserve the external consumer's composed pin identity with full source capture. |
| `tests/nixtest-migration/coverage/` | Merge and audit owner ledgers; retain blocked and excluded evidence states. |
| `.kiro/specs/nixtest-ci-cutover/` | Implementation tasks and final boundary evidence for this phase. |
| `docs/flake-layout.md`, `docs/nixtest.md` | Focused commands, platform status, offline staging, and executed-vs-evaluation-only distinctions. |
| Existing `tests/**/*.test.*` and manifests | Remove only mapped Nix assertions and setup no remaining runtime/package consumer uses. |

## Components and Interfaces

| Component | Requirements | Contract |
|---|---|---|
| Area matrix | 2.1, 2.3–2.4, 3.1–3.4 | A touched area case/input selects its new area check and any companion on applicable native rows; unsupported systems remain explicitly blocked/excluded. |
| Root selector catalog | 2.2, 3.1–3.4 | Maps check name, owner, trigger paths, and optional companion app. Companion names follow `nixtest-eval-<check>` and resolve to an app in both root modes. |
| Planner/workflow | 2.1–2.4, 3.1–3.4 | Uses exact selected names for full and scoped plans; missing selector/app or nonzero app result fails the same required job. |
| Lock parity audit | 1.1–1.4, 5.3 | Checks root, area, composed, and Fly fixture locks for the expected source revision, `narHash`, `dir`, and follows edge. |
| Cutover ledger | 1.1–1.4, 4.1–4.3, 5.1–5.4 | Retires only `ported` rows with passing focused and selected-CI evidence; keeps `retained`, `blocked`, and `excluded` rows with reasons. |

### Routing rules

Use existing native jobs only. Add area selectors and owner-scoped area diagnostic apps to the current area plan, root selector triggers to the root catalog, and companion execution for the matching planned root selector. The Fly Nix-input case runs in the existing native ARM Linux Fly job, which continues its loopback and credential tests. Do not add a lane or count an empty/filtered list as success.

The broad full-trigger rules and unrelated check exclusions remain unchanged except for paths/selectors required by this migration. Recheck the discovered `no-direct-sops-unit-paths` routing drift on the implementation base; it is not owned by this feature. Report external branch-protection state as out-of-repository context without making it a retirement prerequisite.

### Retirement rules

For each ledger row, keep the old assertion until its replacement has executed with a valid control and the intended failure cases on applicable systems. Retain all runtime cases and dependencies in mixed files. Remove shared JS/MJS support only after repository references prove it unused. If any row is blocked, retain only that row and its necessary harness; do not claim migration completion for the owner.

## Requirements Traceability

| IDs | Design contract |
|---|---|
| 1.1–1.4 | Owner coverage ledger and explicit blocked/excluded state. |
| 2.1–2.4 | Exact path routing, full/scoped parity, Fly and companion execution. |
| 3.1–3.4 | Failure propagation through the existing required result. |
| 4.1–4.3 | Retain mixed runtime code, fixtures, and current gates. |
| 5.1–5.4 | Complete audit, local run instructions, lock, and final reference check. |

## Testing Strategy

- Run area and root planner fixtures for changed test, case module, driver, flake lock, root lock, area lock, and companion-app paths.
- Compare full and scoped selected names for the same path changes; fail tests on missing companion and failing companion.
- Verify full and scoped area plans execute each selected area check with its declared companion, and that unrelated area apps are not launched.
- Verify the Fly Nix contract and loopback deployment checks both run on the native ARM Linux job.
- Validate root/area standalone and composed lock identity plus the Fly consumer's full-capture lock.
- Reconcile each ledger row against actual execution output and references; verify retained runtime commands after removing any Nix assertion.
