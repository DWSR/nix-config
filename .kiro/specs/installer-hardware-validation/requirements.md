# Requirements Document

## Introduction

An operator who has just flashed Hephaestus or Talos needs to know whether
the destination hardware, flashed boot chain, and first-boot provisioning
agree before attempting to boot the installed system.

## Boundary Context

- **In scope:** Local, offline, read-only validation of the existing
  x86-64 Hephaestus/Talos image layout from the live installer. The operator
  identifies the target disk and supplies trusted public signer and age
  recipient information independently of the flashed disk.
- **Out of scope:** Flashing, changing firmware or boot entries, signing,
  credential provisioning or deletion, automatic reboot, full-disk
  attestation, and a guarantee that firmware will select a particular
  boot entry or that TPM enrollment will succeed.
- **Adjacent expectations:** The flash is complete; the installer is
  running on the machine that will boot the target.

## Requirements

### Requirement 1: Run against the flashed disk

**Objective:** As an installer operator, I want an explicit pre-boot check
of the disk I flashed, so validation cannot accidentally use the installer
or another disk.

#### Acceptance Criteria: Installer and target

1. When the live installer is running, the validator shall be available
   without a network connection or repository checkout.
2. When the operator supplies a target whole disk, the validator shall
   identify that disk in its report and inspect only its partitions.
3. If the selected disk is the running installer media, is in active use,
   cannot be resolved unambiguously, or has an unsupported layout, then
   the validator shall report a non-pass result.
4. The validator shall not modify disk bytes, create unlocked mappings,
   persist mounts, write firmware variables, or reboot the machine.

### Requirement 2: Assert live Secure Boot state and inventory

**Objective:** As an installer operator, I want to see current firmware
enforcement and enrollment, so I can diagnose incorrect firmware setup.

#### Acceptance Criteria: Firmware state

1. When run on the destination machine, the validator shall report live
   Secure Boot and Setup Mode values and show Audit Mode when exposed.
2. When the firmware databases are readable, the validator shall identify
   the entries enrolled in PK, KEK, and db by stable public identifiers,
   and report the dbx revocation inventory separately.
3. If Secure Boot is disabled, Setup Mode or Audit Mode is active, PK or db
   is missing, or the current firmware policy cannot be established, then
   the validator shall report a non-pass result.

### Requirement 3: Verify the flashed boot chain

**Objective:** As an installer operator, I want proof that the boot
executables on the flashed disk are signed for this machine, not merely
that they carry signatures.

#### Acceptance Criteria: Image trust

1. When the disk contains the supported image, the validator shall verify
   the actual on-disk fallback loader, vendor loader, and intended first
   boot unified kernel image against the operator-supplied signing
   certificate enrolled in the machine's live db, and identify the
   matching certificate in the report.
2. If a required executable is missing, ambiguous, unsigned, altered,
   signed by a different key, or revoked, then the validator shall report
   a non-pass result.
3. If dbx cannot be evaluated for the required executables, then the
   validator shall report that the boot chain could not be verified.

### Requirement 4: Verify first-boot credentials

**Objective:** As an installer operator, I want both bootstrap credentials
checked before first boot, so unusable or wrong-host credentials do not
pass a file-presence check.

#### Acceptance Criteria: Bootstrap readiness

1. When checking the target's boot partition, the validator shall check
   independently for the correctly named, readable, nonempty null-key
   credentials for the sops-nix age identity and LUKS recovery password.
2. When the age credential is present, the validator shall verify that
   it contains a valid identity matching the expected public recipient.
3. When the LUKS credential is present, the validator shall verify that
   the passphrase is accepted by the selected disk's LUKS2 state
   partition without opening it.
4. If a credential is missing, malformed, sealed with a different key
   type, wrongly named, or unusable, then the validator shall report
   which credential failed without disclosing its contents.

### Requirement 5: Report a safe reboot decision

**Objective:** As an installer operator, I want one unambiguous result and
usable diagnostics, so I know what to fix before rebooting.

#### Acceptance Criteria: Results and secrecy

1. When validation runs, the validator shall report a result and actionable
   reason for each required check that fails or cannot run.
2. The validator shall return success only if all required checks pass;
   a mismatch, unreadable input, unexpected error, or skipped required
   check shall return a nonzero status.
3. The validator shall not expose credential payloads or bytes in output,
   logs, arguments, environment variables, or persistent scratch files.
