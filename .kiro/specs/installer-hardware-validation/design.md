# Technical Design

## Overview

`validate-hardware` is an operator-invoked Rust binary in the live installer.
It uses the running machine's UEFI policy and the selected physical disk,
not the staged image or the installer's own boot partition. A failed check
or incomplete evidence means do not reboot into the target.

## Boundary Commitments

- **This spec owns:** Installer packaging, read-only disk and firmware
  inspection, verification of the three built EFI executables and the two
  first-boot credentials, and the pre-boot result.
- **Out of boundary:** Flashing, signing and enrollment, boot order, TPM
  readiness and enrollment, host activation, and full-disk or update
  artifact validation. The check does not prove the image has never booted
  or guarantee a successful first boot.
- **Allowed dependencies:** Existing sysupdate layout, image builder and
  first-boot services; kernel block and efivarfs views; pinned Nix packages
  for standard signature, credential, age and LUKS verification.
- **Revalidation triggers:** Host GPT types or labels, boot paths or entry
  selection, UEFI or verifier formats, signing policy, credential format or
  paths, and the way each host selects its SOPS recipient.

## Architecture

One CLI, no service or report file. Firmware inventory is independent of
target probing. Signature validation also needs the live databases and
target ESP; both credential checks use the target ESP, and the LUKS check
additionally needs the target's state partition. Failed prerequisites mark
dependent checks unverified without suppressing independent checks.

The common installer profile selects the package for `installer` and
`installer-aarch64`. The first supported target is the x86-64
Hephaestus/Talos layout. A non-x86-64 installer can show help but returns
unsupported for this target; no ARM Secure Boot or disk layout is implied.
Keep installer build and flash entry points unchanged.

### Technology Stack

| Layer | Choice |
| --- | --- |
| CLI | Rust, Cargo lockfile, Nix `buildRustPackage` |
| Storage and firmware | util-linux, kernel sysfs/efivarfs, read-only VFAT |
| Signatures | `sbsigntool`, X.509/CMS parsing, PE Authenticode digest tool |
| Bootstrap | Pinned `systemd-creds`, `age-keygen` and `cryptsetup` |

## File Structure Plan

Under `configurations/installer/validate-hardware/`:

- `Cargo.toml`, `Cargo.lock`: Binary and pinned Rust dependencies.
- `package.nix`: Build, tests and absolute runtime tool paths.
- `src/main.rs`: CLI and result orchestration.
- `src/target.rs`: Target partition selection and ESP isolation.
- `src/secure_boot.rs`: Firmware inventory, policy and EFI checks.
- `src/bootstrap.rs`: Secret-safe credential checks.
- `tests/`: Secret-independent CLI and probe regression cases.

Under `configurations/installer/`:

- `default.nix`: Select the package in the shared installer profile.
- `README.md`: Flash → validate → reboot runbook and release smoke procedure.

Use the existing installer selector and closure path. If the Dendritic
migration lands first, add the installer contribution through the
established feature module and explicit selector; do not widen the import
boundary or rewrite an area flake to ship the CLI.

## Components and Interfaces

### CLI and result

```text
sudo validate-hardware --device /dev/disk/by-id/<whole-disk> \
  --db-cert /run/<trusted-public-db.pem> \
  --age-recipient <trusted-host-public-age-recipient>
```

Root is required for live inspection. The operator supplies one public
X.509 certificate and one public age recipient from a trusted source other
than the target disk. The recipient is the target host's recipient in
`.sops.yaml`. Do not infer the target host from its UKI filename, image
metadata, or the installer's hostname.

Use exit code `0` for PASS, `1` for failed or inconclusive validation and
`2` for invalid invocation. Print the resolved disk and partition IDs,
firmware state, public entry identifiers, per-check PASS/FAIL/UNVERIFIED
with remediation hints, and a final result. No network operations and no
raw helper diagnostics in reports about credentials.

### Target disk

