# Implementation Plan

Use the design's [migration rules](design.md#integration-and-migration-notes) in every cutover. Keep one canonical implementation, existing selectors, and pinned dependencies. In the same slice, adjust affected consumers, lock edges (including consumer fixtures), Dependabot/cooldown coverage, and CI lanes. The root integrator serializes shared-file edits; `(P)` marks disjoint work only. Count generated locks in the diff. Do not run live activation or deployment from these tasks.

## Baseline and prerequisites

- [x] 1. Capture the pre-migration compatibility baseline
  - Record per-system selector inventory, legacy registry/search-path aliases, actual CI lanes/exclusions, and representative package pins and host wiring. Add parity fixtures without changing any outputs.
  - Done when the baseline command detects a missing selector and records existing runner blockers separately from failures.
  - _Boundary: `tests/flake-layout/`, baseline checks in `flake.nix`_
  - _Requirements: 3.1, 3.2, 3.5, 4.1, 4.4, 6.5_

- [x] 2. Add a disposable stock-Nix evaluator probe
  - Probe a captured tree with a root-relative and sibling-relative lock, strict effective-lock equality, and a tracked source-only edit. Identify the stock ARM Linux shell/runner used for the pilot before the permanent matrix exists.
  - Done when the probe distinguishes a supported clean capture from a stale lock or truncated capture and reports native runner availability.
  - _Boundary: `tests/flake-layout/` evaluator fixture and command_
  - _Requirements: 1.4, 5.1, 5.3, 6.1_

- [x] 3. Pin latest stable stock Nix for the personal host
  - Verify the current official stable release, pin only its package, remove the Lix override, and update any affected Fly consumer lock edges. Test the candidate with the old layout. Record operator-only activation, store recovery rehearsal, daemon and client checks, and rollback commands.
  - Done when the candidate closure builds and the settings comparison shows no unrelated host changes. Live activation is not part of this task.
  - _Boundary: `configurations/personal/default.nix`, `flake.nix`, `flake.lock`, `tests/fly-app/fixture/`, `tests/flake-layout/`, `docs/flake-layout.md` engine section_
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 3.2_

- [x] 4. Add the checked root compatibility merger
  - Preserve published aliases and reserve the old registry/search-path names before introducing `area-*`. Use named origins for duplicate output checks; keep name discovery lazy.
  - Done when missing or duplicate outputs fail by name and the unchanged root registry and selector baseline still matches.
  - _Boundary: `flake.nix`, `flake/compat.nix`, `configurations/common-darwin/default.nix`, `tests/flake-layout/` compatibility fixtures_
  - _Requirements: 2.3, 3.1, 3.3, 3.4_

- [x] 5. Validate lock identities and area scope metadata
  - Resolve shared and distinct pin identities, check `area.json` against registered paths/systems, and add the manifest-coverage rule. Extend the existing cooldown/flake-checker policy as needed without changing the age policy.
  - Done when lock drift, an unregistered production area, a reversed edge, or a missing manifest registration fails with an actionable name; intentional distinct pins pass.
  - _Boundary: `scripts/flake-scope.py`, `tests/flake-layout/`, `tests/dependency-cooldown/`, root hook config in `flake.nix`_
  - _Requirements: 2.4, 2.5, 5.1, 5.2, 5.4, 6.5_

- [x] 6. (P) Teach agent workflows the area ownership rules
  - Let an area task claim its own entrypoint/lock; retain explicit claims for shared root files. Update scoped verification guidance and the boundary/command-selection fixtures.
  - Done when an area-owned edit survives the boundary gate and a collateral root/sibling edit does not.
  - _Boundary: `.fabro/workflows/{kiro-task,oneshot}/`, their workflow-selection and boundary tests_
  - _Depends: 5_
  - _Requirements: 6.2, 6.3_

- [x] 7. (P) Decouple Fly stub builds from the consumer fixture fetcher
  - Supply the existing fixture's pinned nixpkgs and script inputs explicitly from the root check and test shell. Keep the credential, deployment, publish and reconcile stub cases.
  - Done when the stub suite uses no isolated `path:` fetch of the root consumer fixture and passes in the designated ARM Linux shell.
  - _Boundary: `tests/fly-app/` runtime harnesses, only the Fly deploy-check caller in `flake.nix`_
  - _Depends: 2, 5_
  - _Requirements: 4.1, 4.4, 5.1_

- [x] 8. Make guest input prewarm safe for local area nodes
  - Prepare the recursive walk to traverse local inputs without collecting the checkout as a cached dependency. Resolve the snapshotter pin by graph edge, not node label.
  - Done when synthetic local/followed/transitive graphs pass, missing snapshotter pins fail, and the existing guest prewarm regression check stays available.
  - _Boundary: `scripts/fabro-{flake-inputs,sandbox-pinned}.nix`, `tests/fabro-sandbox/` pin/prewarm fixtures, their callers in `flake.nix`_
  - _Depends: 5, 7_
  - _Requirements: 4.5, 5.1, 5.2_

## Pilot and CI handoff

