# Design: dendritic-repository-migration

## Overview

The root flake becomes a flake-parts configuration whose feature-named modules contribute to selected hosts and published outputs. Standalone area flakes remain separate inputs with their current test and lock contracts.

### Goals

- Move active root composition out of `flake/outputs.nix` into feature-owned top-level modules.
- Preserve root selector, real-host, area-scope, and pin contracts after every slice.

### Non-Goals

- Rewrite the 16 area flakes or their internal lower-level modules; deploy or switch hosts; alter service behavior.

## Boundary Commitments

### This Spec Owns

- The root module import boundary, typed feature/host contribution options, host selection, and the root output publisher (Requirements 1 and 5).
- Composition of published selectors and compatibility verification (Requirements 2 and 4).

### Out of Boundary

- Area-owned packaging, reusable area modules, standalone fixtures, and their independent lockfiles. Existing feature specs retain runtime semantics; operators own activation.

### Allowed Dependencies

- Root modules may consume named `inputs.area-*` exports and existing `configurations/`, `checks/`, `overlays/`, `flake/compat.nix`, and `flake/dev.nix` helpers. Areas must not import root modules or root host configurations.
- `flake.nix` imports the root module entry; `modules/default.nix` lists its top-level modules explicitly. The source checkout and declared area dependencies supply paths; do not derive imports from `self`, `config.flake`, or the entire Nix tree.

### Revalidation Triggers

- Any change to the root selector schema, host selection, area dependency pins, nested Home Manager argument forwarding, or real-host check subject requires selector baseline, pin, and affected-host checks to be rerun.

## Architecture

### Existing Architecture Analysis

`flake/outputs.nix` currently publishes all root outputs in one hand-written function; `flake/compat.nix` checks duplicate area/check origins. Root host declarations, area aliases, and checks migrate into root modules, while area exports and original lower-level module implementations remain intact. `tests/flake-layout/compat.test.py` asserts the old root delegation text and needs a contract-preserving update.

### Architecture Pattern & Boundary Map

```mermaid
flowchart TB
  Root[Root flake] --> Engine[Root module evaluation]
  Engine --> Features[Feature modules]
  Engine --> Hosts[Host selection]
  Engine --> Publisher[Output publisher]
  Features --> Bindings[Deferred host modules]
  Hosts --> Bindings
  Hosts --> Configs[Darwin and NixOS hosts]
  Publisher --> Outputs[Public selectors]
  Areas[Standalone area flakes] --> Features
  Configs --> Integration[Real host checks]
  Outputs --> Integration
```

Dependency direction: area exports and root helpers → feature contributions → host selection and output publisher → flake outputs and integration checks. A feature file may define contributions for multiple classes; only a host selector chooses which features to instantiate. `flake-parts` is the only new root runtime dependency; use the pinned version recorded by the updated root lock, not an unpinned transitive input.

### Technology Stack

| Layer | Choice | Contract |
| --- | --- | --- |
| Root evaluation | Pinned `flake-parts` via `mkFlake` | Explicit `systems`: `aarch64-darwin`, `x86_64-darwin`, `aarch64-linux`. |
| Lower-level composition | Nixpkgs `lib.types.deferredModule` | Merge fragments under declared feature names before host selection; preserve lower-level module arguments. |
| Compatibility | Existing `flake/compat.nix` and baseline checks | Name-only owner-aware collision checks and exact published selector names. |

## File Structure Plan

### Directory Structure

```text
modules/
  default.nix                 # Explicit root-only import list
  schema.nix                  # Feature contribution and export option types
  hosts.nix                   # Four host constructors and feature selection lists
  publish.nix                 # Single root selector publisher with origin checks
  features/
    host-base.nix             # Shared Darwin, Home Manager and NixOS base bindings
    builders.nix              # Builder and Lima root bindings
    fabro.nix                 # Fabro guest, sandbox and gateway bindings
    desktop.nix               # Desktop, editor and personal HM bindings
    agents.nix                # OpenCode, MCP, Pi, AgentMemory and SDD bindings
    services.nix              # oMLX, SQLite backup and LiteLLM bindings
    fly.nix                   # Fly app and image selector contributions
    tooling.nix               # Repository overlay, formatter, shell, package and check contributions
```

