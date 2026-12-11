# Implementation Plan

> Roadmap dependency: complete `nixtest-foundation` first. The area-owned fixtures remain in `nixtest-area-contracts`; this plan uses actual root/guest subjects. Root tasks are sequential because each family is registered through the shared root output map.

- [x] 1. Establish root case registration
  - Connect the foundation adapter to root-owned case modules and per-case diagnostic apps without changing production host outputs.
  - Add a conformance case proving one selected root case does not force an unrelated host/probe.
  - **Observable completion:** the root output exposes a focused check and lazy companion fixture with the expected owner/case identity.
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 4.1, 4.2, 4.3, 5.1, 5.2_
  - _Boundary: Root test output and lazy probe registry_

- [ ] 2. Migrate root host and application contracts

Each family task adds its separate case module and coverage row, registers its focused root check and any required companion in the shared output map, and runs that family selection before proceeding to the next task.

- [x] 2.1 Migrate Linux builder root projections and README source contract
  - Map and port actual Linux builder values, rendered builder-file content, `meta.mainProgram`, and the documented README expression.
  - Preserve the root host subject, positive control, supported systems, and the documented `meta.mainProgram` expression.
  - **Observable completion:** the root Linux selector and any declared companion pass the valid fixture and distinguish each mapped failure.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root Linux builder case and output_
  - _Depends: 1_

- [x] 2.2 Migrate Mac builder, Fabro Darwin, and Lima root projections
  - Map and port actual root host projections and generated artifacts for these distinct hosts.
  - Preserve each baseline subject and its system-specific applicability; keep runtime build/service checks separate.
  - **Observable completion:** each focused selector checks its own root subject and retains the original platform classification.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Mac builder, Fabro Darwin, and Lima root projections_
  - _Depends: 2.1_

- [x] 2.3 Migrate personal Linux builder pin diagnostics
  - Preserve the missing-pin successful warning and serialized output separately from malformed-key rejection.
  - Use the actual personal configuration with a fixed missing-file fixture and malformed public-key fixture.
  - **Observable completion:** the selected companion reports the baseline warning status/output and the exact malformed-key diagnostic without host activation.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.4_
  - _Boundary: Personal Linux builder pin cases_
  - _Depends: 2.1_

- [x] 2.4 Migrate personal Tailscale host contracts
  - Map and port personal-host defaults, disabled state, and declarative service/activation values.
  - Keep live service or activation behavior in its existing runtime gate.
  - **Observable completion:** the focused root selector uses the actual personal configuration without activation, live infrastructure, or credentials.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Personal Tailscale root projection_
  - _Depends: 2.1_

- [x] 2.5 Migrate LiteLLM catalog field and required-value diagnostics
  - Map catalog field-mismatch and missing-field fixtures to the production evaluator's status and diagnostic.
  - Preserve an independent valid catalog projection as a control.
  - **Observable completion:** focused catalog cases fail on each mapped invalid field and pass the valid control.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Root LiteLLM catalog field cases_
  - _Depends: 1_

- [x] 2.6 Migrate LiteLLM identity, provider, duplicate, and default diagnostics
  - Port the remaining catalog validation fixtures with their exact invalid values and required messages.
  - Preserve valid/independent-evaluation controls and reject unrelated evaluator failures.
  - **Observable completion:** every remaining catalog validation row has a named case and expected status/message.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2_
  - _Boundary: Root LiteLLM catalog identity cases_
  - _Depends: 2.5_

- [x] 2.7 Migrate LiteLLM service render contracts
  - Assert generated service configuration and wrapper output that the baseline reads.
  - Preserve credential-exclusion controls; leave service startup and process behavior in the runtime suite.
  - **Observable completion:** the focused check compares the actual declared output and the existing service runtime command still runs.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3_
  - _Boundary: Root LiteLLM service output_
  - _Depends: 1_

