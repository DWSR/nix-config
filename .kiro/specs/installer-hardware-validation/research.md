# Research and design decisions

## Summary

- **Feature:** `installer-hardware-validation`
- **Discovery scope:** A read-only extension to the initial physical-host
  install workflow; not an update admission or boot redesign.
- **Baseline:** `2d89b097` in the spec worktree.

## Research Log

### Image and installer contracts

- [Shared host builder](../../../flakes/builders/build-image/src/hephaestus.rs)
  builds Hephaestus and Talos using the same EFI paths and one boot-counted
  UKI. It embeds both bootstrap credentials with systemd's null key.
- [Shared layout](../../../configurations/hardware/sysupdate-layout.nix)
  defines GPT `ESP` and `state`. The two first-boot modules consume named
  credentials and delete their ESP copies after successful provisioning.
- [Flasher](../../../flakes/builders/flash-image/src/main.rs) writes the
  image, rereads partitions, and settles udev; it does not validate boot
  trust on the destination. Some flash runs can reuse prior success, so
  the validator must read the disk, not infer success from the flash log.
- [Installer image inputs](../../../configurations/installer/image-paths.nix)
  already carry the selected installer's toplevel closure. Selecting the
  package in the common profile is enough to get it into the image.
- [SOPS rules](../../../.sops.yaml) have distinct public recipients for
  Hephaestus and Talos. The UKI metadata identifies both images as NixOS;
  the operator should supply the intended recipient independently.

### Verification tools and limits

- [UEFI Secure Boot](https://uefi.org/specs/UEFI/2.11/32_Secure_Boot_and_Driver_Signing.html)
  distinguishes PK/KEK update authority, db image trust and dbx revocation.
  The builder already signs with `sbsign` and checks with `sbverify`.
- [pesign verifier source](https://github.com/rhboot/pesign/blob/main/src/pesigcheck.c)
  allows a db digest alone. A generic UEFI allowlist result is therefore
  not sufficient evidence of a signature by the expected certificate.
  Reuse existing PE digest and signature tools but retain explicit checks
  for the expected signer, live enrollment and revocation. Keep unsupported
  dbx formats visible; check coverage on actual hosts as a release step.
- [systemd credential tooling](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html)
  and [format identifiers](https://github.com/systemd/systemd/blob/main/src/shared/creds-util.h)
  distinguish the null-key format from an option that permits it. Reuse
  the pinned decoder rather than implementing credential decryption.
- [cryptsetup open](https://gitlab.com/cryptsetup/cryptsetup/-/blob/main/man/cryptsetup-open.8.adoc)
  documents passphrase testing without activating a mapping. Validate
  using the actual target header and exact decoded bytes. Use
  `age-keygen -y` for public recipient derivation and avoid SOPS plaintext.

## Architecture Pattern Evaluation

- **Separate CLI in the destination installer:** Uses live firmware and
  actual disk bytes; no new failure mode in the flasher. Requires an
  explicit operator step.
- **Check inside `flash-image`:** Could automate the step, but changes
  detached flash status/retry semantics and needs trusted public inputs
  on the remote side.
- **Check only build artifacts:** Cannot establish live enrollment or
  which bytes and state header are on the target disk.

## Design Decisions

- Adopt the existing UEFI, Authenticode, credential, age and LUKS tooling;
  one CLI orchestrates checks. No independent verification service, new
  on-disk metadata or new provisioning path.
- Use one validation contract for the shared Hephaestus/Talos layout.
  Parameters differ only in explicitly provided target and public inputs.
  Do not add a generic layout engine or derive expected trust from disk.
- Preserve the installer and builders boundaries from
  [structure steering](../../steering/structure.md) and the
  [Dendritic migration](../dendritic-repository-migration/design.md).

## Risks and Mitigations

- Revocation support and pinned helper behavior must be proven with real
  fixtures. Non-evaluable policy never passes.
- Duplicate partition labels and unrelated installer keys can mask bad
  targets. Resolve partitions relative to the selected disk and require
  an independently expected signer in the live db.
- Bootstrap data on a null-key ESP is not confidential. Do not introduce
  further plaintext persistence or use live secrets in tests.
- No disk or firmware validation has been run for this draft; implementation
  must produce VM evidence and obtain physical-host policy evidence before
  deployment.