`features/` files are root top-level modules; split a file by feature when it becomes too large, preserving its declared contribution names. `modules/default.nix` lists only this tree's top-level modules. No area flake, package constructor, fixture, or `configurations/**` file is auto-imported.

### Modified Files

- `flake.nix`, `flake.lock`: add the direct `flake-parts` input and use `mkFlake`; retain existing area inputs and `follows` edges.
- `flake/outputs.nix`: interim legacy export provider with shrinking selector set; remove when no public selector depends on it. `flake/compat.nix`: extend owner-aware named export checks and exclude the new root-only `flake-parts` input from host registry/search-path publication while preserving incumbent aliases.
- `configurations/{common-darwin,personal,mac-builder,linux-builder,fabro-vm}/**`, `home-manager/common/default.nix`: retain host-specific and area-local implementations; transfer cross-host selection/import wiring to root features without changing rendered options or `specialArgs`/`extraSpecialArgs`.
- `overlays/default.nix`, `flake/dev.nix`, `checks/repo.nix`, `checks/integration/**`: remain implementation helpers or check subjects; move publication/host selection only, not their bodies.
- `tests/flake-layout/{baseline_check.py,compat.test.py,flake_scope.test.py}`, `tests/ci-workflow/ci.test.py`, `.github/ci-root-checks.json`, `scripts/ci-plan.py`: assert root ownership, selector equivalence, origin collisions, pin identity, and new `modules/**` CI triggers without relaxing existing coverage. Keep `tests/flake-layout/baseline.json` as the incumbent contract; permit only the new direct root engine pin as an explicit additive exception to pin inventory checks.
- `docs/flake-layout.md`: document root module convention alongside area-scoped commands; update contributor guidance referencing root output assembly.

## Components and Interfaces

| Component | Responsibility | Requirements |
| --- | --- | --- |
| Root engine (`flake.nix`, `modules/default.nix`) | Evaluate only explicit root module imports. | 1.1, 1.5, 3.1, 5.4 |
| Contribution schema (`modules/schema.nix`) | Type feature-to-host contributions and per-origin exports. | 1.2, 1.3, 1.4, 5.1 |
| Feature modules (`modules/features/*.nix`) | Bind area implementations and cross-class feature fragments. | 1.1, 1.2, 2.3, 3.2 |
| Host selector (`modules/hosts.nix`) | Construct four host declarations from selected contributions. | 1.3, 1.4, 2.3, 4.2 |
| Publisher (`modules/publish.nix`, `flake/compat.nix`) | Publish each selector once and reject collisions with owner names. | 2.1, 2.2, 2.4, 2.5, 3.2, 5.1, 5.2 |
| Verification (`tests/flake-layout/**`, CI policy) | Compare root/area contracts and dispatch on root module changes. | 2.1, 2.2, 2.5, 3.1, 3.3, 3.4, 4.1, 4.2, 4.3, 4.4, 4.5, 5.3, 5.5 |

### Contribution contract