Resolve and hold the specified whole block device by kernel identity.
Use the kernel parent/child relation to find a unique GPT EFI System
Partition named `ESP` and a unique GPT Linux variable data partition named
`state`. Use the selected disk's direct child devices; do not use global
`/dev/disk/by-partlabel` links or the live `/boot` mount. Cross-check block
identities before opening or mounting children. Reject active mounts,
swap or holders on the target, its children, or mapped descendants;
reject the disk underlying the running installer and fail closed if
device identity cannot be established.

Mount only the target ESP, read-only with `nosuid,nodev,noexec` and private
mount propagation, in an isolated mount namespace. Clean up the temporary
mountpoint on exit and errors. Read the state device only for the
passphrase test. Run after flash completion and partition-table refresh;
if the target changes or vanishes, report unverified rather than
reselecting a device.

### Secure Boot

Read live UEFI `SecureBoot`, `SetupMode`, and optional `AuditMode` from
efivarfs. Read `PK`, `KEK`, `db` and `dbx` under their respective UEFI
variable namespaces. Validate efivarfs attributes-header/payload framing
and EFI signature-list lengths. Require Secure Boot on, Setup Mode off,
Audit Mode not active, a populated PK and an enrolled expected db
certificate. Identify X.509 entries by SHA-256 of DER (subject and
signature-owner GUID as context); identify digest entries by algorithm,
digest and owner. Display absent variables as absent, not unreadable or
empty. An absent KEK is reported, not an EFI image trust anchor test.
Treat a confirmed absent dbx on readable efivarfs as no enrolled
revocations; errors and malformed data are never absence.

Check these paths on the target ESP:

- `/EFI/BOOT/BOOTX64.EFI` and `/EFI/systemd/systemd-bootx64.efi`.
- The unique initial Type #2 `/EFI/Linux/nixos_<version>+3-0.efi` selected by
  the builder's `/loader/loader.conf` default `nixos*`.

Reject missing paths, an incompatible default, or competing boot entries
that make the expected first-boot UKI ambiguous; do not choose by newest
filename. Verify EFI machine type and the PE/COFF Authenticode signature
on each artifact with `sbverify --cert` against the independently
supplied cert, matched by exact DER fingerprint to live db. The current
builder emits one direct signature; use standard CMS/X.509 parsing to
require one signer and a single embedded certificate, and confirm that
certificate is the expected signer. Fail closed on other signature layouts.
An image hash in db, a PK/KEK entry, an embedded cert alone, or another
trusted signer cannot satisfy this check.

Check live dbx for the artifact's Authenticode image digest and
applicable signer certificate revocations, with revocation overriding
signature success. Use established tools for the PE Authenticode digest
(e.g. pinned `pesign`, not a whole-file checksum) and X.509 parsing.
For the initial direct-signer format, support SHA-256 image digests, full
X.509 entries, and UEFI X.509 SHA-256 entries (hash of the DER
TBSCertificate). A nonmatching certificate hash does not revoke; a
matching one with an all-zero revocation time rejects the image. A match
with a nonzero revocation time is UNVERIFIED: the validator does not
establish an authenticated signing timestamp. Other revocation types
that cannot be evaluated are UNVERIFIED. Document these limits and check
the actual hardware's dbx before deployment. Do not attempt to reproduce
every firmware boot-selection rule.

### Bootstrap credentials

Check ESP-root `sops-nix.cred` (credential name `sops-nix`) and
`luks-recovery.cred` (name `luks-recovery`). Require a bounded regular file
and the pinned systemd null-key credential format. Validate the outer
format identifier before invoking `systemd-creds decrypt --allow-null
--name=<name>`: allowing null decryption alone does not assert that the
credential uses the null key. Do not treat the null envelope as
confidentiality or proof of provenance.

- **Age:** Validate one native age identity using the age tooling and
  compare its derived public recipient to the trusted input. Reject
  malformed, empty, multiple, and wrong-host identities. Do not decrypt
  or read the host SOPS store.
