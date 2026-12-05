# Design: Root contract migration

## Overview

Root-owned Nixtest cases assert actual host and cross-flake Nix contracts. A small set of lazy companion probes preserves evaluator diagnostics that cannot be represented by a Nix assertion value alone.

### Goals

- Keep root hosts and composed outputs as the subjects of the existing root cases.
- Make focused contract checks independent of cold application/runtime checks.
- Preserve root check names and the existing platform classification.

### Non-Goals

- Bulk migration of area fixtures, global CI routing, or deletion of legacy cases.
- Host activation, live infrastructure, and application/runtime behavior.

## Boundary Commitments

- **This spec owns:** Root `tests/` and `checks/integration/` assertions about actual hosts, guests, composed outputs, Nix-specific source contracts, root Nixtest check selectors, and required real-host evaluator probes.
- **Out of boundary:** Area-owned fixtures and locks, CI inventory/workflow changes, runtime suite migration, production modules/behavior, and external branch protection.
- **Allowed dependencies:** The foundation runner/observation contract, root locked inputs, existing `self.*Configurations` and area outputs, and existing check builder inputs. Root may import declared area outputs but may not substitute their fixture for a real root subject.
- **Revalidation triggers:** Root host composition, lock/source changes, diagnostic probe selection, case laziness, or public selector changes require a focused root evaluation and companion run before retirement.

## Architecture

### Existing Architecture Analysis

The root flake merges owned check names and aliases selected area checks. Integration checks can evaluate `self.*Configurations` and create projections before a builder runs. Some current root test directories run Node, build package outputs, or require nested Nix; a single directory invocation is not a focused Nix contract gate.

### Architecture Pattern & Boundary Map

The root owns test-only case modules against actual host/configuration subjects. Ordinary typed cases run through the foundation adapter in a focused check derivation. Only diagnostics that require normal store access are evaluated by a named top-level companion. These outputs are lazy and case-scoped.

```mermaid
flowchart LR
    Root[Root host or composition] --> Probe[Lazy case projection]
    Probe --> Cases[Root Nixtest suite]
    Cases --> Check[Focused root check]
    Probe --> Companion[Selected diagnostic companion]
    Companion --> Result[Root selector result]
    Runtime[Retained runtime suite] --> Existing[Existing runtime check]
```

## File Structure Plan

| Path | Responsibility |
|---|---|
| `tests/nixtest-migration/root/<family>.nix` | Root-owned named case modules and exact fixtures. |
| `tests/nixtest-migration/coverage/root-<family>.json` | Baseline case mapping, host subject, platforms, and replacement evidence. |
| `checks/lib/nixtest.nix`, `checks/lib/nixtest-observe.py` | Use the foundation adapter and collector contract for root cases. |
| `checks/integration/<family>.nix` | Keep existing production-host projections; add focused inputs only where the root check needs them. |
| `flake/outputs.nix` | Publish lazy root Nixtest checks and per-case probe outputs without changing production config. |
| `flake.nix` | Use only the foundation's declared root Nixtest input. |
| Existing `tests/<family>/*.test.*` | Retain runtime cases and shared harness support until cutover. |

## Components and Interfaces

| Component | Requirements | Contract |
|---|---|---|
| Root case module | 1.1–1.4, 3.1–3.4 | Receives an actual root host/guest or composed output projection and the exact fixture/control needed for one contract family. |
| Focused root check | 2.1–2.4, 4.1–4.4 | Exports and runs one selected root case set; preserves check selector and applicable systems and does not depend on unrelated runtime outputs. |
| Lazy evaluator probe | 2.1–2.4, 5.1–5.4 | Exposes one fixed root diagnostic input per declared case and evaluates only when its companion command is invoked. Root case enumeration and unrelated selectors shall not force it. It does not activate or switch a host. |
| Root companion app | 2.1–2.4, 4.3, 5.1–5.4 | Runs the declared frozen root evaluator probes with normal store access, no lock updates or IFD; it propagates mismatch, unexpected success, unrelated error, timeout, and missing probe. |
| Runtime case suite | 5.3 | Keeps existing package, byte, permissions, signer, database, loopback, and process tests on their current inputs and order. |

### Diagnostic observation contract

The baseline manifest defines expected status, required and forbidden patterns per stream, and optional structured output. A valid control must reach the same evaluator boundary. Treat failure to spawn, timeout, signal, store setup error, or unrelated Nix diagnostic as a failure, not the expected rejection. Preserve the missing-builder-pin success/warning separately from malformed-pin rejection. Bound logs and redact secret-shaped values.

Nixtest continues to own JSON comparison and case reporting; the companion only collects and validates the declared observation. Do not use `tryEval` for stderr, use an assertion-list value as proof of CLI rejection, or call a nested evaluator inside a sandboxed `runCommand`.

## Requirements Traceability

| IDs | Design contract |
|---|---|
| 1.1–1.4 | Real root host/guest cases and unique synthetic/production case IDs. |
| 2.1–2.4 | Expected status/diagnostic observation and safe failure behavior. |
| 3.1–3.4 | Actual source/output checks and runtime separation. |
| 4.1–4.4 | Focused check, compatible selector, companion command, empty-case guard. |
| 5.1–5.4 | No activation, secrets, or skipped platform failures. |

## Testing Strategy

- Verify host fixture and real host as separate cases; include positive control for each diagnostic family.
- For Git MCP host negatives, verify the expected option failure and the existing non-stack-overflow control with MCP on and off as applicable.
- For LiteLLM catalog negatives, map every validation case to the real catalog evaluator's expected status/message and retain the independent valid projection control.
- For personal builder pins, assert the missing-pin warning retains successful output and malformed keys fail with the specified message.
- For README/source and rendered artifacts, inspect the real documented source/output rather than duplicated expressions or input attrsets.
- Confirm root check `.drvPath` evaluation and actual check execution independently; run every companion in the same selection as its owner.
- Assert that listing the focused check or forcing one probe does not evaluate unrelated root host or companion thunks.
