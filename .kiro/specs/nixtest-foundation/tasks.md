# Implementation Plan

- [ ] 1. Establish the runner and owner adapters

- [x] 1.1 Pin the test runner for root and Home Base
  - Add the immutable Nixtest source to the root and Home Base standalone inputs.
  - Make the composed Home Base input follow the root pin; preserve the `lib` directory identity.
  - Add an assertion that standalone and composed records agree on source identity and `narHash`.
  - _Requirements: 3.1, 3.2_
  - _Boundary: Root and Home Base test-only inputs_

- [x] 1.2 (P) Add a root contract adapter and conformance cases
  - Serialize normalized cases as literal JSON and run the pinned comparison tool.
  - Cover a passing case, mismatch, export failure, empty/duplicate selection, apostrophe/newline round-trip, and a null-valued observation.
  - **Observable completion:** the focused root conformance check passes valid cases and fails every invalid fixture with its selector or case identified.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.1, 4.1, 4.2_
  - _Boundary: Root contract adapter_
  - _Depends: 1.1_

- [x] 1.3 (P) Add the Home Base adapter and valid pilot seed
  - Add an owner-local adapter that follows the root conformance contract.
  - Add the valid Tailscale Serve fixture and record it as the first Home Base parity row.
  - **Observable completion:** the standalone Home Base selector compares the expected rendered values without evaluating a root host or unrelated area suite.
  - _Requirements: 1.1, 5.1, 5.3, 5.4_
  - _Boundary: Home Base pilot_
  - _Depends: 1.1_

- [ ] 2. Add observations and preserve production isolation

- [x] 2.1 Validate the observation collector
  - Accept only declared `(suite, case)` slots and replace only a `null` actual-value placeholder in a temporary manifest.
  - Reject missing, extra, duplicate, malformed, and null-valued observations that do not match the declared mapping; preserve a success-with-warning observation and its structured result.
  - **Observable completion:** collector conformance cases prove invalid mappings fail and leave unselected cases unchanged.
  - _Requirements: 2.1, 2.3, 2.4, 4.2_
  - _Boundary: Observation collector_
  - _Depends: 1.2_

- [x] 2.2 Add the Home Base evaluator companion
  - Evaluate one fixed invalid Tailscale Serve fixture outside the check derivation and return its actual status and diagnostic streams.
  - Use only the locked fixture and a temporary environment; fail on process-start errors, timeout, signal, unexpected success, or unrelated Nix/store errors.
  - **Observable completion:** the pilot result matches the intended invalid-option diagnostic and rejects an unrelated evaluator failure.
  - _Requirements: 2.2, 2.3, 2.4, 3.4, 4.3, 5.2_
  - _Boundary: Home Base evaluator app_
  - _Depends: 1.3, 2.1_

- [x] 2.3 Exclude the runner from deployed outputs
  - Exclude only the `nixtest` input from Darwin registry/search-path generation and the recursive Fabro prewarm traversal.
  - Add regression coverage proving unrelated registry inputs and prewarmed sources remain unchanged.
  - **Observable completion:** the lock remains usable for tests while registry and deployment-prewarm outputs contain no Nixtest source.
  - _Requirements: 3.3, 3.4_
  - _Boundary: Production registry and prewarm_
  - _Depends: 1.1_

- [x] 2.4 Stage test sources outside deployment prewarm
  - Stage the locked test source and required paths in the connected validation worker's local store/cache, keyed by system and lock identity.
  - Prove non-test metadata/host operations work offline with deployment prewarm alone, then run the pilot offline with separate test staging.
  - **Observable completion:** missing staged inputs fail preflight; staged and non-test offline probes pass without adding test paths to a deployed closure.
  - _Requirements: 3.1, 3.5, 4.4_
  - _Boundary: Validation-worker staging_
  - _Depends: 2.1, 2.2, 2.3_

- [x] 3. Route the foundation pilot

  - Select the focused Home Base check and its declared evaluator app on the supported native ARM rows.
  - Verify both the valid render and expected invalid diagnostic complete on `aarch64-darwin` and `aarch64-linux`.
  - **Observable completion:** the existing Home Base lane reports the focused check and app; either failure makes that lane fail.
  - _Requirements: 1.5, 2.2, 4.1, 4.4, 5.1, 5.2, 5.3, 5.4_
  - _Boundary: Home Base pilot CI route_

## Implementation Notes

- Do not expose a nested-evaluator store URL through an env var named `NIX_STORE`; the Nix CLI consumes that name. Tasks 1.2/2.2 use `NIX_TEST_STORE`.
- The Home Base adapter is a self-contained, byte-identical copy of the root adapter; standalone area captures cannot see root files. Keep the two in sync when the contract changes.
- Observation input is a JSON list of `{suite, case, actual}`; only `unit` cases with `actual = null` are slots. Missing observations fail even when the expected value is null; null values are allowed for declared slots and compared by the pinned CLI.
- The Home Base evaluator app is `nixtest-eval-tailscale-serve`; it emits a collector-compatible observation for the listener-port-below-range diagnostic. Task 3 must declare the diagnostic slot and route the check plus app in the Home Base lane.
- Registry and Fabro prewarm skip only the exact `nixtest` name (recursively, including the Home Base follows edge); `nixtest-*` siblings and unrelated inputs stay, and the filter must not force the test input during name discovery.
- `scripts/nixtest-stage-inputs.py` keys the runner-local manifest on system plus both lock identities (schema 2); the CI home-base row stages and preflights before builds and runs the gated isolated-store integration proof. The evaluator app's `--offline` flag is opt-in and default-off.
- The Home Base area lane runs `nixtest-tailscale-serve` plus `nixtest-eval-tailscale-serve` on both native ARM rows, with unmasked failure propagation; no x86 row is emitted and the legacy `tailscale-serve-render` check remains.

