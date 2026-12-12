# Implementation Plan

> Roadmap dependencies: complete `nixtest-area-contracts` and `nixtest-root-contracts` first. The external branch-protection setting is out of scope and is not a retirement gate.

## 1. Compose pins and route checks

- [x] 1.1 Synchronize composed area pins and the Fly consumer lock
  - Add root `follows` edges for area-owned Nixtest inputs after those pins exist; preserve the Home Base edge established by the foundation.
  - Check root, standalone-area, composed-area, and full-capture Fly consumer identities, including revision, `narHash`, and `dir`.
  - **Observable completion:** lock validation reports the expected source identity for each area and the Fly fixture from its full source capture.
  - _Requirements: 1.1, 1.2, 5.3_
  - _Boundary: Root/area follows and lock integration_

- [x] 1.2 Route area and root checks through the existing CI plan
  - Add area selectors and owner-scoped apps to existing system rows; add root selectors, trigger paths, and companion names to the root catalog.
  - Keep platform-inapplicable rows blocked or excluded rather than passed.
  - **Observable completion:** a changed area or root contract input selects its check and any required app on the applicable existing runner.
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 3.1, 3.2_
  - _Boundary: Area matrix and root selector catalog_
  - _Depends: 1.1_

- [x] 1.3 Verify full/scoped routing and in-repository failure propagation
  - Exercise changed area, root test, fixture, driver, and lock paths in planner tests and workflow checks.
  - Inject missing and failing check/companion results; verify the existing `Required result` job fails.
  - Verify the Fly Nix check runs in the native ARM Linux lane alongside the existing loopback deployment checks.
  - **Observable completion:** full and scoped plans select the same migrated coverage for a given input, and missing/failing outputs fail the in-repository result.
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 3.4_
  - _Boundary: CI planner and workflow regression_
  - _Depends: 1.2_

## 2. Reconcile executed parity evidence

- [x] 2.1 (P) Reconcile module-area parity evidence
  - Compare builders, Fabro, Fabro VM, Home Base, and macOS Desktop ledger rows with focused output and selected native CI results.
  - Keep any row without matching expected output/diagnostic evidence as `retained`, `blocked`, or `excluded`.
  - **Observable completion:** each module-area row is marked `ported` only with a passing valid control and intended negative result on its applicable runner.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 3.3_
  - _Boundary: Module-area coverage records_
  - _Depends: 1.3_

- [x] 2.2 (P) Reconcile application-area parity evidence
  - Compare AgentMemory, Pi, MCP, oMLX, and OpenCode ledger rows with focused check/app outputs and retained runtime gates.
  - Preserve blocked or platform-excluded rows without reporting a pass.
  - **Observable completion:** each application-area row records its replacement selector, actual result, platform, and runtime disposition.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 3.3_
  - _Boundary: Application-area coverage records_
  - _Depends: 1.3_

- [x] 2.3 (P) Reconcile root host and builder parity evidence
  - Compare root builder, personal-host, guest, and generated-file rows with their actual check/app observations.
  - Keep warnings, rejections, and blocked platforms distinct from ordinary passes.
  - **Observable completion:** every root host/builder row marked `ported` preserves its baseline subject, status, and diagnostic.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.3_
  - _Boundary: Root host coverage records_
  - _Depends: 1.3_

- [x] 2.4 (P) Reconcile LiteLLM and Fly root parity evidence
  - Compare LiteLLM catalog/service and Fly source rows with focused output, evaluator observations, and surviving runtime commands.
  - Preserve independent valid controls, forbidden diagnostics, and direct-only baseline registrations.
  - **Observable completion:** each `ported` row links the expected status/output and the selected in-repository CI result.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.3_
  - _Boundary: Root LiteLLM and Fly coverage records_
  - _Depends: 1.3_

- [x] 2.5 (P) Reconcile Git MCP root parity evidence
  - Compare signer, wire-format, and source-scanner rows with actual companion/check output and retained runtime ordering.
  - Keep blocked cases and expected warning/rejection status distinct.
  - **Observable completion:** every `ported` Git MCP row has a case result and selected CI result linked in its coverage record.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.3_
  - _Boundary: Root Git MCP coverage records_
  - _Depends: 1.3_

- [x] 2.6 (P) Reconcile GH Stack, grep.app, and ast-grep root parity evidence
  - Compare each tool-registration/package row with its focused root result and retained packaged runtime check.
  - Preserve blocked or excluded platform status.
  - **Observable completion:** each root tool row marked `ported` links one selected check/app result and its surviving runtime gate.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.3_
  - _Boundary: Root tool coverage records_
  - _Depends: 1.3_

