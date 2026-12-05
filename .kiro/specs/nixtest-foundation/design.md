# Design: Nixtest foundation

## Overview

The foundation provides a locked Nixtest runner and a common test contract for root and area owners. A focused Home Base pilot proves literal manifest export, case failure, and test-only isolation before bulk migration.

### Goals

- Run a named, nonempty contract suite through an existing flake check.
- Preserve JSON data and observed diagnostics without mistaking setup errors for expected failures.
- Keep test-only source out of deployed profiles and guest prewarm.

### Non-Goals

- Bulk suite conversion, actual host diagnostics, global CI routing, or retirement of legacy assertions.
- Using Nixtest `script`, `actualDrv`, VM, or snapshot-update tests inside a sandboxed check.

## Boundary Commitments

- **This spec owns:** The root Nixtest pin, Home Base pilot input, local check adapters and conformance fixtures, observation contract, registry/prewarm exclusion, and connected-runner staging proof.
- **Out of boundary:** Other area cases, root actual-host probes, full CI routing, legacy case deletion, production behavior, and external required-check settings.
- **Allowed dependencies:** Root and Home Base locked inputs, their existing `pkgs`, selected Home Base fixture, `checks.<system>`, Python standard library for bounded JSON staging, and upstream Nixtest v1.5.0 at `c4ab29d7964ac1fabca4960aad12fe8c71242077`.
- **Revalidation triggers:** A source revision, manifest shape, observation rule, app platform, cache key, or input-exclusion change requires runner conformance and offline isolation checks on the two native ARM lanes.

## Architecture

### Existing Architecture Analysis

The root and area flakes are native flakes without flake-parts. Each area carries its own lock; the root composes area inputs with `follows`. Home Base's current Tailscale Serve check runs a nested Nix evaluator from a Node test builder. The registry exports non-area flakes, while the Fabro guest prewarms the recursively walked external input graph.

### Architecture Pattern & Boundary Map

Use the upstream Nix library for normalized cases and the upstream Go CLI for comparisons. Owner-local wrappers write literal JSON and guard selection; observations are explicit inputs rather than implicit IFD. The connected worker stages test inputs separately from deployment prewarm.

```mermaid
flowchart LR
    Owner[Locked owner inputs] --> Cases[Selected named cases]
    Cases --> Adapter[Owner check adapter]
    Adapter --> Manifest[Literal JSON manifest]
    Observation[Declared observation] --> Manifest
    Manifest --> Runner[Nixtest CLI]
    Runner --> Check[Focused check result]
    Cache[Test-only staging] --> Owner
```

### Technology Stack

| Layer | Choice | Role | Notes |
|---|---|---|---|
| Test definition | Nixtest v1.5.0 Nix library | Normalize named suites and assertions | Pass the owning `pkgs`. |
| Test execution | Nixtest v1.5.0 Go CLI | Compare exported JSON and return failure status | Build the CLI from the same pinned upstream source and consumer package set. |
| Observation collector | Python standard library | Validate and fill declared `actual` slots | Does not implement equality or Nix evaluation semantics. |
| Package and fixture inputs | Root and Home Base locked flakes | Supply `pkgs`, test sources, fixtures, and platform | No ambient `<nixpkgs>` or unlocked lookup. |

## File Structure Plan

| Path | Responsibility |
|---|---|
| `flake.nix`, `flake.lock` | Root Nixtest source pin and Home Base composed `follows` edge. |
| `flakes/home-base/flake.nix`, `flakes/home-base/flake.lock` | Standalone pilot input, lock, and evaluator companion app. |
| `checks/lib/nixtest.nix` | Root-owned adapter implementation and conformance surface. |
| `checks/lib/nixtest-observe.py` | Bounded JSON observation validation and manifest update. |
| `flakes/home-base/checks/lib/nixtest.nix` | Home Base owner-local adapter with the same contract. |
| `flakes/home-base/tests/nixtest/tailscale-serve.nix`, `coverage.json` | Valid render, first migrated parity row, and selected diagnostic pilot. |
| `tests/nixtest-migration/conformance/` | Pass, mismatch, export, empty-suite, duplicate-ID, and null-observation fixtures. |
| `flake/compat.nix`, `flakes/fabro-vm/scripts/fabro-flake-inputs.nix` | Exclude only the test-only Nixtest edge from host registry and deployment prewarm. |
| `scripts/nixtest-stage-inputs.py` | Stage locked source and required paths in the validation worker's separate store/cache. |
| `tests/flake-layout/`, `tests/ci-workflow/`, `.github/workflows/ci.yml` | Lock/exclusion regressions, test-input staging step, and the existing Home Base pilot lane. |