- `repo.features.<feature>.{darwin,nixos,home}.<host>` holds typed deferred modules where the feature applies. Multiple top-level modules may merge fragments at one feature name. Unknown feature/host pairs requested by the host selector fail with both names; absent pairs are not implicitly enabled.
- `modules/hosts.nix` owns explicit per-host feature selections and existing host constructor arguments. The personal Darwin host and nested Home Manager have separate lists; dormant Deskflow is not selected. `mac-builder` and `linux-builder` keep their smaller lists. Fabro guest arguments retain the host-derived Lima tags, dedicated image/rsync pins, catalogs, and flake input closure. As each host moves, relocate its unconditional feature imports and enablement from `home-manager/common/default.nix` and `configurations/**` into the selected root feature's deferred lower-level fragments; leave mandatory system, hardware, and Home Manager minimal-program declarations in host/base modules. Evaluate each feature exactly once per selected host/class, and verify the unselected feature remains absent or disabled on the real host.
- `repo.exports.<origin>` groups contributions by published category/system/name. Every legacy claim comes directly from the shrinking `flake/outputs.nix` provider, never from final `self.*` or `config.flake.*`. One publisher checks every category's claims via `flake/compat.nix` before assigning the category under `flake`; no feature may assign published `flake.<category>` or `perSystem.<category>` values directly. Flake-parts transposition must not introduce a second claim path: prove on the pinned revision that the publisher's assignments coexist with its default empty per-system options. Checks preserve the existing `composeRoot` origin diagnostics. Every selector is removed from `legacy` in the same slice that adds its migrated origin. Laziness probes exercise name-only discovery and `self.checks` values without forcing unrelated derivations.
- The publisher retains the old ordered overlay chain, unfree-enabled package contexts, system gates, `self.checks` laziness, and explicit root registry aliases. The new root-only `flake-parts` input is filtered from `compat.registryInputs`, which also feeds the personal host's `/etc/nix/path`; the exact incumbent alias set remains unchanged. It does not use flake-parts' default `pkgs` to construct production packages. Keep the publisher as a selector assembler, not a second implementation of feature wiring.

## Requirements Traceability

| IDs | Design contract |
| --- | --- |
| 1.1–1.5 | Root engine, schema, host selector, and explicit import/selection rules. |
| 2.1–2.5 | Publisher, unchanged host constructor arguments, origin diagnostics, selector baseline. |
| 3.1–3.4 | Satellite-area boundary, original `follows` edges, scoped checks and pin verification. |
| 4.1–4.5 | Real-host check subjects, root-module CI trigger and per-slice baseline validation. |
| 5.1–5.5 | Legacy handoff, final bridge removal, documentation, import boundary, no activation. |

## Error Handling

- Missing selected feature/host contribution: fail evaluation naming feature and host. Duplicate selector claims: fail before forcing derivations, naming selector and both origins. Missing baseline selector or pin mismatch: fail the affected validation lane with the selector or owner/dependency.
- Unavailable builders and nested-evaluator limitations remain named blockers, never successful check results; the migration pauses on required verification failure rather than changing a runtime configuration to mask it.

## Testing Strategy

- Unit/structural: update `compat.test.py` to assert the new module entry, one-publisher rule, duplicate claims across categories with both origins in the error, missing selected feature/host groups, and exact incumbent registry/search-path aliases after the `flake-parts` pin; retain baseline and pin/scope tests without depending on legacy source text.
- Evaluation: for each migrated selector group compare root names and relevant `drvPath`/program/alias identities against `tests/flake-layout/baseline.json`; evaluate four real hosts and their existing integration checks, including the negative Deskflow case and Fabro guest bindings.
- Scoped/CI: run `nix flake check --no-build 'path:.?dir=flakes/<area>'` for affected areas, root `nix flake check --no-build 'path:.'`, CI planner tests, and native platform check builds. `modules/**` must trigger root validation; area-only changes retain scoped dispatch.
- Operator-facing: no activation during implementation; record platform-specific unverified checks and blockers in the verification handoff.

## Migration Strategy

Bootstrap pinned root engine with a temporary legacy provider and baseline validation. Establish typed feature/host contributions, then migrate host groups and root output groups in bounded slices, removing each claimed legacy selector atomically. Transfer root checks after their actual-host subjects are preserved; remove `flake/outputs.nix` after the publisher has no active dependency on it. Each slice retains the previous locked checkout as the comparison/rollback reference; release only after the selector, pin, host, and scoped CI gates pass on supported runners.