- [ ] 2.8 Migrate Git MCP host signing diagnostics
  - Port identity, registration, and option-negative cases against the real Darwin toplevel, including enabled/disabled controls where the baseline distinguishes them.
  - Use locked fixture values only; preserve expected diagnostics and valid signer controls without actual key material or host activation.
  - **Observable completion:** focused host cases distinguish intended rejections from successful controls without evaluating an area fixture.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root Git MCP signing host cases_
  - _Depends: 1_

- [ ] 2.9 Migrate Git MCP wire-format validation cases
  - Port malformed signature, key, size, encoding, and parser-negative cases with the baseline's accepted control and forbidden stack-overflow result.
  - **Observable completion:** every mapped wire-format case compares the actual root diagnostic and expected status.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.3, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.4_
  - _Boundary: Root Git MCP signing wire cases_
  - _Depends: 2.8_

- [ ] 2.10 Migrate Git MCP Nix source and command contracts
  - Preserve the real source scanner's string/comment/let/heredoc controls and Nix parse controls as separate named observations.
  - Keep Go-before-Node and signer execution ordering in the runtime suite.
  - **Observable completion:** the focused source-contract check detects baseline decoys and the existing runtime command order remains unchanged.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3_
  - _Boundary: Root Git MCP source contract_
  - _Depends: 2.9_

- [ ] 2.11 Migrate AgentMemory root matrix and package-selection contracts
  - Use actual root host projections for module enablement and declarative package provenance.
  - Keep package contents, activation, importer, and OpenCode runtime failures in the existing runtime suites.
  - **Observable completion:** focused host cases cover the root matrix without reading built package files or secret values.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.2, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root AgentMemory matrix_
  - _Depends: 1_

- [ ] 2.12 Migrate Pi root host wiring contracts
  - Assert actual personal-host Pi module enablement, disablement, and declaration wiring from the root configuration.
  - Retain Pi process, adapter, and plugin behavior in the current runtime harness.
  - **Observable completion:** focused root cases use the host subject, while the existing Pi runtime suite stays reachable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root Pi host wiring_
  - _Depends: 1_

- [ ] 2.13 Migrate RTK root host declarations
  - Assert the actual personal-host RTK wiring and effective Nix configuration.
  - Keep plugin startup/rewrite behavior in the existing application suite.
  - **Observable completion:** the root RTK selector checks host wiring independently of plugin runtime tests.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root RTK host wiring_
  - _Depends: 1_

- [ ] 2.14 Migrate GH Stack and grep.app root registration contracts
  - Assert root server registration and declared inputs for these two MCP tools.
  - Retain proxy/search protocol, timeout, and loopback behavior in their current runtime tests.
  - **Observable completion:** each registered root server has a focused case and its runtime suite still runs.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root GH Stack and grep.app registration_
  - _Depends: 1_

- [ ] 2.15 Migrate ast-grep root package contracts
  - Assert root package identity and module wiring; preserve packaged executable smoke checks in the runtime suite.
  - **Observable completion:** the root Nixtest case verifies the declarative selector without replacing `--help` or binary execution coverage.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root ast-grep package contract_
  - _Depends: 1_

- [ ] 2.16 Migrate Fly root source-input contracts
  - Check the actual consumer fixture's declared input and lock-source contract using full source capture.
  - Retain loopback deployment, credentials, publish, and reconciliation cases in the native Linux runtime lane.
  - **Observable completion:** the focused Nix case detects source/lock drift and the existing Fly runtime tests remain reachable.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 2.4, 3.1, 3.2, 3.3, 4.1, 4.2, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root Fly source fixture_
  - _Depends: 1_

- [ ] 3. Verify root selector compatibility and probe laziness
  - Enumerate root checks/apps without forcing unrelated host outputs or companion probes; preserve baseline public selectors and supported systems.
  - Reject an empty applicable selection, distinguish `.drvPath` evaluation from case execution, and keep actual secrets/host activation out of probes.
  - **Observable completion:** the laziness fixture passes and a blocked-platform probe is recorded as excluded, not passed.
  - _Requirements: 4.1, 4.2, 4.3, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Root selector and lazy probe integration_
