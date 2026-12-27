# Implementation Plan

- [ ] 1. Establish the release package and local fixtures
- [x] 1.1 Package the sender and receiver with reproducible test prerequisites
  - Add the Builders package and explicit Linux receiver and macOS/Linux sender build targets without changing the image builder.
  - Establish the shared CLI entry points and pin dependencies used by later parallel tasks. Set up the local VM fixture with pinned tools, synthetic versioned sources, and a disposable ext4 volume.
  - The package builds on the intended platforms and the guest can run pinned rsync and the sysupdate discovery command without production credentials or a remote builder.
  - _Boundary: Release Package, Runtime Validation_
  - _Requirements: 6.4_
- [x] 1.2 Sign and verify the exact release envelope
  - Build the signed envelope from the actual artifact bytes using the pinned toolchain. Share strict typed parsing between the signing, admission, publisher, and receipt paths.
  - A verified manifest binds the target, version, kinds, names, lengths, and hashes. Tests reject unsigned, wrong-key, wrong-target, duplicate, path, size overflow, and oversized metadata. No private signing key is needed by the verifier.
  - _Boundary: Release Contract_
  - _Requirements: 2.1, 2.2, 2.3_

- [ ] 2. Build tailnet dialing and receiver admission
- [x] 2.1 (P) Make the sender's connection fail closed
  - Validate the configured peer from the running Tailscale client, and connect only through a socket bound to that client's Tailscale interface. Use the same method for upload and receipt.
  - Tests with a missing peer/interface or a competing normal network route report refusal without handing a stream to rsync. Check the macOS and Linux platform bindings, without a direct-dial or TLS fallback.
  - _Boundary: Sender_
  - _Depends: 1.1_
  - _Requirements: 1.1, 1.4_
- [x] 2.2 (P) Enforce signed admission and a storage budget
  - Accept signed size metadata before payload writes. Check the expected bounded mount, peak usage including the trusted copy, and configured headroom with checked arithmetic.
  - Allocate one private inbox per admitted session and hold admission through post-transfer cleanup. Missing capacity, a wrong mount, or a second upload is denied before writing payload in the fixture.
  - _Boundary: Admission and Storage_
  - _Depends: 1.1, 1.2_
  - _Requirements: 2.1, 2.2, 3.1, 3.2, 3.3, 5.3_

- [ ] 3. Publish complete verified releases
- [x] 3.1 Integrate admission with separate verification of the complete inbox
  - Receive only server-successful sessions over the restricted local handoff. Independently validate the envelope and copy exactly the expected regular files into publisher-owned storage before checking their bytes.
  - Reject incomplete, unexpected, non-regular, or changed files without writing any candidate name. Clear failed, abandoned, or consumed unverified inboxes without touching accepted releases.
  - _Boundary: Publisher and Receipts, Admission and Storage_
  - _Depends: 1.2, 2.2_
  - _Requirements: 3.3, 3.4, 4.1, 4.2, 5.3_
- [x] 3.2 Recover publication and make acceptance durable
  - Journal trusted copies, enforce the running/accepted version floor, publish without replacing names and put the UKI last, then write the immutable receipt.
  - A replay of the exact envelope returns the earlier receipt; a conflicting or stale version cannot publish. Restart checks cover interruption before the commit marker and between the marker and receipt. Conflicts fail closed, without touching accepted files.
  - _Boundary: Publisher and Receipts_
  - _Requirements: 4.2, 4.3, 4.4, 5.1, 5.3_

- [ ] 4. Integrate the sender, daemon, and opt-in host
- [x] 4.1 Confirm acceptance in the publishing CLI
  - Drive authenticated rsync over the guarded stream, and fetch the exact receipt on a bounded wait. Include a status-only retry for ambiguous outcomes.
  - A matching receipt produces success. A zero rsync exit with a missing or different receipt does not. Credentials never appear in normal or error output.
  - _Boundary: Sender, Publisher and Receipts_
  - _Depends: 2.1, 3.2_
  - _Requirements: 1.1, 1.2, 1.4, 5.1, 5.2, 5.3_
- [x] 4.2 Wire the protected mount and services into one feature contribution
  - Bind unprivileged rsyncd to loopback, isolate credential and publisher paths, and expose the dedicated grant-controlled Serve port after prerequisites. Restrict upload/options and receipt access to the correct modules.
  - The guest service accepts neither writes outside its capped filesystem nor remote access without the module credential. Removing the feature's listener leaves other Serve handlers intact.
  - _Boundary: Host Wiring, Admission and Storage, Publisher and Receipts_
  - _Depends: 2.2, 3.2_
  - _Requirements: 1.1, 1.2, 1.3, 2.3, 3.1, 3.2, 3.3, 5.3, 6.5_