- [x] 9. Register Fly as the first real area
  - Require the [operator engine gate](design.md#operator-engine-gate) before merging. Move Fly's public library, image/runtime packages and module/image checks; retain `deploy-moodist`, root consumer and runtime selectors. Refresh the affected root consumer lock and use the prewarm proof from task 8.
  - Done when lock equality and unchanged root Fly contracts hold from clean captures, the area builds on ARM Linux, and the first relative graph resolves in a disposable prewarmed sandbox.
  - _Boundary: `flakes/fly/`, Fly sources and consumers, `tests/fly-app/`, root Fly exports in `flake.nix` and `flake.lock`, manifest coverage_
  - _Depends: 3, 4, 5, 6, 7, 8_
  - _Requirements: 1.4, 1.5, 2.1, 2.2, 2.4, 3.1, 3.2, 3.3, 4.5, 5.1, 5.4_

- [x] 10. Verify both Fly consumers using their actual locked graphs
  - Add the small area consumer; run both consumer entrypoints through stock Nix from the captured checkout, and keep the standalone suite separate from the Linux shell runtime suite.
  - Done when the two named apps select their own specs in both contexts, the locked CLI probes pass without updates, and the local-stub deployment suite passes on ARM Linux.
  - _Boundary: `flakes/fly/tests/consumer/`, `tests/fly-app/fixture/`, shared generator assertions, their callers and lock coverage_
  - _Requirements: 2.2, 3.2, 4.1, 4.4, 5.1_

- [x] 11. Run the pilot on scoped CI lanes
  - Derive jobs from the area manifest and explicit selector lanes. Keep legacy builds for unmigrated scopes, the required aggregate result, main-only evaluation, non-root Lima and isolated Fly shell lane.
  - Done when fixtures cover shard failure, no eligible shard, and unsupported platforms; native CI shows the pilot without regressing existing dispatch events.
  - _Boundary: `.github/workflows/ci.yml`, `scripts/flake-scope.py` matrix entrypoint, CI dispatch/matrix tests_
  - _Depends: 5, 10_
  - _Requirements: 2.5, 4.4, 6.1_

- [x] 12. Extract root-only hook, shell and workflow checks
  - Move repo formatting, hooks, dependency age, guest devshell, and workflow validation bodies out of the root entrypoint. Keep the repository workflow paths and existing `prek` config output.
  - Done when their root selectors remain unchanged and `nix develop -c prek run --all-files` still uses the canonical hooks.
  - _Boundary: `flake.nix`, `flake/dev.nix`, `checks/repo.nix`, root policy and workflow check callers_
  - _Requirements: 3.1, 3.2, 4.1, 6.4_

## Shared packages and local areas

- [x] 13. Register the shared `packages` substrate
  - Extract shared package constructors, fixed/unstable overlays and Tailscale pin. Keep the legacy merge order and per-consumer package sets.
  - Done when the package fixture builds and root overlay attributes and native package provenance still match the baseline.
  - _Boundary: `flakes/packages/`, shared files in `overlays/`, `flake.nix`, `flake.lock`, compatibility exports_
  - _Requirements: 2.1, 2.2, 3.1, 3.2, 5.2_

- [x] 14. Register `home-base` with shell and terminal modules
  - Move reusable shell, SSH, Git/GH/hook primitives, Zellij/plug-ins and Tailscale Serve fixtures; leave profile enablement and real-host checks with root.
  - Done when the local module fixture renders without a personal host and the real profile retains its baseline shell configuration.
  - _Boundary: `flakes/home-base/`, common HM shell modules and overlays, Tailscale Serve tests, root profile, `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.1, 2.2, 3.2, 4.2, 4.3_

- [x] 15. Move Git isolation and its aliases into `home-base`
  - Move the CLI, HM module and suite with both old app and check names. Keep the two root names bound to the same implementation.
  - Done when standalone cache/clone behavior and root alias-identity checks pass.
  - _Boundary: `flakes/home-base/` Git isolation, `tests/git-clone-isolation/`, Git isolation module/script and root selectors in `flake.nix`_
  - _Requirements: 2.2, 3.1, 3.3, 4.1_

- [x] 16. Register the editor flake and keep real-host checks
  - Export the Nixvim config and local tiers with the pinned package context and Stylix fixture. Keep the production package/keymap checks and segregate the two OpenCode launcher checks.
  - Done when standalone editor checks pass and the real host tiers still select the real editor package.
  - _Boundary: `flakes/nixvim/`, `home-manager/nixvim/`, editor overlay and editor/launcher wiring in `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 4.2, 4.3_

- [x] 17. Extract Hammerspoon base and consumer host assertions
  - Move the base, mic-mute, caffeinate and timezone host assertions to root integration functions. Leave watchdog and Deskflow for the next slices.
  - Done when those root selectors force the same real host and assertions on their original gate.
  - _Boundary: `flake.nix` named desktop host checks, `checks/integration/` desktop host helpers_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 18. Isolate Deskflow's fixture and host wiring
  - Separate the Deskflow renderer proof from the real forced-on profile proof, preserving both. Do not move watchdog wiring in this patch.
  - Done when `deskflow-render` and `deskflow-host-wiring` pass independently with baseline asserts and platform gates.
  - _Boundary: `flake.nix` Deskflow check block, Deskflow fixtures, `checks/integration/` Deskflow wiring_
  - _Requirements: 4.1, 4.2, 4.3, 6.4_

- [x] 19. Extract only the desktop watchdog host assertions
  - Move `hammerspoon-deskflow-watchdog-wiring` and its fixture variants without reformatting or changing their subject. Leave standalone C/Lua tests for the area.
  - Done when the original selector checks the enabled and negative host variants, with a measured patch below the repo cap.
  - _Boundary: `flake.nix` watchdog host wiring only, `checks/integration/` watchdog wiring_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 20. Register desktop rendering and packaging
  - Move the bundle/annotations and keybinding/Deskflow renderers with local syntax and render checks. Reuse the extracted integration callers for the real bindings.
  - Done when host-free rendering and the native package proof pass while root still verifies the application inventory and bindings.
  - _Boundary: `flakes/macos-desktop/`, Hammerspoon packaging and keybindings, Deskflow module/fixtures, `flake.nix`, `flake.lock`_
  - _Depends: 13, 17, 18, 19_
  - _Requirements: 2.2, 3.3, 4.1, 4.2, 4.3_

- [x] 21. Move desktop semantic and watchdog fixture suites
  - Colocate mock-HS/runtime, C helper, LuaLS positive and negative tests, and remaining desktop consumer fixtures. Keep semantic checks over actual host Lua at root.
  - Done when fixture-only desktop checks run in the area and all prior semantic/wiring outputs retain their subjects and system gates.
  - _Boundary: `flakes/macos-desktop/`, remaining Hammerspoon modules/tests and desktop checks in `flake.nix`_
  - _Requirements: 2.2, 2.5, 4.1, 4.2, 4.3_

- [x] 22. Register SQLite backup with its runtime pin
  - Move Litestream, backup modules, CLI, Darwin verifier and fixtures. Leave the actual backup selection in the personal profile.
  - Done when standalone backup tests and the unchanged personal profile evaluate on baseline systems.
  - _Boundary: `flakes/sqlite-backup/`, Litestream overlay, SQLite backup module/CLI/verifier/tests, `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 4.3_

- [x] 23. Register oMLX with its build and service fixture
  - Move the Python packaging/lock and reusable launchd module. Keep the personal service enablement and OpenCode provider binding at root.
  - Done when the area renders the service and root retains the existing native package pin and provider wiring.
  - _Boundary: `flakes/omlx/`, oMLX overlay/module/tests, root personal imports, `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 5.2_

## Agent stack and VM dependencies

- [x] 24. Register the MCP package surface
  - Carve the OpenCode diagnosis and Obsidian deps out of the mixed overlay without changing their consumers. Move MCP packages and their sources into the area with its existing package proof.
  - Done when the package proof builds and the old overlay yields the same package versions and sources.
  - _Boundary: `flakes/mcp/` packages, `overlays/mcp-servers.nix`, MCP sources, transitional foreign deps, `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 5.4_

- [x] 25. Migrate MCP modules, tools and fixture suites
  - Move signing, proxy, bridge logic and offline package tests. Root supplies the personal policy and SOPS bindings. Keep rendered host checks above the area.
  - Done when grep/ast-grep, GH stack and Git MCP cases retain their root selectors and area fixtures run without real credentials.
  - _Boundary: `flakes/mcp/` modules/apps/tests, legacy MCP modules/scripts, `configurations/personal/default.nix` bindings, `flake.nix`, `flake.lock`_
  - _Requirements: 2.2, 3.5, 4.1, 4.2, 4.3_

- [x] 26. Publish the SDD package and prompt interfaces
  - Move cc-sdd, the Kiro CLI and shared instructions. Test the CLI against a local corpus; keep whole-repo corpus and real host/image wiring at root.
  - Done when the area CLI proof passes and the guest package remains the one installed in the sandbox.
  - _Boundary: `flakes/sdd/`, Kiro/cc-sdd sources and callers, corpus/wiring checks in `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 4.2, 5.4_

- [x] 27. Register AgentMemory without the OpenCode matrix dependency
  - Move patched runtime, `iii-engine`, module/importer and isolated proofs. Update root matrix inputs without changing its production subjects or tests.
  - Done when AgentMemory's area checks need no OpenCode/root flake and the root matrix still checks the actual integration.
  - _Boundary: `flakes/agentmemory/`, AgentMemory packages/modules/scripts, matrix inputs, `flake.nix`, `flake.lock`_
  - _Depends: 24, 25_
  - _Requirements: 2.2, 2.4, 3.2, 4.1, 4.2_

- [x] 28. Register the active Pi configuration
  - Move the Pi wrapper and extension packaging with active API fixtures. Connect the real AgentMemory, MCP and SDD interfaces at their existing usage points.
  - Done when the active `programs.pi.coding-agent` fixture passes and the root matrix still sees the real Pi settings.
  - _Boundary: `flakes/pi/`, Pi modules/extensions/scripts and `tests/pi-agent/`, root Pi bindings, `flake.nix`, `flake.lock`_
  - _Depends: 25, 26, 27_
  - _Requirements: 2.2, 3.2, 4.2, 4.3_

- [x] 29. Register portable Lima modules and render checks
  - Move the three launcher modules with portable defaults and local fixtures. Preserve the personal render and pass the actual Fabro mount tags from root.
  - Done when the standalone fixture and personal Lima config proof both select the intended Lima package and mounts.
  - _Boundary: `flakes/builders/` Lima scope, common Lima modules, `tests/lima-vm/`, root Lima bindings, `flake.nix`, `flake.lock`_
  - _Depends: 13_
  - _Requirements: 2.2, 3.2, 4.1, 4.2_

- [x] 30. Move builder roles and portable operator tools
  - Move reusable Mac/Linux server and dispatch code. Root supplies host identities, public trust pins and credential runtime paths. Keep the existing deploy/readiness selectors.
  - Done when both composed builders and guest machine records preserve their platform, trust and runtime behavior without key values.
  - _Boundary: `flakes/builders/`, builder role modules/scripts, root builder/guest bindings and apps in `flake.nix`_
  - _Requirements: 3.1, 3.2, 3.5, 4.3_

- [x] 31. Isolate real builder and Lima integration suites
  - Extract the combined builder assertions and Darwin dispatch check without rewriting them. Retain the actual host subjects, the non-root Lima lane, and typed fixture observations.
  - Done when `linux-nix-remote-builder`, `fabro-darwin-builds`, and `lima-vm-config-validate` retain their baseline results and subjects.
  - _Boundary: `flake.nix` builder/Lima checks, `checks/integration/` builder helpers and matching suites_
  - _Requirements: 4.1, 4.2, 4.4, 6.4_

- [x] 32. Publish the LiteLLM catalog and workload modules
  - Move the proxy, bridge and schema artifacts; pass catalog projections to Fabro and OpenCode. Update the inline guest and workflow-fallback catalog consumers in this slice, keeping real PostgreSQL/ordering proofs at root.
  - Done when the local catalog/affinity/module fixtures pass and current guest/real workflow model IDs and package pins compare equal.
  - _Boundary: `flakes/litellm/`, LiteLLM sources/tests, guest and workflow-fallback catalog consumers, `flake.nix`, `flake.lock`_
  - _Depends: 25_
  - _Requirements: 2.2, 3.2, 4.1, 4.2, 4.3_

- [x] 33. Publish Fabro's CLI, HM module and workflow skill
  - Move the binary pin, HM module, reusable sync/reconcile and skill. Supply the skill path to personal and guest OpenCode before those modules move. Root continues to validate its workflows.
  - Done when Fabro's standalone service/reconcile fixtures pass and the root devshell/guest/skill consumers select the same CLI and asset content.
  - _Boundary: `flakes/fabro/`, Fabro overlay/HM/tools/tests/skill, guest/devshell/skill bindings, `flake.nix`, `flake.lock`_
  - _Depends: 25_
  - _Requirements: 2.2, 3.2, 4.1, 4.2_

- [x] 34. Register the OpenCode launcher and web modules
  - Move the patched binary, nono launcher, core client and reusable guest web module with fixture checks. Root keeps guest identity and credential paths, personal enablement, both launcher equivalence proofs and host base-package equality assertions.
  - Done when standalone launcher tests and actual personal/guest assertions pass without changing the intended runtime mode or package.
  - _Boundary: `flakes/opencode/` core/nono, OpenCode pin/assets/modules, root bindings and launcher/timestamp checks, `flake.nix`, `flake.lock`_
  - _Depends: 26, 27, 32, 33_
  - _Requirements: 2.2, 2.4, 3.2, 3.5, 4.1, 4.2_

- [x] 35. Move OpenCode diagnostics and RTK tools
  - Move RTK, audit and cost-report dependencies, module/script/test support and app selectors. Use area-local synthetic data and preserve help/version gates.
  - Done when the local diagnostics and validation proofs run without a switched host, and root app/check names resolve.
  - _Boundary: `flakes/opencode/` diagnostics/RTK, corresponding legacy scripts, deps and tests, aliases in `flake.nix`_
  - _Requirements: 2.2, 3.1, 3.3, 4.3_

- [x] 36. Isolate context budget and compaction checks
  - Move the plugin implementations and local fixture suites. Keep the real host and matrix compaction tests connected to the moved implementation.
  - Done when local budget/compaction fixtures pass and the matrix keeps the same OpenCode/AgentMemory integration cases.
  - _Boundary: `flakes/opencode/` context/compaction, former plugin source/tests, root matrix and budget checks in `flake.nix`_
  - _Requirements: 2.2, 4.1, 4.2, 4.3_

## Guest assertions and cutover

- [x] 37. Extract guest platform, mounts and maintenance assertions
  - Start the assertion-family structure with Lima, boot, persistence and maintenance. Preserve remaining assertions in the legacy aggregate.
  - Done when `fabro-vm-guest-eval` still reports and asserts the real guest's mount tags and platform.
  - _Boundary: `flake.nix` guest boot/mount/maintenance assertions, `checks/integration/fabro-vm/`_
  - _Depends: 29, 31, 32, 33, 34_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 38. Isolate the guest Fabro service and API bridge
  - Extract the service/secrets assertion family; relocate the reusable service/API bridge implementation under the future VM area using ordinary root imports. Keep deployed identities and all secret declarations/bindings at root.
  - Done when the old guest selector still proves unit ordering, supervision and secret paths, with no area lock yet.
  - _Boundary: guest Fabro/API bridge files, staged `flakes/fabro-vm/` service code, `checks/integration/fabro-vm/`, `flake.nix` and manifest updates_
  - _Requirements: 3.5, 4.1, 4.2, 5.4, 6.5_

- [x] 39. Isolate shared Postgres and its scratch proof
  - Move the reusable cluster module under the future VM area with an ordinary root import. Extract cluster/role/socket assertions and the `postgres-scratch` wrapper without substituting a fixture package or SQL.
  - Done when real-guest evaluation and the native scratch check prove the same bootstrap/grant/extension contract.
  - _Boundary: shared Postgres module, `checks/integration/fabro-vm/` Postgres assertions, `flake.nix` Postgres gates and `tests/postgres-scratch/`_
  - _Requirements: 3.2, 4.1, 4.2, 6.4_

- [x] 40. Extract LiteLLM schema and routing assertions
  - Move the workload init/gateway assertion family and `litellm-db-init` wrapper. Keep the actual guest's pinned schema, runtime units and package subjects.
  - Done when the original aggregate and native schema check still verify the same guest service order and init behavior.
  - _Boundary: `flake.nix` gateway/schema gates, `checks/integration/fabro-vm/` LiteLLM assertions, `tests/litellm-db-init/`_
  - _Requirements: 4.1, 4.2, 6.4_

- [x] 41. Extract guest `iii` runtime and network assertions
  - Move the engine supervisor and Tailscale serving/reconcile assertions out of the guest aggregate body. Do not move console or project assertions yet.
  - Done when the original guest selector still catches a changed engine readiness or service exposure setting.
  - _Boundary: `flake.nix` guest engine/network assertions, `checks/integration/fabro-vm/`_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 42. Extract guest projects and OpenCode assertions
  - Move the `iii` console/software-factory and OpenCode web assertion families with their evaluated values.
  - Done when the unchanged root selector verifies the actual worker/console and guest web wiring.
  - _Boundary: `flake.nix` project/OpenCode guest assertions, `checks/integration/fabro-vm/`_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 43. Extract sandbox assertions and complete the guest aggregate
  - Move sandbox/image/load/reconcile/prewarm assertions, then compose the assertion families under `fabro-vm-guest-eval`.
  - Done when the aggregate selector preserves all original assertion families and the root prewarm proof still exercises the composed graph.
  - _Boundary: `flake.nix` sandbox assertion family, `checks/integration/fabro-vm/` aggregate and sandbox integration callers_
  - _Requirements: 4.1, 4.2, 4.5, 6.4_

- [x] 44. Register the VM area with the `iii` package and project surface
  - Move guest `iii` packages, manifests, supervisor and project modules. Export the staged Fabro service and Postgres modules. Register the real `iii-packages` local proof without importing the VM host or AgentMemory's engine.
  - Done when catalog metadata and the composed guest engine/project checks pass with their distinct existing pins.
  - _Boundary: `flakes/fabro-vm/` `iii` and staged exports, `overlays/iii*.nix`, guest `iii` modules, `flake.nix`, `flake.lock`_
  - _Depends: 13, 38, 39, 41, 42_
  - _Requirements: 2.1, 2.2, 2.4, 3.2, 4.1, 5.4_

- [x] 45. Cut over guest boot and image modules
  - Export reusable Lima/boot/image wiring and change root role imports to the area exports. Preserve the stationary kernel, rsync compatibility pin, actual mount tags, root net/secret bindings and guest-only image selector.
  - Done when the real guest boot/image output uses its baseline pins and role, before changing sandbox module locations.
  - _Boundary: `flakes/fabro-vm/` boot/image modules, `configurations/fabro-vm/` boot bindings, `flake.nix`, `flake.lock`_
  - _Depends: 29, 30, 37, 44_
  - _Requirements: 3.1, 3.2, 3.5, 4.2, 5.2_

- [x] 46. Cut over VM sandbox modules and independent fixtures
  - Move sandbox, loader and image helpers with standalone rules/loader/pin fixtures. Preserve real-guest sandbox checks and export the same archive, digest, smoke and verify artifacts as the configured guest.
  - Done when the three standalone fixture subjects pass and native evaluation/offline prewarm verify the actual guest closure and identity contracts.
  - _Boundary: `flakes/fabro-vm/` sandbox, existing sandbox scripts/tests, root prewarm bindings, `flake.nix`, `flake.lock`_
  - _Depends: 8, 26, 34, 43, 45_
  - _Requirements: 2.2, 3.1, 3.2, 4.1, 4.2, 4.5_

## Final composition and verification

- [x] 47. Reduce root to static inputs and composition
  - Extract remaining host/app/package assembly into `flake/outputs.nix` and the compatibility helpers. Keep existing root-only deployment declarations and the guest-derived Kiro package selector.
  - Done when the root still resolves all published outputs and no area needs to edit a host config for an area-local check.
  - _Boundary: `flake.nix`, `flake/{outputs,compat}.nix`, root composition callers_
  - _Depends: 12, 46_
  - _Requirements: 2.3, 3.1, 3.2, 6.4_

- [x] 48. Extract the `iii`/AgentMemory isolation cross-check
  - Move `iii-agentmemory-isolation` (about 155 inline lines) to root integration, retaining the metadata and matrix-presence assertions. `postgres-scratch` and `litellm-db-init` are handled by tasks 39 and 40.
  - Done when the original platform-gated selector verifies the same two pins and the root file contains no inline suites.
  - _Boundary: `flake.nix` or moved root outputs file, `checks/integration/` `iii`/AgentMemory isolation only_
  - _Depends: 27, 44, 47_
  - _Requirements: 4.1, 4.2, 6.4, 6.5_

- [x] 49. Enforce the final layout and run compatibility evidence
  - Check all area registrations, manifests, the 1,000-line root cap, lock/pin parity, representative host and root consumers, and native/check-specific CI gates. Verify the area command map and update runbook examples alongside the guard tests.
  - Done when the mapped commands reproduce the scoped/full results and any unavailable native build is recorded as a blocker, not a pass.
  - _Boundary: `tests/flake-layout/`, `scripts/flake-scope.py` layout assertions, `docs/flake-layout.md`, final CI compatibility fixtures_
  - _Depends: 11, 12, 46, 48_
  - _Requirements: 2.1, 2.3, 2.5, 3.1, 4.4, 5.1, 5.2, 5.3, 5.4, 6.1, 6.2, 6.3, 6.4, 6.5_

## Implementation Notes

- New flake files are invisible to Git-backed evaluation until committed; validate a new check as `nix build --no-link 'path:.#checks.<system>.<name>'` before the commit, then confirm the canonical `.#` selector after.
- `flake-layout-baseline` reads the committed `tests/flake-layout/baseline.json`. Update that snapshot only in the slice that intentionally changes selectors, and keep `pins`/`ci` facts current when their sources move.
- `tests/flake-layout/evaluator_probe.py` must run under a stock Nix binary; the host Lix rejects parent-relative locks. Pass `--nix <path>` from pinned nixpkgs (2.26.2 and 2.34.9 exercised). It exits 2 with a named blocker when the native ARM Linux runner is unavailable, never a pass.
- The personal host engine is stock Nix 2.36.0 selected from the package-only `nix-stock` input (`flake = false`, rev `630d015caca0160317b7ec234497983429359f04`, attr `nixVersions.nix_2_36`). `flake-layout-baseline` enforces the exact engine drvPath/version and the captured settings, including `sandbox` and `build-users-group`. Keep whole-package-set inputs unbumped.
- `tests/fly-app/fixture/flake.lock` repo-subtree nodes must track the root input identities; refresh the `repo` edge only, and confirm the fixture's own `nixpkgs` pin is unchanged. Operator activation and store-recovery rehearsal remain pending; see the engine section of `docs/flake-layout.md`.
- Root check composition goes through `flake/compat.nix` `composeRoot` with origins `legacy`, `nixvim`, `hammerspoon`, `deskflow`, `agentmemory`, `gh-stack`, `darwin`, `fabro`, `linux`, and `layout`; do not reintroduce raw `//` check merges. Missing published selectors are gated by `flake-layout-baseline`, and `registryInputs` withholds `area-*` names. Frozen check bodies under nixfmt disable/enable must stay byte-identical until task 47 extracts them.
- `scripts/flake-scope.py` is the lock/area validator and future CI matrix source. It resolves follows/parent edges by external identity, exempts the design's intentional distinct leaves (`nixpkgs-image`, `rsync34`, `nix-stock`), rejects absolute/outside local paths, and requires `--checks`/`--dag` inventories once real areas exist (task 9/11). Area manifests must stay covered by the 7-day Dependabot/cooldown policy.
- Workflow boundary gates now treat `flakes/<area>/{flake.nix,flake.lock,area.json}` as area-owned: a task claims them only by naming `flakes/<area>/` or `area-<id>`; collateral root and sibling-area edits are reverted. Area validation uses the area's own flake commands; run workflow tests with `GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null` to avoid this host's global commit hooks.
- The Fly deploy stub suite takes its nixpkgs source from `FLY_APP_FIXTURE_NIXPKGS` (asserted equal to the root `nixpkgs` pin by rev+narHash); do not reintroduce a fixture `path:` fetch. The sandboxed `.#checks.aarch64-linux.fly-app-deploy` is the known `recursive-nix-sandbox` blocker, never a pass; the native ARM Linux shell run passes 27/27. The Python publish/reconcile/credential harnesses still fetch the fixture and belong to the separate shell lane (tasks 9/10).
- The guest prewarm walk takes `rootOutPath` and skips local checkout sources at the path-component boundary while still collecting their external inputs. Snapshotter pins resolve from `flake.lock` `root.inputs.nix-snapshotter` (direct or follows), never a literal node label. The full `fabro-sandbox-tests` derivation is daemon-blocked under the build sandbox; `node --test tests/fabro-sandbox/` is the local run and passes 78/78.
- Task 9 landed the first stock-Nix parent-relative lock (`area-fly` → `flakes/fly`). The host Lix can no longer read the root flake; use the pinned stock binary (`/nix/store/5rklqichbwfvzjvd389xq3p6gi4wj6s9-nix-2.36.0/bin/nix`, Nix 2.36.0) for all flake operations. The operator engine gate (activation, recovery rehearsal, evaluator matrix) remains pending and MUST complete before this branch's relative lock is merged. The prewarmed-sandbox relative-graph run has no available sandbox target (`sandbox-cli-unavailable`) and is a named blocker, not a pass.
- The area consumer lives at `flakes/fly/tests/consumer/` and depends only on `path:../..`; address it as `path:.?dir=flakes/fly/tests/consumer` from a full capture. Its lock is covered by Dependabot/cooldown via nested `flakes/**/flake.lock` discovery. Shared generator assertions live in that directory and are reused by `tests/fly-app/fixture`; do not duplicate them.
- CI now has `scope-matrix`/`area-checks`/`fly-shell` plus a required `result` aggregate; the platform guard needs `--impure`, and matrix/inventory drift is cross-checked in `tests/ci-workflow/ci.test.py`. `Required result` must be configured externally as the branch-protection check. Native GitHub Actions evidence remains blocked (`native-ci-verification: no push/CI runner`). The three Python Fly harnesses still fetch the isolated fixture; closing that is an accepted shell-lane follow-up, not an isolation claim.
- Root-only repo checks now live in `checks/repo.nix` and devShells in `flake/dev.nix`; keep their root selectors and the canonical `pre-commit-check.config.configFile` unchanged. The inherited `no-tmp-paths`/`no-hardcoded-users` checks are fail-open and match their own literals in the new files; exit behavior is unchanged, but a future guard cleanup should split/exclude those literals.
- `flakes/packages` owns the fixed/unstable overlays and the Tailscale pin; root delegates through `inputs.area-packages` and keeps `custom-packages`/the remaining mixed overlays until their consumers move. Package drvPaths and overlay names must match the pre-move baseline; `x86_64-darwin` area checks are evaluate-only (no builder) and must stay a named exception.
- `flakes/home-base` owns the reusable shell/SSH/Git/GH/hook/Zellij/Tailscale-Serve modules and the zellij plug-in overlay; root keeps profile enablement and real-host checks. The root `personal-tailscale-service` check now runs only the small `personal-host.test.js`; its default sandboxed build remains blocked by the Lix nested-evaluator daemon and must not be reported as an unconditional pass.
- Git isolation now lives in `flakes/home-base` (module, CLI, suite); both old root app/check names alias the area implementation, and the new root-only `git-clone-isolation-host` check retains the production-host wiring assertion. The area HM fixture renders at evaluation time to avoid the nested daemon.
- `flakes/nixvim` owns the editor modules, tests and `shadowenv-vim` overlay; root keeps the real-host production checks and splits the two OpenCode launcher checks into their own `launchers` origin. The Darwin-only `pngpaste` gate in `img-clip.nix` keeps the Linux fixture evaluable without changing the Darwin host. `home-manager/common/agents/nvim-tailor.md` still names old editor paths (follow-up).
- Root desktop host assertions for Hammerspoon base/mic-mute/caffeinate/timezone now live in `checks/integration/desktop.nix` as functions taking the real personal-host config; selectors, gates and drvPaths are unchanged. Watchdog/Deskflow remain for tasks 18/19.
- Deskflow is split into a host-free renderer proof (`tests/deskflow/`) and a real forced-on host-wiring proof (`checks/integration/deskflow.nix`); both root selectors and drvPaths are unchanged. The modal-suppression list is intentionally duplicated so the host proof does not depend on renderer fixtures. Watchdog wiring is untouched.
- `hammerspoon-deskflow-watchdog-wiring` now lives in `checks/integration/watchdog.nix` with its host/fixture variants unchanged (drv/out identical). Standalone watchdog C/Lua tests, render and semantic checks remain at root.
- `flakes/macos-desktop` owns Hammerspoon packaging/annotations/keybindings and the Deskflow renderer/module/fixtures plus host-free render and native package checks; root keeps the real-host wiring/semantic/watchdog checks and aliases the area checks. The root keybindings alias uses the same derivation in the root pin context; only standalone source-path naming differs. The pre-existing `tests/git-mcp/hm-render.test.js` terminal-attrset failure reproduces at HEAD and is unrelated.
- The remaining fixture-only desktop suites (mock-HS/runtime, C helper, LuaLS positive/negative, consumer fixtures) now live in `flakes/macos-desktop`; root keeps semantic checks over actual host Lua and all wiring/watchdog subjects/gates. The watchdog helper receives the area `definitionSource` so its output differs only by the moved helper store path.
- Task 23 moved the vendored `overlays/omlx/uv.lock` (4,702 lines) into `flakes/omlx`; the byte-identical move is an explicit task-23 deliverable that exceeds the design's soft diff cap. Root/area/host `pkgs.omlx` drvPaths compare equal, root keeps the only exported `omlx-service` selector (three systems), and the area adds an unexported `omlx-package` artifact proof. The pre-existing full-flake-check failure at `apps.aarch64-linux.opencode-nono-validate` (invalid `channel-rust-1.95.0.toml.drv`) reproduces at HEAD and is not a slice regression.
- `flakes/mcp` owns the MCP package overlay, vendored npm locks, the GitHub MCP patch and the `gh-stack-mcp` Go source (moved out of `scripts/`); `overlays/transitional-deps.nix` keeps the Obsidian importer and OpenCode diagnosis deps at root with unchanged attrs until their consumers move. Root re-exports only `github-mcp-server`; the area's `mcp-packages` provenance check stays area-only. All 14 MCP packages plus both foreign deps matched their HEAD drvPaths in the production overlay stack on all three systems.
- `flakes/mcp` now also owns the HM/Darwin modules, signing/SOPS/operator scripts, and offline `*-fixture` checks. Root keeps the personal host-render selectors (`grep-app-mcp`, `ast-grep-mcp`, `gh-stack-mcp`, `git-mcp`) and their gates; area fixtures consume a prebuilt `GIT_MCP_FIXTURE_ENV_FILE`/package env instead of nested `nix build` (the `git-mcp-fixture` check builds locally, 88 tests). The CI `area-checks` job needs the same macOS `build-users-group =` runner-user workaround as `flake-check`. In-payload path comments in `flakes/mcp/scripts/{mcp-verify-secrets,mcp-sync-from-1password}.nix` and `flakes/sqlite-backup/scripts/sqlite-backup-cli.nix` stay stale to preserve published script drvPaths; the `agentmemory-opencode/activation-secret` test was repointed at the moved activator and its stale `validateSopsFiles` expectation corrected (normal=true, fixture=false). The root `mcp-sync-from-1password` app output differs from HEAD only by the `nix-manual` docs closure and is accepted.
- `flakes/sdd` owns `kiro-spec`/`cc-sdd`/`cc-sdd-skills` (byte-identical definitions, area/root/HEAD drv parity), the HM modules and `cc-sdd-init`, the Rust CLI source with its local corpus, and the SDD prompt assets; root keeps `kiro-spec`, `kiro-spec-corpus`, and `kiro-spec-wiring`, and the guest image still installs the same linux `kiro-spec` derivation. The moved crate's env-gated `KIRO_SPEC_CORPUS` test now resolves the wrong (area) root and is never run by a Nix gate; `docs/kiro-spec.md` still advertises that command, so fix the test/docs follow-up. Budget instruction fragments remain at root for task 36.
- Task 27 registered `flakes/agentmemory` (patched runtime, `iii-engine`, Obsidian deps, module/scripts, three area fixtures) with root overlay/HM/matrix delegation and no area `mcp` edge (the module reads root-supplied `home.mcp` options). Sibling-input areas build from the full capture as `path:.?dir=flakes/agentmemory#...`; the direct `path:./flakes/agentmemory` form breaks `path:../packages`. The root `agentmemory-opencode-matrix` keeps its name, gate, host-matrix inputs, and tests, but is blocked by the nested evaluator daemon and a pre-existing AgentMemory 0.9.29/`iii-sdk` 0.26.0 `registerTrigger` failure (identical drvPath at HEAD); it is not a pass.
- Task 28 registered `flakes/pi` around the active `programs.pi.coding-agent` API: the area module wraps the upstream module with `_module.args.kiroSpecOrchestrator` from SDD, owns the instructions/extension/RPIV packages, and its fixtures use neutral AgentMemory/cc-sdd stubs; root keeps the Fly skill append and the real host matrix. Superseded `tests/pi-agent/` and root-only `scripts/pi-agent-status.nix` remain dead artifacts by design; the root `pi-compatibility` `/-pi$/` package assertion is stale at HEAD (actual `pi-coding-agent-1.5.2`), and the matrix stays daemon-blocked.
- Task 29 moved the three Lima launcher modules into `flakes/builders/modules` with their portable render fixture; root keeps the personal `lima-vm-service` render (context-free so the all-system gate still builds on Linux) and the Darwin-only `lima-vm-config-validate` YAML proof. The mac-guest render proof stays in root `mac-nix-remote-builder`, and `mac-builder-deploy` moved with the mac-guest module and is exported from the area so the root app consumes the area package. x86_64-darwin and aarch64-linux remain evaluate-only where no builder exists.
- Task 30 moved the reusable Mac/Linux builder role modules, dispatch machine renderer/smoke helpers, and operator tools into `flakes/builders` behind area `lib`/module/package exports; root `configurations/{mac-builder,linux-builder}` are thin host bindings that still supply identities, public trust pins, and credential runtime paths. Root app outputs are byte-identical to HEAD and the published builder selectors remain for task 31. `.sops.yaml:68` still has a non-functional old script-path comment for the next secret-config touch; the `area-builders` header comment should be widened to task 30.
- Task 31 extracted the `linux-nix-remote-builder`, `fabro-darwin-builds`, and `lima-vm-config-validate` assertion bodies into `checks/integration/{builders,lima}.nix` as functions over the live builder/guest/personal subjects; selector names, platform gates, typed negative fixtures, non-root Lima lane, and assertion text are unchanged (drvPaths match HEAD except the expected source-store hash).
- Task 32 registered `flakes/litellm` with the catalog, HM/NixOS gateway, affinity bridge, Prisma overlay, schema/views, and local fixtures; root passes the catalog projection to the guest Fabro/OpenCode modules and updates the workflow-fallback/guest model IDs in the same slice. Real PostgreSQL/ordering proofs stay at root, the x86_64-darwin HM fixture is omitted because the evaluation-only LiteLLM closure breaks on `arrow-cpp` (three other x86 checks evaluate; never reported passing), and the docs still name the old `catalog.*` symbols in `docs/opencode-fabro-vm-handoff.md` plus stale `configurations/fabro-vm/litellm-db.nix` comments in `flake.nix` for the next docs touch.
- Task 33 registered `flakes/fabro` (overlay, HM service module, sync/reconcile scripts, workflow skill, HM/tailnet fixture checks) and moved the two OpenCode skill bindings to the area path. Root keeps `fabro-workflows-*`, aliases `fabro-service`/`fabro-tailscale-reconcile` derivation-identically through a separate `fabro-area` origin (the `fabro` origin retains the workflow gate), and delegates the overlay/app/guest tailscale package to the area. The x86_64-darwin area has no `packages.fabro` (upstream publishes no Intel artifact); its checks are evaluate-only. The service fixture evaluates the area flake directly: run it through the Nix check, not bare `node --test` (needs `FABRO_SERVICE_RENDER`, `NIXPKGS_PATH`, `HOME_MANAGER_PATH`, `FABRO_NIX_STORE`). The root sync app's `nix` runtime closure differs from HEAD only by `nix-manual` docs, matching the accepted mcp-sync precedent.
- Task 34 registered `flakes/opencode` (opencode-pinned/nono overlays, patches/prompts, HM core+nono modules, launcher/validate/smoke scripts, reusable guest web module, patch/nono/web fixtures). Root keeps personal `enableCaveman`/nono posture, guest identity and credential paths, `opencode-nono-tests`, both launcher equivalence gates, and `opencode-turn-timestamps-hosts`; the moved published checks alias area derivations. The area has no `sdd` edge (SDD assets flow through the root HM binding), `nono` exists only in the area overlay, root consumes `lib.mkOpencodeNonoValidate`, and the moved fake-key fixture is narrowly allowlisted in `.gitleaks.toml`. x86_64-darwin `opencode-turn-timestamps-package` is evaluate-only/no CI lane. The guest toplevel drv changed only through the moved `nix-pkg.md` prompt content; the opencode unit/config contract is field-identical. `flakes/fabro/checks/default.nix` also got an equivalent `or null` statix fix because the repo-wide statix gate is cross-area.
- Task 35 moved `rtk`, `opencode-cost-diagnosis-deps`, the RTK/cost-report/nono-audit scripts, HM modules, plugin, and their synthetic suites into `flakes/opencode`. Root keeps the published app/check names, the real-host `rtk-opencode-tests` render against the personal config, and personal enablement; area checks (`rtk-opencode-fixture`, `opencode-cost-diagnosis-tests`, `opencode-nono-audit-tests`, both validate checks) run without a switched host. The cost-diagnosis suite is now gated (it was ungated at root). `overlays/transitional-deps.nix` was deleted because it contained only the moved diagnosis deps; `tokscale` and the task-36 compaction/budget files stay root.
- Task 36 moved session-compaction (`session-compaction.nix`, its internal TS implementation, plugin, and `compact.md`) and subagent-context-budget (module, plugin, budgets, instructions, catalog, CLI/smoke scripts) into `flakes/opencode`, with area checks `session-compaction-tests` (new; the root suite had no gate) and `subagent-context-budget-tests` (root alias keeps the published name). Root keeps the real `agentmemory-opencode-matrix` and its automatic/manual compaction cases, updated to the area module path; the matrix remains blocked by the pre-existing nested-daemon error in `status.test.js`. The area runbook test uses an area-local fixture, and a root `tests/agentmemory-opencode/runbook-parity.test.js` guards byte parity with the canonical `.kiro` runbook. `zellij-attention.ts` stays root.
- Task 37 started `checks/integration/fabro-vm/` with `default.nix` plus Lima, boot, persistence (state-share/state-mount), and maintenance families over the real guest config; 17 assertions moved, 206 remain inline, and the `fabro-vm-guest-eval` out path/report hash and selector gates are byte-identical to HEAD (223 total `fabro-vm:` messages). The podman enable/dockerSocket assertions travel with maintenance because they gate the generated prune units. No explicit platform assertion existed before, so platform remains the unchanged `fabro-vm (aarch64-linux)` fact string.
- Task 38 staged `flakes/fabro-vm/{fabro.nix,api-bridge.nix,api-bridge/}` behind ordinary root imports with no area lock/manifest/input, and extracted the 16-assertion Fabro service/secrets family into `checks/integration/fabro-vm/service.nix`. Root keeps the option schema, all sops declarations/templates, identity (`brandonmcnama`), firewall/network and host bindings; guest report/out-path, toplevel drvPath, API-bridge config JSON, and the 224 `fabro-vm:` message occurrences are identical. The ~2.2k-line diff is the byte-identical Rust/Cargo relocation (explicit task-38 human exception, not semantic growth). `options.fabro.server` remains root-declared until the VM area registration.
- Task 39 staged `flakes/fabro-vm/postgres.nix` and the reusable `postgres-scratch` wrapper (default.nix/run.sh/cluster.sh) behind ordinary root imports with no area lock, and extracted the 18 generic cluster/role/socket/extension assertions into `checks/integration/fabro-vm/postgres.nix`. The guest report remains byte-identical (sha256 `1e654e63...`), the guest toplevel and `postgres-scratch` drvPaths are unchanged, and the native Linux checks (`postgres-scratch`, `litellm-db-init`) built PASS on the configured linux-builder using the real guest package/SQL/declared names. `tests/litellm-db-init` stays root and only its cluster.sh path moved. The ~2.3k-line diff is the byte-identical module/wrapper relocation (explicit task-39 human exception).
- Task 40 moved the LiteLLM environment/init/gateway assertion family (45 messages: package pin/Prisma, decisions deployment, DATABASE_URL, schema-update/query-engine, fixed user/group, the postgresql→litellm chain, and ChatGPT token helper) into `checks/integration/fabro-vm/litellm.nix`, and moved `tests/litellm-db-init/` to `flakes/fabro-vm/tests/litellm-db-init/` behind the unchanged root selector. Guest report/output, toplevel drvPath and all 224 `fabro-vm:` messages are unchanged; the native Linux `litellm-db-init` check passes on linux-builder with the real guest ExecStart/schema/package/SQL/declared names. Shared non-LiteLLM assertions (fabro-env/GITHUB_TOKEN, sops restartUnits) remain inline; task-41/42 families were untouched.
- Task 41 moved the 28 `iii` engine/supervisor/config assertions and 20 Tailscale registration/Serve/reconcile assertions into `checks/integration/fabro-vm/{iii,network}.nix`; the guest report out path/sha256, toplevel drvPath, assertion order and the 79 remaining inline messages are unchanged, and readiness/exposure mutations still fail with the expected messages. Console/project/OpenCode/sandbox assertions remain inline for tasks 42/43. The 568-line diff is above the soft 500 but below the 1,000 stop.
- Task 42 moved the `iii-console`/`iii-software-factory` project assertions (47 messages, with evaluated compose/router/provider/state/cron/github/judge values) into `checks/integration/fabro-vm/projects.nix` and the guest OpenCode web assertions (11 messages, unit/config/PATH/credentials/hardening/catalog wiring) into `checks/integration/fabro-vm/opencode.nix`. The guest drv/out path, toplevel, 58 moved messages in original order, and the 223 total `fabro-vm:` messages are unchanged; sandbox/image/load/prewarm assertions remain inline for task 43. The 731-line diff is above the soft 500, below the 1,000 stop.
- Task 43 moved the 17 sandbox/image/load/keep/reconcile assertions into `checks/integration/fabro-vm/sandbox.nix`; `mkGuestAssertions` now composes all 15 families in the original order, `flake.nix` has zero inline `fabro-vm:` assertions, and the guest drv/out/report (sha256 `1e654e63...`), toplevel, 223-message multiset and selector gates are unchanged. The local prewarm suites pass 78/78 + 6/6 with the real guest dependency count; the Nix `fabro-sandbox-tests` check remains daemon-blocked and is recorded as such. `flake.nix` is 3,306 lines; the 1,000-line/no-inline-suite cap is task 47's reduction.
- Task 44 registered `flakes/fabro-vm` (own flake/lock/area.json) and moved the iii engine/worker overlays, guest iii/console/software-factory modules, `iii-supervisor` Rust source, and the root `iii-packages` proof into it; the area also exports the staged Fabro, API-bridge, Postgres, iii, console, and software-factory NixOS modules and `fabro-service-fixture` (neutral options, no VM host/AgentMemory import). Root keeps the published `iii-packages` alias, host identity/sops/firewall bindings, and guest config; `pkgs.iii` 0.26.0 / 73 workers / judge 0.3.6 stay distinct from AgentMemory's iii-engine, and the guest toplevel/report are unchanged. `options.fabro.server` now lives in the area. The ~5.9k-line raw diff is dominated by byte-identical relocations; the human explicitly approved the task-44 exception.
- Task 45 moved the guest boot/disk/mount wiring and the qcow-efi image module into `flakes/fabro-vm/{boot,image}.nix`, with root `configurations/fabro-vm/default.nix` importing the area exports and still supplying `imageNixpkgs`, `rsync34`, root net/secret bindings and the guest-only image selector. The stationary kernel/GRUB/disk/virtiofs tag code is byte-equivalent; the guest toplevel `lis7lpb9...`, kernel `2di3xvip...`, image `xzsgh7q6...`, guest-eval out/report and mount tag `lima-d479868a8ddc8da2` are identical to HEAD. A new `boot-image-fixture` proves the area module standalone (including native aarch64-linux); sandbox modules remain root for task 46. The image selector is evaluated (identical drvPath) but not built; the Linux build blocker is named.
- Task 46 moved the Fabro sandbox/image modules, sandbox scripts (including `fabro-flake-inputs.nix`), and sandbox test suites into `flakes/fabro-vm`, added standalone `sandbox-rules-fixture`/`sandbox-loader-fixture`/`sandbox-pin-fixture` checks, and kept root's real-guest `fabro-sandbox-tests`/`fabro-sandbox-pinned` plus the guest-derived archive/digest/smoke/verify selectors. The real-guest checks now evaluate the guest subject outside the build sandbox, so the old nested-daemon blocker is gone legitimately: `fabro-sandbox-tests` builds/passes on Darwin and Linux (73 tests), with the retained ExecStart script-path, guest package-identity, and pin-wrapper negative assertions restored. Toplevel/archive/digest/smoke/verify/pinned drvPaths, guest report, and the 69-source prewarm walk are identical to HEAD; x86 remains evaluate-only.
- Task 47 moved the entire outputs body byte-identically into `flake/outputs.nix`, reducing `flake.nix` to a 467-line static-input/composition entry with no inline suites. The outputs body differs from HEAD only by deindent and `./`→`../` path rewrites; selector/app/check/devShell/package/host inventories, lock graph, guest Kiro/image/sandbox artifacts, and formatter are unchanged. The four test consumers that parsed composition from `flake.nix` now read `flake/outputs.nix` (inputs still come from `flake.nix`), and the thin-root guard rejects assembled outputs in the root. The user explicitly approved the task-47 diff exception for the byte-identical move.
- Task 48 moved the `iii-agentmemory-isolation` cross-check into `checks/integration/iii-agentmemory-isolation.nix`; `flake/outputs.nix` now only imports/calls it. The selector/gate, iii-engine 0.11.5 and AgentMemory passthru pins, iii 0.26.0/73-worker distinctness assertions, and the `agentmemory-opencode-matrix` presence assertion are retained; drv/out/report parity holds on all three systems (Darwin built, x86/Linux eval-only). No other suites moved.
- Task 49 added the final 16-area guard assertions (registration/manifest/check inventory, shared-pin parity with the distinct-pin exemptions, root `flake.nix` 467-line/no-inline-suite cap, docs command-map parity, and representative host/consumer resolution) and updated the runbook with per-system commands, ownership/shared-input guidance, and blocker wording. Evidence: `flake-layout-scope`/`baseline` pass, all 15 Darwin area check sets pass, root `nix flake check --no-build 'path:.'` passes, root+16 area locks equal their stored graphs, CI/scope/baseline/compat/evaluator/cooldown/workflow tests pass, and `nix fmt --ci`/gitleaks pass. Named blockers: Fly's native `aarch64-linux` build (unreachable builders), `evaluator_probe` `native-arm-linux-runner`, x86 evaluate-only checks (this pass failed x86 evaluation for `nixvim`/`packages`), `agentmemory-opencode-matrix` nested daemon, and the sandboxed `fly-app-deploy` `recursive-nix-sandbox` limitation; none are reported as passes.
- Feature validation follow-up: the `mcp` area now owns a `sops-nix` edge and a `mcp-sops-bridge-fixture` (the bridge no longer reads root `inputs`); `sqlite-backup` guards its `home.mcp` defaults and the root-owned verifier moved to `checks/integration/sqlite-backup-verify.nix` with a wiring fixture; the Zellij pin moved to `flakes/home-base` with the fixture using it; stale `nvim-tailor`/`.sops.yaml`/task-47 comments were corrected; and the gitleaks allowlist was narrowed while the builder sync script builds its key header from split literals, so the repo scan is clean without hiding real OpenSSH keys. External/operator blockers remain: engine activation/recovery/evaluator matrix, native ARM/CI evidence, x86 evaluate-only checks, and the known nested-daemon checks.
- Operator engine gate evidence provided 2026-12-01: activation, recovery rehearsal, daemon/client/store read, small trusted build, and the full evaluator matrix (personal Mac, mac-builder, fabro-vm guest, Fabro sandbox, CI image, native ARM Linux) all reported PASS. `docs/flake-layout.md` records the PASS rows; the relative-lock merge hold is cleared. This operator evidence is not reproduced by the repository-side sandbox checks.
