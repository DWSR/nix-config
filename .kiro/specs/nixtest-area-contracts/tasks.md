# Implementation Plan

> Roadmap dependency: complete `nixtest-foundation` first. The Home Base pilot from that feature is already counted in its coverage record; these tasks cover the remaining Home Base cases.

- [ ] 1. Inventory area-owned contracts

- [x] 1.1 (P) Inventory builders, Fabro, and Fabro VM suites
  - Record every registered JS/TS case that asserts an area Nix contract, its fixture, gate, expected outcome, and runtime disposition.
  - Record generated registrations and direct-only entrypoints in owner coverage files.
  - **Observable completion:** each in-scope case in these three owners is mapped to a replacement candidate or an explicit retained/out-of-scope reason.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: Builders, Fabro, Fabro VM census_

- [x] 1.2 (P) Inventory Home Base and macOS Desktop suites
  - Separate Tailscale/Git-clone Nix projections from local Git/LFS and Lua process behavior.
  - Identify each platform gate and evaluator diagnostic; exclude the foundation pilot row from duplicate migration.
  - **Observable completion:** Home Base and Desktop coverage files list every remaining eligible case and retained runtime gate.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: Home Base and Desktop census_

- [x] 1.3 (P) Inventory AgentMemory and Pi area suites
  - Classify module/package provenance cases separately from importer, extension, and plugin runtime behavior.
  - Record enabled/disabled fixtures, platform gates, and expected negative cases.
  - **Observable completion:** the owner coverage files account for every registered case in both suites.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: AgentMemory and Pi census_

- [x] 1.4 (P) Inventory MCP and oMLX area suites
  - Separate module and rendered-service declarations from packaged signer/proxy execution and service runtime behavior.
  - Record fixture subjects, expected diagnostics, and supported systems.
  - **Observable completion:** both owner coverage files classify all registered cases and their existing runtime gates.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: MCP and oMLX census_

- [x] 1.5 (P) Inventory OpenCode cost, audit, and launcher families
  - Classify declarative module, package-selection, and Nix-specific source contracts separately from database, CLI, report, and launcher behavior.
  - Record each registration and fixture source without assuming all files in these suites are Nix contracts.
  - **Observable completion:** the coverage record lists eligible Nix cases and identifies the existing runtime cases to retain.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: OpenCode cost, audit, launcher census_

- [x] 1.6 (P) Inventory OpenCode session, RTK, context-budget, and timestamp families
  - Identify Nix module/package assertions versus plugin/patch application behavior in each family.
  - Record exact suite entrypoints, platform gates, and consumers of shared helpers.
  - **Observable completion:** the OpenCode coverage records distinguish every eligible Nix contract from retained plugin/runtime cases.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 5.1_
  - _Boundary: OpenCode session, RTK, context-budget, timestamp census_

- [ ] 2. Migrate each area contract suite

- [x] 2.1 (P) Migrate builders contract cases
  - Add the area pin/lock, local adapter, focused selectors, and named builder-role/Lima fixture cases found in 1.1.
  - Preserve platform exclusions, expected failures, and the separate deployed-builder subjects.
  - **Observable completion:** each ported builders row maps to a passing focused case and each blocked system remains labeled blocked.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Builders area_
  - _Depends: 1.1_

- [x] 2.2 (P) Migrate Fabro service contract cases
  - Add area-owned Nix render cases for the cataloged service declarations and retain stubbed reconciliation behavior in its current runtime suite.
  - Preserve disabled-state and expected diagnostic assertions without treating a store-read error as a valid negative result.
  - **Observable completion:** the focused Fabro selector reports each migrated case and the existing runtime reconciliation suite remains runnable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Fabro area_
  - _Depends: 1.1_

- [x] 2.3 (P) Migrate Fabro VM sandbox fixture contracts
  - Port rules, loader, and lock-pin fixture assertions, preserving distinct synthetic-fixture and real-guest subjects.
  - Retain the package verifier process and its existing execution gate.
  - **Observable completion:** the sandbox fixture selector passes its valid cases, rejects its intended invalid fixtures, and does not replace the real-guest suite.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Fabro VM area fixtures_
  - _Depends: 1.1_

- [x] 2.4 (P) Migrate the remaining Home Base contract cases
  - Port the non-pilot Tailscale Serve and Git-clone isolation Nix assertions using the area fixtures and owner app where evaluator diagnostics are required.
  - Keep local Git/LFS, clone execution, and the foundation pilot's existing coverage row intact.
  - **Observable completion:** every remaining Home Base Nix row maps to a focused selector/app result, and runtime Git/LFS tests still run.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Home Base area, excluding the foundation pilot row_
  - _Depends: 1.2_

- [x] 2.5 (P) Migrate macOS Desktop render and validation cases
  - Port the Hammerspoon semantic/render Nix contract cases and their valid/invalid controls.
  - Keep the `luac` syntax process check and its diagnostic in the existing runtime gate.
  - **Observable completion:** the focused Desktop selector verifies every Nix case while the existing Lua syntax gate still executes.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: macOS Desktop area_
  - _Depends: 1.2_

- [x] 2.6 (P) Migrate AgentMemory area module and package contracts
  - Port module-render and declarative package/patch-selection assertions from the area suite.
  - Retain importer mapping, packaged bytes, patched-program behavior, and runtime tests in their existing harnesses.
  - **Observable completion:** the focused area check reports each ported Nix case and the surviving runtime importer/package suites remain unchanged in reachability.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: AgentMemory area_
  - _Depends: 1.3_