- [x] 4.3 Connect the verified source through an explicit Hephaestus selection
  - Change only the opted-in update sources and mount prerequisite, leaving SSH, transfer patterns and targets, and update scheduling unchanged. Keep the stock host unselected until a separate enabling change.
  - Eval fixtures show the stock source when unselected, verified-only sources when selected, and removal of the listener/source override without deleting accepted data when disabled. Document the runtime prerequisites, capacity procedure, and offline retention alongside the feature.
  - _Boundary: Host Wiring_
  - _Requirements: 1.3, 6.1, 6.2, 6.3, 6.5_

- [ ] 5. Validate isolation and end-to-end behavior
- [x] 5.1 Prove the ordinary upload and rejection paths in a disposable local VM
  - Confirm the valid triplet is discoverable by the real sysupdate CLI and its read-only receipt matches. Exercise bad credentials, wrong signer, declared oversize, changed payload with rsync exit zero, and actual ENOSPC from a larger-than-declared payload.
  - The VM assertions show only the valid version is eligible and no test changes real boot slots or schedules a reboot.
  - _Boundary: Runtime Validation_
  - _Depends: 4.1, 4.2, 4.3_
  - _Requirements: 1.2, 2.1, 2.2, 3.1, 3.2, 4.1, 4.2, 5.1, 5.2, 6.3, 6.4_
- [x] 5.2 Prove cleanup, concurrency, restart, and rollback safety
  - Exercise a second simultaneous upload, interrupted payload, and both publication crash boundaries. Check that existing accepted files and receipts remain immutable and only complete authenticated sets become eligible.
  - Evaluate the revert to the default source and check that architecture, slot/ESP targets, SSH, and timer settings retain their baseline behavior.
  - _Boundary: Runtime Validation_
  - _Depends: 3.2, 4.3_
  - _Requirements: 3.3, 3.4, 4.2, 4.3, 4.4, 5.3, 6.1, 6.2, 6.4, 6.5_
- [ ] 5.3 Verify the tailnet-only boundary before any host opt-in
  - Use disposable peers in a separately authorized test tailnet. Prove an authorized publisher can push and fetch a receipt, an unauthorized peer and LAN peer cannot reach the service, and a sender with no tailnet path cannot fall back even with an ordinary route.
  - Record the macOS/Linux results and required real-volume, slot, and ESP sizing evidence for the operator. If a test tailnet or capacity measurements are unavailable, leave real-host opt-in blocked rather than treating the local VM as proof. No live enablement or install is part of this task.
  - _Boundary: Runtime Validation_
  - _Depends: 2.1, 4.2, 4.3, 5.1_
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 3.1, 6.2, 6.4_
  - _Blocked: no separately authorized disposable test tailnet/peers and no real-volume, slot, or ESP capacity measurements are available in this environment; real-host opt-in remains disabled/blocked as recorded in `configurations/hephaestus/sysupdate-rsync-validation.md`._

## Implementation Notes

