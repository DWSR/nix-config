# Design: Area contract migration

## Overview

Each area moves only the JS/TS cases that assert its Nix contracts into an area-owned Nixtest check. Existing runtime and application cases stay with their current owner and runner.

### Goals

- Preserve area fixture, platform, expected diagnostic, and generated-value coverage.
- Keep standalone evaluation and local execution independent of root host composition.
- Give each area a case-to-selector parity record.

### Non-Goals

- Root host assertions, root output aliases, CI-wide routing, and deletion of legacy cases.
- Replacing application/plugin, package-byte, executable, service, DB, Git, or loopback behavior tests.

## Boundary Commitments

- **This spec owns:** Area-local JS/TS Nix contract cases in builders, fabro, fabro-vm, home-base, macos-desktop, agentmemory, pi, mcp, omlx, and opencode; local Nixtest selectors and locks; and owner-local parity evidence.
- **Out of boundary:** Root `tests/` host/cross-area cases, root aliases, global CI inventories, and retirement work. Existing native Nix tests are inputs, not migration targets.
- **Allowed dependencies:** The foundation's adapter contract, owner `pkgs`, owner inputs and fixtures, and declared area dependencies. An area must not import the root or another area's private test tree.
- **Revalidation triggers:** An area pin, system set, fixture, diagnostic assertion, or selector change requires standalone and composed validation for that area. Changes to CI routing or case retirement are deferred to `nixtest-ci-cutover`.

## Architecture

### Existing Architecture Analysis

Area flakes use native Nix outputs and independent locks. CI builds each selected area's `checks.<system>` on its declared native runner; `area.json` and the inline CI matrix are validated separately. Area JS suites are frequently mixed with runtime tests, including `luac`, local Git/LFS, packaged tools, and subprocess fixtures.

### Architecture Pattern & Boundary Map

Build the refreshed case inventory first, then use one bounded workstream per owner. Keep case modules and one focused selector in each area. Each area consumes a thin local wrapper conforming to the foundation contract and its own locked runner. The Foundation Home Base pilot is already counted in the Home Base coverage record; migrate its remaining cases here. Existing runtime selectors remain separate; no new cross-area test support flake is introduced. If the refreshed inventory requires more than one short task for an owner, split that owner's migration by suite without sharing ownership or deferring its cases to a cross-area task.

```mermaid
flowchart LR
    Area[Area flake] --> Fixture[Owned fixture]
    Fixture --> Cases[Nixtest cases]
    Cases --> Local[Area checks selector]
    Existing[Retained runtime suite] --> ExistingCheck[Existing runtime selector]
    Local --> CI[Later cutover routing]
    ExistingCheck --> CI
```

## File Structure Plan

| Path pattern | Responsibility |
|---|---|
| `flakes/<area>/flake.nix`, `flake.lock` | Declare and lock the test-only source using the owner's package set. |
| `flakes/<area>/checks/lib/nixtest.nix` | Owner-local adapter conforming to the foundation interface. |
| `flakes/<area>/tests/nixtest/<suite>.nix` | Named area cases and fixture subject. |
| `flakes/<area>/checks/nixtest-<suite>.nix` | Focused area derivation that exports and executes only the suite. |
| `flakes/<area>/flake.nix` | Owner-scoped evaluator companion app only where a case requires actual evaluator status/diagnostics. |
| `flakes/<area>/tests/nixtest/coverage.json` | Mapping from baseline case labels to new case IDs and platform status. |
| Existing `flakes/<area>/tests/**` | Keep runtime cases and only the support files they still use. |

Each owner repeats this pattern only where its ledger identifies at least one in-scope JS/TS Nix contract. It does not add selectors merely to create empty suites.

## Components and Interfaces

| Component | Requirements | Contract |
|---|---|---|
| Area case module | 1.1–1.4, 2.1–2.4 | Accepts the area package set and explicitly selected fixtures; exposes stable named cases and preserves the baseline predicates and subject. |
| Area check | 2.1–2.4, 4.1–4.4 | Runs only its area's selected contract suite through the approved foundation adapter; fails on mismatch, empty selection, or export error. |
| Area diagnostic app | 1.4, 4.1–4.4 | Evaluates a fixed area fixture outside the check sandbox when the evaluator's status or diagnostic is itself contractual; does not reach root or sibling host inputs. |
| Area coverage record | 5.1–5.3 | Records owner, baseline case, subject, expected behavior, replacement ID/selector, applicable systems, and evidence state. |
| Retained runtime suite | 3.1–3.3 | Continues to execute existing package/process/application cases with its current fixtures and tool inputs. |

### Case classification

Classify each assertion by the behavior it checks. Module option values, generated config values, declarative package provenance, and Nix-specific source-selection rules are candidate Nixtest cases. A test of binary bytes, permissions, a running process, a protocol, a database, or plugin semantics remains in its runtime suite even when Nix builds the subject. For mixed files, retain shared helpers until all surviving cases have independent inputs.

Expected Nix failures must retain their intended message and valid controls. Read `.assertions` data only when that is what the baseline asserts; it does not replace a checked evaluator failure. Use the foundation's owner-scoped observation protocol for a store-free evaluator result after proving that the fixed area source reaches the same forcing boundary. Label the area check and the required app as one complete local run; a check without its declared diagnostic app does not satisfy coverage.

## Requirements Traceability

| IDs | Design contract |
|---|---|
| 1.1–1.4 | Area inventory, named case modules, same fixture and error semantics. |
| 2.1–2.4 | Owner isolation, system status, and actionable selected failures. |
| 3.1–3.3 | Runtime harness preservation and behavior-based classification. |
| 4.1–4.4 | Focused check contracts and baseline rendering/platform behavior. |
| 5.1–5.3 | Per-owner parity records and blocked-result handling. |

## Testing Strategy

- Run each new area selector and any listed owner-scoped app with the full-capture URI where sibling inputs are declared; run its composed root selector after the downstream root `follows` integration.
- For each area, include a passing case, one known negative case, and the baseline platform gate. Use the complete case ledger to prove generated and direct-only registrations are accounted for.
- Build the inventory before splitting work; map the Home Base pilot row once and cover all remaining Home Base baseline rows here.
- Exercise mixed suites with their retained runtime command and confirm required helpers and fixtures remain present.
- Record Intel evaluate-only and other unavailable lanes as blocked or excluded, never passed.