## Components and Interfaces

| Component | Requirements | Contract |
|---|---|---|
| Owner adapter `mkContractCheck` | 1.1–1.5, 3.1–3.4, 4.1–4.2 | Accepts caller `pkgs`, pinned Nixtest input, selector, explicit modules/args, and optional declared observations; returns a derivation that runs the CLI. |
| Manifest serializer | 1.1–1.4, 2.1 | Serializes `mkNixtestConfig.finalConfig` as literal JSON. It does not use the upstream single-quoted-shell exporter. It rejects duplicate IDs, empty applicable suites, skipped cases, or export errors with selector context. |
| Observation collector | 2.1–2.4, 4.2–4.3 | Replaces only an explicit `(suite, case)` `actual: null` slot in a temporary JSON copy. Missing, duplicate, or extra observations fail, including when the expected JSON value is null. It leaves comparisons to the pinned CLI. |
| Owner evaluator app | 2.2–2.4, 4.2–4.3, 5.2 | Executes one fixed Home Base fixture probe outside the derivation sandbox and emits the declared status/diagnostic value. Spawn, timeout, signal, and unrelated failures remain failures. |
| Connected input stage | 3.1–3.5 | Resolves the locked source and test paths into the validation worker's store/cache; a missing input fails preflight. It is not referenced from deployment outputs. |
| Home Base pilot | 5.1–5.4 | Evaluates the valid Tailscale Serve fixture and one real invalid-option diagnostic through the owner app; no root host or activation is involved. The pilot is Home Base's first parity row and is not duplicated downstream. |

### Manifest and observation contract

`finalConfig` is the authoritative normalized Nix value. Write it with literal JSON and explicit test types; the upstream exporter passes JSON through a single-quoted shell `echo`, which is unsafe for apostrophes. A `unit` observation slot declares `actual = null` before export. The collector identifies the exact suite and test name, parses the observed JSON value, and fills only that slot. It validates one-to-one mappings, suite presence, and a nonempty runnable set before invoking `nixtest --tests`; it passes no skip arguments.

Use `unit` and `assertions` for values available during evaluation or declared generated files. For a diagnostic that needs the evaluator's status or streams, an owner-scoped app evaluates only its locked fixture outside the derivation sandbox, then submits the observed result to the same collector. Root-host probes are owned by the root-contract feature; an area app cannot read a root host or a sibling's private fixture. Do not nest Nixtest `script`, `actualDrv`, VM, or Nix builds inside a sandboxed check.

### Dependency and isolation contract

Use the root `nixtest` pin with the Home Base input following it in the composed root; keep the standalone Home Base input at the same revision and `dir=lib`. Assert exact lock identity, including `narHash`. Filter the exact `nixtest` name from registry exports. The prewarm walk must preserve attribute names long enough to skip the `nixtest` node and its child graph recursively, without filtering sibling inputs.

Worker cache keys include system and lock identity. The existing connected CI setup invokes the stage before offline validation, records the staged lock identity in its runner-local temporary manifest, and makes the pinned test paths available to the matching check and evaluator app. First prove non-test host/metadata commands offline using only deployment prewarm. Then stage the pinned test input and required paths into the actual validation worker cache and prove a focused check offline. Staging failure is a failing prerequisite, not a platform exclusion.

## Requirements Traceability

| IDs | Design contract |
|---|---|
| 1.1–1.5 | Adapter, serializer, selector guards, and explicit platform status. |
| 2.1–2.4 | Typed observations and strict expected-result/diagnostic matching. |
| 3.1–3.5 | Locked pin, registry/prewarm exclusions, isolated staging, and no production credentials. |
| 4.1–4.4 | Native conformance fixtures and required ARM runner evidence. |
| 5.1–5.4 | Home Base valid/invalid fixture pilot on focused selectors. |

## Testing Strategy

- **Adapter:** Passing suite, case mismatch, apostrophe/newline manifest round-trip, export throw, empty suite, duplicate case ID, and a null-valued observation on both native ARM platforms.
- **Observation collector:** Missing, extra, and duplicate observations; valid and invalid JSON; no overwrite outside the selected case.
- **Pilot:** Build the valid rendered fixture check, run the Home Base evaluator app against one invalid locked fixture, and compare the actual diagnostic with a valid control. The check and app use the existing Home Base area lane on both ARM systems.
- **Lock and production isolation:** Verify standalone/composed source identity, registry absence, recursive prewarm exclusion, unchanged unrelated prewarm sources, and the separate connected-worker cache.
- **Offline proofs:** Validate non-test operations with deployment prewarm alone, then run the focused Nixtest pilot from a clean capture after worker-only staging.
