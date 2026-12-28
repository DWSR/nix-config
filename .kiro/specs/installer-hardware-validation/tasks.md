# Implementation Plan

- [ ] 1. Establish the validator package and CLI
  - Add the Rust package, locked dependencies and pinned runtime tools without
    changing the installer yet.
  - Define required inputs and check outcomes. A CLI smoke test can run help
    offline and sees exit `2` for invalid arguments.
  - _Boundary: CLI and result_
  - _Requirements: 1, 5_

- [ ] 2. Implement read-only pre-boot checks
- [ ] 2.1 Resolve and isolate the selected target
  - Identify the selected disk and its direct ESP and state partitions,
    excluding live media and active devices.
  - Exercise decoy labels and busy devices against a disposable target. Verify
    the target ESP is mounted read-only and released on error.
  - _Boundary: Target disk_
  - _Depends: 1_
  - _Requirements: 1, 5_
- [ ] 2.2 Read live Secure Boot state and enrollment
  - Check enforcement and inventory the platform key, key-exchange keys, allowed
    signers and revocations.
  - Firmware fixtures distinguish disabled, Setup or Audit Mode, absent,
    unreadable and malformed policy; inventory shows stable public identifiers.
  - _Boundary: Secure Boot_
  - _Depends: 1_
  - _Requirements: 2, 5_
- [ ] 2.3 Verify the target EFI executables and revocations
  - Check both loader paths and the intended first-boot UKI against the supplied
    cert and the live policy.
  - Real signed fixtures pass only for the enrolled expected signer. Missing,
    ambiguous, unsigned, tampered, wrong-signer, hash-only allowed and revoked
    images do not pass; unevaluable revocations remain unverified.
  - _Boundary: Secure Boot_
  - _Depends: 2.1, 2.2_
  - _Requirements: 2, 3, 5_
- [ ] 2.4 Verify the target's first-boot credentials
  - Require both named null-key envelopes and validate the age recipient and
    LUKS2 passphrase using pinned tools without creating a mapping.
  - Synthetic success and failure cases distinguish missing, empty, wrong-mode,
    wrong-name, corrupt and wrong-target inputs without emitting credential
    bytes.
  - _Boundary: Bootstrap credentials_
  - _Depends: 2.1_
  - _Requirements: 1, 4, 5_

- [ ] 3. Integrate and test the validator in the installer
- [ ] 3.1 Wire the checks to the CLI and ship the package
  - Connect the target, firmware, boot and bootstrap checks. Tests show that a
    skipped or inconclusive required check cannot produce success and does not
    suppress independent checks.
  - Include the package in both installer configurations and verify the selected
    closures. Unrelated hosts and existing build/flash selectors are unchanged.
  - _Boundary: CLI and result, installer packaging_
  - _Depends: 2.1, 2.2, 2.3, 2.4_
  - _Requirements: 1, 2, 3, 4, 5_
- [ ] 3.2 Run installer smoke checks and document the operator procedure
  - Exercise the built command on both installer architectures. Run passing and
    failing checks in an x86-64 UEFI VM using synthetic credentials and a
    separate disposable flashed disk; verify unchanged disk bytes and no
    leftover mappings or mounts.
  - Document the supported layout, trust inputs, revocation limits, what to do
    on non-pass, and the physical-host release verification. Point to Design →
    Operator Provisioning; no production secret is needed to complete this task.
  - _Boundary: Installer integration_
  - _Depends: 3.1_
  - _Requirements: 1, 2, 3, 4, 5_
