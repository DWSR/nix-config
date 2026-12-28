# Brief: Installer hardware validation

## Problem and current state

Operators build signed disk images for Hephaestus and Talos, boot a separate
live installer on the destination machine, and flash the target disk. A
successful flash confirms the write workflow, not firmware enforcement,
signature trust, or first-boot provisioning readiness.

## Desired outcome

Before rebooting, the operator runs a local, read-only validator on the
destination machine. It identifies the disk checked, inventories the live
UEFI Secure Boot keys, verifies the flashed boot chain against the expected
enrolled signer, and checks both existing first-boot credentials without
disclosing them. A failed or inconclusive check never signals a pass.

## Approach and scope

- **In:** A Rust CLI included in the live installer and initially validating
  the shared x86-64 Hephaestus/Talos disk layout. Run after flashing has
  completed, on the hardware that will boot the image.
- **Out:** Flashing, sign/re-sign, enrolling or changing keys, rewriting
  boot options, producing or consuming provisioning secrets, automatic
  reboot enforcement, and cryptographically attesting the whole disk.

## Boundary Candidates

- The validator owns a pre-boot decision and diagnostics. The operator owns
  the target selection and expected public trust inputs.
- The image builder and host first-boot services own the existing disk,
  signature, and credential formats. The installer owns CLI availability.

## Upstream / Downstream

Upstream: `build-image`, `flash-image`, UEFI variables, the shared sysupdate
disk layout, and the two first-boot credential consumers. Downstream: the
operator's decision to remove the installer media and boot the target.

## Existing spec touchpoints and constraints

The sysupdate ingress spec owns update-artifact admission, not initial disk
validation. Keep the flake-layout and Dendritic migration boundaries. Stay
offline at runtime and retain the existing one-time credential lifecycle.