- [x] 2.7 (P) Migrate Pi area module contracts
  - Port enabled/disabled HM render assertions using the area fixture.
  - Retain extension and plugin behavior in the current runtime harness.
  - **Observable completion:** focused Pi cases pass with the existing runtime suite still discoverable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Pi area_
  - _Depends: 1.3_

- [x] 2.8 (P) Migrate MCP area module and package contracts
  - Port Nix module configuration and declarative package contracts from the area fixture.
  - Retain proxy, signer, and packaged-tool execution behavior and their fixtures.
  - **Observable completion:** migrated MCP cases run in a focused area selector and the existing signer/proxy runtime gates remain executable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: MCP area_
  - _Depends: 1.4_

- [x] 2.9 (P) Migrate oMLX service declaration cases
  - Port the HM service render and disabled-state Nix assertions.
  - Keep packaged service execution and runtime behavior in the existing suite.
  - **Observable completion:** each oMLX Nix row has a passing focused check and runtime service tests retain their existing gate.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: oMLX area_
  - _Depends: 1.4_

- [x] 2.10 Migrate OpenCode module and render contracts
  - Port only module/profile and declarative metadata cases identified in the family inventories.
  - Keep database, CLI, launcher, plugin, patch behavior, and other application semantics in their existing test harnesses.
  - **Observable completion:** the focused OpenCode selector covers all mapped module/render rows without replacing application runtime coverage.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: OpenCode area module/render families_
  - _Depends: 1.5, 1.6_

- [x] 2.11 Migrate OpenCode Nix package-selection contracts
  - Port area-owned patch/package-selection assertions only where the test proves declarative Nix wiring.
  - Preserve patch semantics, TUI/plugin behavior, and all runtime-only OpenCode families in Node/TypeScript.
  - **Observable completion:** each mapped Nix package-selection row has a focused case; runtime-only rows remain in their current runner.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: OpenCode area package-selection families_
  - _Depends: 1.5, 1.6, 2.10_

- [ ] 3. Reconcile area outputs

- [x] 3.1 Verify module-area selectors and inventories
  - Reconcile builders, Fabro, Fabro VM, Home Base, and macOS Desktop results against their baseline rows and platform gates.
  - Confirm the foundation Home Base pilot row is referenced once and record exact source identities for the downstream composed-lock audit.
  - **Observable completion:** every module-area row is `ported` with focused evidence or remains `blocked`/`retained`; no unbuilt system is marked passed.
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3_
  - _Boundary: Module-area contract inventory_

- [ ] 3.2 Verify application-area selectors and inventories
  - Reconcile AgentMemory, Pi, MCP, oMLX, and OpenCode results against their baseline rows, runtime dispositions, and supported systems.
  - Record each standalone source identity for the downstream composed-lock audit; use full source capture for declared siblings.
  - **Observable completion:** every application-area row is `ported` with focused evidence or remains `blocked`/`retained`; no unbuilt system is marked passed.
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3_
  - _Boundary: Application-area contract inventory_
  - _Depends: 2.6, 2.7, 2.8, 2.9, 2.10, 2.11_

## Implementation Notes

- Builders establishes the area migration pattern: copy the byte-identical adapter and observer into `flakes/<area>/checks/lib/`, copy the `nixtest` lock node from an existing area lock, add the root `inputs.nixtest.follows` edge and lock edge, and register focused checks in the area `checks`, root `flake/outputs.nix` inventory, CI `AREA_CHECKS`, `tests/ci-workflow/ci.test.py`, and `docs/flake-layout.md`.
- Select area checks with `path:.?dir=flakes/<area>#...`; the bare `path:flakes/<area>#...` form cannot resolve the area's `path:../packages` input from the copied flake source.
- Preserve baseline platform splits by conditionally including cases: Darwin-only cases are absent from the non-Darwin manifest and the non-Darwin platform-gate case is absent from Darwin, so no excluded case is reported as passed.
- Expected evaluator diagnostics use the Home Base evaluator-app pattern: a check cannot observe the stderr in its sandbox, so an owner-scoped app evaluates a fixed valid control and invalid fixture outside the sandbox, rejects unrelated store/daemon/read-only failures, and emits a collector-compatible observation; the coverage row links the check and app as one complete run.
- The shared nixpkgs pin has dropped x86_64-darwin; record Intel lanes as blocked on that evaluation error, never passed. The fabro area lane omits its Darwin row by policy, so the new Fabro check's Darwin CI routing is deferred to `nixtest-ci-cutover`.
- Fabro VM splits the census into three synthetic-fixture checks (`nixtest-sandbox-{pin,loader,rules}`) plus an owner-scoped `nixtest-eval-sandbox-pin` app for the three named pinned-wrapper rejects; the `fabro-sandbox-verify` process cases and the real-guest selectors stay in their existing gates, and the fabro-vm lane runs the app after its checks.
- Home Base extends the one-observation pilot app to a 12-case observation table and adds rejection assertions to the check, so each remaining invalid Tailscale variant maps to both a focused selector result and the app diagnostic; the new `nixtest-git-clone-isolation` check keeps the Git/LFS runtime suite untouched.
- Task 2.9 is vacuous: commit `89cfdc99` removed `flakes/omlx` (area, module, checks, service render tests, CI lane, policy) before implementation. The MCP coverage ledger records `removedOwners.omlx` with zero cases, and design.md's no-empty-suites rule forbids inventing a selector, so no oMLX check is added.
- Task 2.11 is vacuous: the inventory classified all 12 `opencode-turn-timestamps/patch-contract.test.js` rows as retained patch-source semantics; none reads `overlays/opencode.nix` or the patch/package-selection wiring, so no row proves declarative Nix package selection. The runtime-only rows remain in their Node runner.