- [x] 2.7 (P) Reconcile AgentMemory, Pi, and RTK root parity evidence
  - Compare actual-host/module rows with their focused check/app results and surviving importer, adapter, or plugin runtime gates.
  - Keep secret validation, blocked lanes, and successful controls separate.
  - **Observable completion:** each root module row marked `ported` links its subject, case, runner, and in-repository CI result.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.3_
  - _Boundary: Root personal-host application coverage_
  - _Depends: 1.3_

## 3. Retire only evidence-backed assertions

- [x] 3.1 (P) Retire ported module-area Nix assertions
  - Remove only builders, Fabro, Fabro VM, Home Base, and macOS Desktop rows marked `ported` in 2.1.
  - Retain blocked rows, shared helpers used by runtime tests, and the foundation Home Base pilot row exactly once.
  - **Observable completion:** no unported module-area assertion is deleted and all surviving runtime tests still resolve their helpers.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Module-area legacy case cleanup_
  - _Depends: 2.1_

- [x] 3.2 (P) Retire ported application-area Nix assertions
  - Remove only AgentMemory, Pi, MCP, oMLX, and OpenCode rows marked `ported` in 2.2.
  - Retain plugin, package, process, database, importer, and other runtime assertions and all helpers they still use.
  - **Observable completion:** blocked rows and every surviving runtime entrypoint remain present and runnable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Application-area legacy case cleanup_
  - _Depends: 2.2_

- [x] 3.3 (P) Retire ported root host and builder Nix assertions
  - Remove only root host/builder rows marked `ported` in 2.3.
  - Keep root runtime deployment, artifact, process, and service checks intact.
  - **Observable completion:** real-host runtime gates still use the same production subject and blocked Nix rows remain in the legacy suite.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Root host legacy case cleanup_
  - _Depends: 2.3_

- [x] 3.4 (P) Retire ported LiteLLM and Fly root Nix assertions
  - Remove only LiteLLM catalog/service and Fly source-input rows marked `ported` in 2.4.
  - Retain generated artifact, deployment, credentials, loopback, and service execution checks.
  - **Observable completion:** all runtime gates still execute while the legacy Nix rows remain for any blocked case.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Root LiteLLM and Fly case cleanup_
  - _Depends: 2.4_

- [x] 3.5 (P) Retire ported Git MCP Nix assertions
  - Remove only Git MCP host, wire-format, and source rows marked `ported` in 2.5.
  - Keep signer deadlines, Go-before-Node order, package smoke, and runtime tool behavior unchanged.
  - **Observable completion:** any blocked Git MCP row remains in the legacy suite and surviving runtime commands still have their required inputs.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Root Git MCP legacy cases_
  - _Depends: 2.5_

- [x] 3.6 (P) Retire ported GH Stack, grep.app, and ast-grep Nix assertions
  - Remove only root registration/package rows marked `ported` in 2.6.
  - Preserve proxy protocol, search-client, and packaged executable runtime tests.
  - **Observable completion:** blocked rows remain and every surviving runtime suite still resolves its helper and package inputs.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Root GH Stack, grep.app, ast-grep legacy cases_
  - _Depends: 2.6_

- [x] 3.7 (P) Retire ported AgentMemory, Pi, and RTK root Nix assertions
  - Remove only root module/provenance rows marked `ported` in 2.7.
  - Preserve AgentMemory activation/importer, Pi adapter, and RTK plugin behavior tests and their dependencies.
  - **Observable completion:** no surviving runtime package or test depends on a removed manifest/helper.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 4.1, 4.2, 4.3_
  - _Boundary: Root AgentMemory, Pi, and RTK legacy cases_
  - _Depends: 2.7_

## 4. Complete the migration audit

- [ ] 4. Reconcile the final ledger and contributor run guide
  - Reconcile every baseline case as `ported`, `retained`, `blocked`, or `excluded` with owner, selector, platform, and evidence reference.
  - Remove only JS/TS helpers and manifests with no remaining package or runtime-test consumer.
  - Update focused commands and offline staging guidance; distinguish executed checks from evaluation-only and blocked results.
  - **Observable completion:** the final audit accounts for every in-scope baseline assertion and leaves runtime tests and external branch-protection settings out of scope.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 4.1, 4.2, 4.3, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Cross-owner final audit and contributor instructions_
  - _Depends: 3.1, 3.2, 3.3, 3.4, 3.5, 3.6, 3.7_

