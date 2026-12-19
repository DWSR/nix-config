# Implementation Plan

Use the [file structure plan](design.md#file-structure-plan) for task ownership. Run the real-runtime checks on a disposable `aarch64-linux` builder. Report unavailable infrastructure as unverified; do not substitute a mock for the integration gate. No test or delivery step changes the deployed guest.

- [ ] 1. Establish package and test foundations
- [x] 1.1 Pin the Rust workspace and expose the Linux worker package
  - Declare the worker and helper build targets, lock `iii-sdk` and dependencies, and package them through the area flake.
  - Review the generated lock separately under the repository's implementation diff rule; do not assume an exception.
  - The area package builds both targets on `aarch64-linux` without changing the official catalog or host configuration.
  - _Boundary: Rust workspace, worker package export_
  - _Requirements: 7.1_

- [x] 1.2 Define helper framing and build the offline reference image
  - Deliver sized helper request and response frames for keeper, exec, and file operations, plus a fixed keeper entry point.
  - Include the helper and the reference interpreters without host mounts. Export the image and manifest identity.
  - A local preload resolves the documented image digest and the image can start the keeper offline.
  - _Boundary: Helper protocol, image package_
  - _Requirements: 2.2, 3.2, 5.2, 7.1_

- [ ] 1.3 Provide the disposable rootless Podman and iii fixture
  - Create the mapped account, user session, isolated config/store, preloaded image, and private worker listener from the design.
  - Add a reusable invocation probe and expose the Linux-only check.
  - The independent canary starts in real rootless Podman; the private engine's public sandbox call returns `S301` before the adapter connects.
  - _Boundary: Disposable fixture and check export_
  - _Requirements: 1.4, 5.1, 7.2_
  - _Blocked: written and evaluation-verified only; the configured `aarch64-linux` builder rejects the `nixos-test` feature and has no `/dev/kvm`, so the fixture's real-runtime assertions (rootless canary, preload digest, `S301`) have never executed._

- [ ] 2. Build the contract, policy, and session control plane
- [x] 2.1 Define the pinned ephemeral wire and error types
  - Implement request and result shapes, discovery metadata, defaults, and sandbox error envelopes from the pinned schema.
  - Independent contract fixtures check the 16 operation IDs, argument alternatives, and success and error serialization.
  - _Boundary: Adapter wire types_
  - _Requirements: 1.1, 1.2, 1.3_

- [ ] 2.2 (P) Validate private runtime policy and image selection
  - Validate operator configuration, catalog identities, limits, and allowed request options before they reach the driver.
  - Policy tests accept approved catalog keys and valid limits, and reject unknown image refs, egress requests, and over-budget inputs.
  - _Boundary: Policy and catalog_
  - _Depends: 1.3_
  - _Requirements: 1.3, 2.1, 2.2, 5.4_

- [ ] 2.3 Implement the bounded local Podman transport
  - Confine lifecycle commands to the absolute local binary, private environment, and owned targets. Add typed, bounded host-to-helper exchange.
  - Driver tests show fixed policy argv, handle ownership, bounded I/O, and error translation without logging payloads or raw stderr.
  - _Boundary: Podman driver_
  - _Depends: 1.2, 2.2_
  - _Requirements: 2.2, 5.1, 5.2, 5.3, 5.4, 6.5_

- [ ] 2.4 Verify effective container policy before admission
  - Use the fixture keeper to verify the actual identity, cgroup limits, mounts, and namespace policy. Apply the check at startup and before each workload is admitted.
  - A passing fixture admits a keeper, while missing or inconclusive inspection blocks admission with a redacted reason.
  - _Boundary: Podman driver validation, fixture integration_
  - _Depends: 1.3, 2.3_
  - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5_

- [x] 2.5 Track sandbox handles and reserve capacity
  - Pair owned IDs with session state, deadlines, and scoped operation slots. Provide before-start and before-use admission checks.
  - State tests show isolated session handles, correct list fields, unknown-handle errors, and refusal when capacity is reserved or exhausted.
  - _Boundary: Session controller_
  - _Requirements: 2.3, 2.4, 2.5, 5.4_

- [x] 2.6 Retire and reconcile owned sandboxes
  - Implement exclusive store locking and startup reconciliation, stop, expiry, and failed-creation recovery through one retirement path.
  - Bound stop/remove attempts, verify absence, and keep unconfirmed records against capacity with admission closed.
  - Lifecycle tests show retirement is race-safe, `wait:true` requires reclamation, and cleanup cannot select unrelated containers.
  - _Boundary: Session controller_
  - _Requirements: 2.6, 3.5, 6.1, 6.2, 6.3, 6.4_

- [ ] 3. Implement guest execution, files, and byte channels
- [x] 3.1 Execute commands through the fixed guest helper
  - Apply staged argv, stdin, environment, and working-directory semantics to the child only. Separate workload output from terminal status frames.
  - Helper tests reproduce streams and exact normal exit statuses, including 125–127, and demonstrate bounded output and no helper descriptor inheritance.
  - _Boundary: Guest exec helper_
  - _Depends: 1.2_
  - _Requirements: 3.1, 3.3, 5.4_

- [x] 3.2 (P) Anchor workspace lookup and metadata inside the guest
  - Resolve paths against the workspace descriptor and add listing and stat behavior without following symlink targets.
  - Tests show valid metadata and rejection of workspace escape, mount crossing, and invalid paths.
  - _Boundary: Guest workspace path and metadata helper_
  - _Depends: 1.2_
  - _Requirements: 4.1, 4.4_

- [x] 3.3 Add confined directory and metadata mutations
  - Implement directory creation, remove, move, and mode/ownership policy on workspace entries using the confined lookup seam.
  - Tests verify recursive and overwrite behavior, permission failures, and no mutation beyond the workspace.
  - _Boundary: Guest workspace mutation helper_
  - _Requirements: 4.1, 4.4_

- [x] 3.4 Implement bounded workspace search and replacement
  - Apply the pinned grep and sed selection and matching options through the confined workspace walker.
  - Tests cover literal and regex matching, allowed file selectors, returned counts, invalid patterns, and bounded traversal/results.
  - _Boundary: Guest workspace text helper_
  - _Requirements: 4.1, 4.4, 5.4_

- [x] 3.5 Implement bounded file reads and atomic writes
  - Read one regular file with its metadata and publish staged writes only after complete input. Keep bytes and paths inside the workspace.
  - Tests preserve binary data and show interrupted or oversized input does not publish a partial file.
  - _Boundary: Guest workspace byte helper_
  - _Requirements: 4.1, 4.2, 4.3, 4.4, 5.4_

- [ ] 3.6 (P) Add bounded SDK channel transfers
  - Use the fixture worker listener to create channel pairs and verify binary frames, clean EOF, abort, deadline, and wrong-direction behavior without a registered adapter.
  - Channel tasks release their budgets on completion or cancellation, never log keys, and distinguish an aborted upload from a successful close.
  - _Boundary: Adapter channel transport_
  - _Depends: 1.3, 2.1_
  - _Requirements: 4.2, 4.3, 5.4, 6.5_

- [ ] 4. Assemble the public adapter
- [ ] 4.1 Register discovery, catalog, and lifecycle operations
  - Integrate the SDK with policy and sessions. Complete preflight, exclusive locking, and reconciliation before registration. Keep admission closed during unconfirmed cleanup.
  - Register data-bearing handlers as non-observable and keep diagnostics sanitized. Staged tests see the correct namespace and metadata, and readiness stays closed until all handlers are present.
  - _Boundary: Adapter startup and lifecycle integration_
  - _Depends: 2.1, 2.4, 2.5, 2.6_
  - _Requirements: 1.1, 1.3, 1.4, 2.1, 2.3, 2.4, 2.5, 2.6, 5.5, 6.3, 6.4, 6.5_

- [ ] 4.2 Route `exec` through the session and helper
  - Normalize command and environment forms, enforce budgets, and distinguish workload completion from transport failure.
  - Handler tests return split bounded output and actual exit status, and return a timeout result only after whole-session reclamation is confirmed.
  - _Boundary: Adapter execution integration_
  - _Depends: 2.6, 3.1_
  - _Requirements: 3.1, 3.3, 3.5, 5.4, 6.2_

- [ ] 4.3 Route the workspace operations and channel I/O
  - Map all workspace requests and errors through the session and helper. Connect read snapshots and complete writes to the byte channels.
  - Handler tests show every file response shape, safe path rejection, inline and channel reads, and text, base64, and channel writes.
  - _Boundary: Adapter workspace integration_
  - _Depends: 3.2, 3.3, 3.4, 3.5, 3.6_
  - _Requirements: 1.2, 4.1, 4.2, 4.3, 4.4_

- [ ] 4.4 Compose `run` and enable full adapter readiness
  - Use the same session, staging, and exec services for one-shot runs. Return a handle only when retention succeeds.
  - Handler tests show staged files and code are available to the interpreter and that success, failure, and timeout follow the retention and cleanup rules.
  - The worker declares readiness after preflight and registration of all public operations, with no fallback backend.
  - _Boundary: Adapter one-shot and readiness integration_
  - _Requirements: 1.1, 1.2, 1.4, 3.2, 3.3, 3.4, 3.5, 6.2_

- [ ] 5. Verify real runtime behavior and private setup
- [ ] 5.1 Exercise every public RPC through the stock router
  - Use the disposable fixture with the built package and real Podman. Test discovery, both execution flows, session management, every file operation, and binary channel round-trip and abort.
  - The check verifies contract shapes and representative denied, missing-image, and unavailable-adapter errors from the public namespace.
  - _Boundary: Disposable public-contract scenarios_
  - _Depends: 1.3, 4.4_
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 2.2, 3.2, 4.1, 4.2, 4.3, 7.2_

- [ ] 5.2 Verify isolation and budgets with harmless probes
  - Check effective privilege and cgroup controls, host mount and socket denial, denied egress, workspace separation, and rejection of inherited or unsafe runtime settings.
  - Probes verify finite storage, process, and output limits. Check marker inputs and channel keys are absent from worker logs on success and failure.
  - _Boundary: Disposable isolation scenarios_
  - _Requirements: 4.4, 5.1, 5.2, 5.3, 5.4, 5.5, 6.5, 7.2_

- [ ] 5.3 Verify cleanup, restart, and crash bounds
  - Exercise stop, idle expiry, timeout with a descendant, unconfirmed cleanup, and restart with an unrelated-container sentinel.
  - The fixture observes removal and descendant termination. With the worker stopped, the conmon lifetime still ends the workload. The restart leaves the sentinel untouched.
  - _Boundary: Disposable recovery scenarios_
  - _Requirements: 2.6, 3.4, 3.5, 6.1, 6.2, 6.3, 6.4, 7.2_

- [ ] 5.4 Verify the packaged private smoke path
  - Provide a runnable smoke client and the accompanying operator setup, preload, and teardown guide.
  - Build both area packages, run the Linux check, and exercise the documented private smoke and teardown path without modifying the deployed engine.
  - _Boundary: Package and private smoke verification_
  - _Requirements: 7.1, 7.2, 7.3_

## Implementation Notes

- Kernel 6.18 no longer exposes `PR_SET_DUMPABLE=0` through `/proc/<pid>` ownership (verified on the `aarch64-linux` builder: uid stayed 1000). Check dumpability with a `PR_GET_DUMPABLE` read-back instead of the `/proc` ownership proxy.
- `podman load` of the reference image and a real container start of the keeper are not proven by task 1.2's offline check; that round-trip belongs to the disposable fixture (task 1.3). The offline check proves the documented digest equals the archive configuration digest, the fixed entry point/identity, and that the keeper bytes from the image layer serve a framed probe under `env -i`.
- The package source is `lib.fileset.toSource` over `Cargo.toml`, `Cargo.lock`, `src`, and `tests`: `lib.cleanSource` shipped the local `target/` directory (822 MB) to the `aarch64-linux` builder on every build. Keep the fileset in step when adding package inputs.
- Real-runtime verification is unavailable in the current environment and must be run where it exists: the configured `aarch64-linux` builder exposes neither the `kvm` system feature nor a scheduler feature set that accepts `nixos-test`, so a NixOS VM fixture cannot be built or run there (`vm-test-run-*.drv` fails with `required (system, features): (aarch64-linux, [nixos-test])`); the host itself is `aarch64-darwin` with no `podman`. Tasks 1.3, 2.4, 3.6, 4.1, and 5.1–5.4 depend on that fixture and stay unverified until a Linux host with working rootless Podman and, for the disposable fixture, `nixos-test` (KVM or emulated) is available. Do not substitute a mock for those gates.
- iii 0.26.0 engine facts confirmed from the pinned source, relevant to every later task: a non-empty `workers:` in `config.yaml` is rejected (`[UNSUPPORTED_CONFIG_WORKERS]`) and the mandatory workers (including `iii-worker-manager`) are injected, so engine worker settings are runtime configuration; the sandbox binding is `sandbox.adapter` plus optional `sandbox.namespace` (defaults `default`, and the adapter name must match `[a-z0-9-]+` and must not be `sandbox`); the worker manager binds `0.0.0.0:49134` by default with no config-file knob, so the fixture gives the engine its own network namespace (`PrivateNetwork`) instead of a loopback bind; `iii call <FUNCTION_PATH> --engine ws://host:port --json '<payload>' --timeout-ms <n>` is the real CLI surface (with `-h/--help` repurposed as a metadata query and `-n/--namespace` for non-default namespaces).
- Sandbox handles are minted as `sbx-<counter:016x>`, not UUIDs (design `System Flows` says "opaque UUID"): a UUID crate would be a new dependency for an id the contract only requires to be opaque, `list` discloses every handle, and the Boundary Context already says handles are not credentials.
- Retirement quota accounting: a draining operation keeps its stream permit until its guard releases it, because refunding the permit when the handle retires lets a retiring session over-admit against the four-permit budget during the Requirement 3.5 timeout window. `Sessions::expire` skips quarantined records, so the adapter's tick must call both `expire` and `retire`/`reconcile` for a quarantined handle to reach `Reclaimed`; the bounded cleanup backoff belongs to task 4.1's tick.
- The helper's exec env is the image/container baseline (its inherited environment, per `image.nix`) overlaid by the request env; it must never be cleared or assigned to the helper process, and the request env already carries the session env composed by the adapter. Task 4.2 must map an exec *setup* failure (missing binary, `EACCES`, bad workdir), which currently surfaces as a helper `io::Error` and therefore as `S300` plus session retirement, to a contract-visible error instead of destroying the session. Tasks 3.3-3.5 must replace the keeper's payload-free `Unsupported` arm for `FileRequest::Write`/`Read`, because answering before consuming the declared bytes desynchronizes the frame stream the same way an empty `argv` did.
- The `RESOLVE_NO_XDEV` mount-crossing rejection in `src/helper/workspace.rs` is source-verified only: creating a real nested mount inside the workspace needs `CAP_SYS_ADMIN`, so the workspace test proves the sibling case (a symlinked directory onto another mount is refused) and the nested-mount assertion stays with task 5.2's workspace-separation probe.
- Recursive `chmod` must walk a directory before applying its mode: applying the mode first removes the owner search bit for any mode without `x`, and the descent then fails `EACCES` with a half-applied tree. `remove_tree` and `update` both use post-order for this reason.
- Exception granted (maintainer, this session): task 3.4 changed about 1,475 lines against the 1000-line hard stop in `.kiro/settings/rules/implementation-diff-limits.md`. The floor is structural, not stylistic: the confined descriptor walker, bounded regex/glob matching and atomic temp-entry publish are ~450 code lines, and the twelve required scenarios ~590. Reviewed as one task; no required coverage was dropped.
- The `aarch64-linux` builder runs the package's `checkPhase` as root (verified: `geteuid() == 0`), so permission-bit denials cannot be asserted there. Task 3.3's permission-denial case skips itself under root and therefore proves nothing on that builder; task 3.4's per-file failure case uses the 4 MiB size cap instead, which root cannot bypass. Real permission denial needs the unprivileged disposable account in task 5.2, and tasks 3.3/3.5 must not treat a root-only pass as evidence for Requirement 4.4.
- `src/helper/{workspace,mutate,search}.rs` and their test files are `cfg(target_os = "linux")`, so `cargo test` on the darwin host compiles none of them: a darwin run proves only that the non-Linux stub builds. Every functional check for those modules must go through the `aarch64-linux` package build, and warnings there are invisible to a `grep '^warning'` on the sanitized output (ANSI colour codes prefix the line) -- strip escapes before counting.
- The helper's `FileResponse::Read.mtime_ms` is milliseconds (matching `Entry.mtime_ms`), while the pinned contract's `ReadResponse.mtime` is Unix seconds: task 4.3 divides by 1000 when it maps the reply. The value must come from the same descriptor `fstat` that supplies the size and mode, never a second path lookup.