- 2.1 Linux `SO_BINDTODEVICE` branch was statically verified against the pinned socket2 API, but the aarch64-linux package/test build timed out waiting on the shared remote builder from this macOS host; task 5.3 must record the actual Linux runtime/binding evidence before host opt-in.
- 2.2 Linux `statfs`/ext filesystem mapping and mount-point device walking were not compiled or runtime-tested on this macOS host; mount-point discovery fails closed on same-device bind mounts, and ext2/ext3/ext4 report as `ext4`. Tasks 5.1/5.3 must verify this on Linux.
- 2.2 `AdmissionGuard` holds the exclusive flock and cleans the inbox on `Drop`; a one-shot rsync `pre-xfer exec` process would drop it before payload writes. Task 3.1/4.2 must keep the admission session/lock alive in a process that outlives the transfer (or explicitly hand off the held lock) rather than returning a guard from a short-lived hook.
- 3.1 Publisher shared-group contract for task 4.2: staging root exact mode 0750 owned by the publisher with group=inbox_gid; expected_owner group must equal inbox_gid; inbox 0770 with publisher owner and shared group via fchown/fchmod; pending 0700 with publisher euid/egid; handoff socket 0660 with group=socket_gid and a traversable parent; allowed_client_uids must include the rsync daemon/hook uid with getpeereid (macOS) / SO_PEERCRED (Linux) peer validation; publisher must be able to chown to the shared group; `.publisher.lock` is the singleton lock (flock). Linux SO_PEERCRED and renameat2 branches are statically checked but untested on macOS.
- 3.1 `PublisherClient::finish` waits using the bounded finish response timeout (default `DEFAULT_FINISH_RESPONSE_TIMEOUT`, 30 minutes; max 1 hour) separate from the 5-second request/write timeout; task 4.1 may configure with `with_finish_response_timeout` if needed.
- 3.1 startup cleanup removes abandoned uncommitted `.incoming-*` pending staging directories while never touching `pending/<digest>` or ready/accepted data; task 3.2 recovery must preserve this distinction.
- 3.1/4.2 session timeout must be configured comfortably above the maximum transfer duration: `serve_one` reaps expired active sessions after reading a request and before dispatching finish. When the handoff socket lives outside the staging root, only its direct parent is checked for symlinks; 4.2 must provision a non-symlinked socket parent directory.
- 3.2 task 4.1/4.2 contract: `PublisherConfig` requires `ready_dir`, `accepted_dir`, `running_version`, and `systemd_analyze` (pinned `systemd-analyze` path); `ready_dir`/`accepted_dir` are 0750 publisher-owned with shared group (`inbox_gid`), accepted receipts are 0440 group-readable; finish responses now carry `version` and `receipt_path`; exact replay returns the earlier receipt without replacing files. Task 4.2 must provision these directories and the comparator path, and task 4.1 must consume the extended response and fetch/compare `accepted/<version>.der`.
- 3.2 Linux runtime gaps for 5.1/5.3: real `systemd-analyze compare-versions <candidate> gt <floor>` (currently requires exit 0/1 with empty stdout/stderr; verify OP-mode output), `SO_PEERCRED`, `renameat2(RENAME_NOREPLACE)`, and `statfs`/mount checks were not executed on macOS; tests use a fake comparator. Recovery of a committed pending record intentionally does not re-run the running-version floor (commit marker is durable authorization); task 5.2 should verify crash-plus-newer-accepted/restart behavior. UKI-last ordering currently follows `ArtifactKind::ALL`; task 5.2 should assert link order explicitly.
- 3.2 `src/admission.rs` `ExclusiveFlock` now explicitly calls `flock(LOCK_UN)` on drop (with `O_CLOEXEC`) to release locks even while forked children hold inherited duplicate descriptors; regression test uses `dup(2)`.
- 4.1 CLI contract for 4.2/4.3: `publish` requires target/version/root/verity/uki, signer `--cert`/`--key`, `--pinned-cert`, `--envelope-out`, peer/tailscale/port, `--rsync-user`, `--password-file`, optional `--rsync`/`--tailscale`/`--connect-program`/`--wait-seconds` (1-3600, default 1800); it signs once, persists exact envelope (create_new/no overwrite) before upload, uploads fixed `images/` module with `--early-input`, and confirms only exact `accepted/<version>.der` bytes via receipt-purpose guarded rsync. `status` takes `--target`, `--version`, `--envelope`, `--pinned-cert` plus same peer/auth/tool/wait flags; it verifies the existing envelope, never uploads/re-signs, and fetches/compares only the receipt. Success prints `accepted version=<version> receipt_sha256=<digest>`; ambiguous/missing/different receipts print `unconfirmed: stage=receipt version=...` nonzero and preserve envelope for status retry. 4.2/4.3 must wire pinned rsync/tailscale tool paths (package currently wraps only openssl; defaults resolve via PATH), `images` --early-input handling, `accepted` read-only module, and SOPS credential file.
- 4.1 notes for 4.2/5.1: receipt fetch currently checks `--wait-seconds` between rsync attempts but invokes rsync without `--timeout`/`--contimeout`, so a stalled daemon/Serve stream can exceed the bounded wait; add per-attempt timeout or kill-on-deadline when wiring. Consider clearing `RSYNC_ICONV` and surfacing a sanitized connect-helper refusal reason (currently rsync stdout/stderr are suppressed to prevent credential leakage).
- 4.2 feature implementation contract for 4.3/5.x: `flake/features/sysupdate-rsync-ingress.nix` is a typed NixOS module (`sysupdateRsyncIngress.*`, default `enable=false`) with users/groups (`sysupdate-publisher` uid 921, `sysupdate-rsync` uid 922, shared group gid 920), SOPS secrets `sysupdate-rsync-release-pinned-cert` (owner publisher, 0400) and `sysupdate-rsync-credential` (owner upload, 0400; rsyncd strict modes), root dirs unit `sysupdate-rsync-ingress-dirs`, publisher service `sysupdate-rsync-ingress-publisher`, loopback rsync service `rsync` with `images` write-only and `accepted` read-only modules, and serve oneshot `sysupdate-rsync-ingress-serve` (`tailscale serve --bg --yes --tcp=873 tcp://localhost:18730`; `ExecStop` removes only that port). Task 4.3 must import/enable it for Hephaestus, set `servePrerequisiteServices = [ "builder-tailscale-auth.service" ]` (Hephaestus uses that custom enrollment unit), wire quota-limited staging at `stagingRoot` (`StateDirectoryQuota` manages the project quota; `quotaMountPoint` defaults to `/var` and gains `prjquota` when `volumeDevice=null`, while a dedicated ext4/XFS mount can be declared via `volumeDevice`; the publisher accepts a project-quota directory or dedicated-mount filesystem fallback), add the two SOPS keys and README, and override only the three sysupdate `Source.Path` values with a mount guard.
- 4.2 runtime gaps for 5.1/5.3: real rsyncd strict-modes auth with 0400 credential, loopback rsyncd hooks (`early exec`, `pre-xfer exec`, `post-xfer exec`) against actual rsync 3.5.2 + `--early-input`, systemd `ReadWritePaths`/`InaccessiblePaths` namespace behavior, SOPS materialization modes, Tailscale Serve start/stop and grant/LAN isolation, and real ext4/XFS `SystemVolumeProbe` project-quota startup were not executed on macOS. Publisher service is `Type=simple` so `rsync`/Serve may briefly start before the publisher volume probe/socket bind; runtime tests should cover boot ordering. The dirs unit creates/reuses `stagingRoot` after refusing symlinks/non-directories; the publisher still requires an effective project quota or a dedicated mount before serving.
- 4.3 host wiring/check: `configurations/hephaestus/default.nix` imports the feature unselected (`enable=false`), sets `servePrerequisiteServices=["builder-tailscale-auth.service"]`, and conditionally overrides only the three `systemd.sysupdate.transfers.*.Source.Path` values to `${stagingRoot}/ready` with `RequiresMountsFor` on `systemd-sysupdate-update` and `systemd-sysupdated`. `checks/integration/sysupdate-rsync-ingress.nix` (`sysupdate-rsync-ingress-host-wiring`) evaluates stock/selected/quota-selected/disabled configs; `.github/ci-root-checks.json` registers it as an aarch64-darwin root selector (65 root/59 Darwin/6 Linux pinned in Rust/Python tests; Python `tests/ci-workflow/ci.test.py` remains unrunnable at HEAD because `scripts/ci-plan.py` is absent). Real Linux quota/mount/grant/boot/capacity validation remains task 5.3 before opt-in, as documented in `configurations/hephaestus/README.md`.
- 5.1 VM validation executed in the running KVM-less Lima VM `sysupdate-rsync-verify` with QEMU TCG (`disableKvm=true` parameter; default CI retains `requiredFeatures.kvm=true`). The VM test covers valid 1.1.0 triplet/receipt/read-only `systemd-sysupdate` discovery plus bad credentials, untrusted signer, declared oversize, same-length changed payload with rsync exit 0, and real ENOSPC on a 64 MiB ext4 volume. Optional P2 hardening left for 5.2/test updates: assert all three transfer patterns and add a bad-credential receipt fetch check.
- 5.2 VM validation executed in the same Lima VM (QEMU TCG, `disableKvm=true`), final passing run 239.66s output `/nix/store/zzwpfix1nbb7vkfrpn577ma1a7z8mdww-vm-test-run-sysupdate-rsync-ingress-vm`. Extends the VM test with simultaneous second-upload denial, mid-payload kill/cleanup/retry, uncommitted pending cleanup, committed crash recovery before UKI and after all ready links but before receipt (UKI-last/immutability), final eligibility listing only complete accepted versions, and accepted files/receipts immutable. Interrupted upload uses systemd-run CPUQuota=1% plus a fast shell watcher that kills after partial bytes (production hook rejects extra rsync options such as `--bwlimit`). Revert/default-source and architecture/slot/ESP/SSH/timer baseline remains covered by the 4.3 `sysupdate-rsync-ingress-host-wiring` eval check; no production changes were needed in 5.2. Optional P2 runtime hardening: stale/equal version and exact accepted-envelope replay against real `systemd-analyze` in VM, stale `receipt.tmp`/`.incoming-*` crash artifact coverage, and moving the lock-held check before kill under faster KVM.