## Implementation Notes

- `tests/flake-layout/flake_scope.test.py` is not wired into a nix check; the real lock gate is `scripts/flake-scope.py matrix` in the `scope-matrix` job, and `scripts/flake-scope.py validate` reports the per-area and Fly-fixture `nixtest` identity.
- 3.6 removed no JS case: the three surviving `tests/{gh-stack,grep-app,ast-grep}-mcp/hm-render.test.js` tests are all retained runtime gates (packaged executable, wrapper, runbook), and the `ported` rows' baselines either duplicated a retained test or were removed with the task 3.2 mcp check retirement. Task 4 must normalize those rows' `baselineCase.file`/`test` (their subjects are Nix declarations, not the JS test) and resolve the gh-stack row shared by a `ported` and a `retained` row; the unused `tests/{grep-app,ast-grep}-mcp/index.js` shims and stray `;` statements are also audit items.
- Task 4 cleanup candidates: `tests/agentmemory-opencode/host-matrix.nix` still serializes inert matrix-only fields (`allGeneratedText`, `agentMemory.*`, `mcp.*`, `consumers.*`, `secretReference`, `instructions.*`) with no reader; `docs/dead-nix-cleanup-ledger.md` still points the AgentMemory capture/sole-path rows at the deleted matrix/host-render tests; `tests/agentmemory-opencode/cutover-contract.test.js` "common producers and consumers…" has an empty body (pre-existing).
- Task 4 audit note: `tests/nixtest-migration/coverage/root-litellm-catalog.json` prose says 12 deployments / 11 logical ids / 7 forwarded ids, while the executing case and the retired baseline assert 19 / 18 / 12; reconcile the row text.
- Root legacy checks such as `lima-vm-service`/`personal-tailscale-service` were fixture producers for a single ported test; retire the check only after reading its HEAD definition and proving the replacement asserts the same production subject.
- Verification lesson: `nix eval .#checks...attrNames` and `ci-plan check-inventory` do not force a check's derivations; a retired helper can still be imported by a surviving case. Evaluate `nix eval --raw 'path:.?dir=flakes/<area>#checks.<system>.<selector>.drvPath'` for every surviving migrated case after a cleanup (some heavy ones, e.g. `nixtest-lima-vm`, exceed the local budget and must be reported as skipped).
- Retiring a legacy check whose cases are all `ported` also removes its selector and every inventory reference (`ci-root-checks.json`/`AREA_CHECKS`/policy/baseline/docs), because a zero-test check is a vacuous green. Ledger `registration`/`fixture`/`gate` fields keep the retired baseline provenance; `platforms`/`ci` describe current routing and must not name a retired selector.
- Task 4 audit note: `root-pi.json` row 2 is labelled `baselineSubcase: "added disablement coverage: …"`; the named baseline test in `tests/agentmemory-opencode/cutover-contract.test.js` only asserts the enabled host, so re-label it as new-contract coverage in the final inventory.
- Task 4 audit note: `root-ast-grep.json` row 5 attributes a `baselineSubcase` (selector wiring / package overlay delegation) to `tests/ast-grep-mcp/hm-render.test.js`, which only has three metadata/build tests; that contract lives in `tests/nixtest-migration/root/ast-grep.nix`. Re-label it as a new-contract row or a real baseline subcase during the final inventory.
- Open baseline case for the task 4 audit: `tests/git-mcp/hm-render.test.js` "fixture-injected signerPackage installs the selected Go signer package" has no row in either Git MCP root record; account for it as retained or out-of-scope when the final inventory is reconciled.
- The `fly-shell` lane triggers include `checks/integration/root-fly-source.nix`, `tests/nixtest-migration/root/fly-source.nix`, and its fixtures, so a Fly contract-only change runs the ARM Linux Nix check next to the loopback gates.
- Coverage ledgers carry `ci` (selector → inventory/job/systems/companions) and `platforms` (status + command) evidence; `tests/nixtest-migration/coverage.test.py` validates them and runs in the `scope-matrix` job. Ledgers reconciled so far are listed in its `RECONCILED_RECORDS`.
- Root selector companions are declared in `.github/ci-root-checks.json` (`companions`) and run inside the required root jobs; the `Required result` job has no checkout, so companion/selector correspondence is enforced by the planner, not by the aggregate.