- **LUKS:** Pass the nonempty decoded bytes unchanged to
  `cryptsetup open --type luks2 --test-passphrase --key-file=-` against
  this disk's `state` partition. Disable keyring and external tokens;
  use no fallback interactive or TPM authentication and create no mapping.

Keep decoded bytes in bounded process memory or anonymous pipes only.
Do not pass them via arguments, environment, persistent scratch files or
helper logs. Consume both decoder output and exit status; a failing
producer cannot be masked by a successful downstream helper. Suppress
helper diagnostics that could include secret data; disable core dumps
for the validator and child helpers, and promptly discard secret buffers.
Do not modify or remove credentials; first-boot services retain ownership.

## Requirements Traceability

| Requirement | Design |
| --- | --- |
| 1 | Installer profile, explicit whole-disk selection, read-only inspection |
| 2 | Live Secure Boot state and enrollment inventory |
| 3 | Target ESP artifact selection, direct signer and dbx verification |
| 4 | Named null-key envelope and payload checks on the same disk |
| 5 | Per-check outcomes, fail-closed exit and secret-safe execution |

## Error Handling

Distinguish a known mismatch from incomplete evidence. Report the failing
disk/firmware/artifact/credential check, one bounded reason and the next
operator action: choose the correct disk, check firmware setup, confirm the
public signer/recipient, or rebuild and reflash with current provisioning.
Do not indicate readiness if target isolation or cleanup fails.

## Testing Strategy

- **CLI and parser:** Assert exit codes, public inventory, absent vs.
  unreadable firmware variables, malformed lists and expected-certificate
  mismatch. Verify that the live ESP and a decoy disk with identical labels
  cannot satisfy checks for the selected disk.
- **Signed boot fixtures:** Use disposable signing material and real
  verification tools. Cover valid boot chain, missing or competing entry,
  unsigned/tampered PE, wrong enrolled signer, allowlisted digest without a
  signature, signer and Authenticode digest revocation, and unsupported dbx.
- **Bootstrap fixtures:** Use synthetic age identities, null-key blobs and
  disposable LUKS2 state. Cover missing/empty/wrong-name/wrong-mode/corrupt
  envelopes, wrong age recipient and wrong LUKS passphrase. Check that no
  fixture secret appears in stdout or stderr and disk bytes, mounts and
  mappings have not changed.
- **Installer integration:** Evaluate package selection for both
  `nixosConfigurations.installer` and `installer-aarch64` and smoke the built
  package on both architectures. In an x86-64 UEFI/OVMF installer smoke,
  use a separate disposable target and provisioned test firmware db; run
  one passing and one failing case without booting the target. Record
  physical-host Secure Boot/dbx validation separately before deployment.

## Operator Provisioning

The CLI generates or injects nothing. The image operator supplies existing
1Password references to `build-image` on the controlling machine:

```sh
nix run ./flakes/builders#build-image -- <hephaestus-or-talos> \
  --op-ref '<LUKS-recovery-field-ref>' \
  --sops-age-ref '<target-age-field-ref>' \
  --pki-ref '<target-Secure-Boot-PKI-item-ref>' \
  --output "$PWD/target.img.zst"
```

- **Signing key and public db cert:** The image operator signs from the host
  PKI item with `--pki-ref`. The firmware operator enrolls the matching public
  cert using the machine's existing procedure. The validator receives only
  the trusted public cert and verifies firmware enrollment and signatures.
- **sops-nix age identity:** The image operator points `--sops-age-ref` at
  the existing target 1Password item. The validator checks it against the
  public recipient from the target host's `.sops.yaml` in a trusted checkout.
- **LUKS recovery password:** The image operator points `--op-ref` at the
  existing recovery field. The builder uses it in both state and the ESP
  envelope; the validator verifies the envelope unlocks that state header.

Use the CLI command above on the intended machine after flashing. On
PASS, remove the installer media and boot the target through the machine's
usual firmware selection. On FAIL or UNVERIFIED, do not reboot into it
until the cause is addressed and validation passes.
