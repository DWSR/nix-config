# Brief: sysupdate-rsync-ingress

## Problem

A workstation operator needs to push signed updates to Hephaestus and similar sysupdate-managed hosts without using SSH for artifact delivery or giving a remote sender write access to the live update source.

## Current State

`build-image hephaestus` builds a compressed root image, dm-verity tree, and signed UKI for each version. Hephaestus discovers local files under `/var/lib/sysupdate`; that source type does not authenticate the release. SSH is still needed for the unrelated Nix builder role. An isolated local ARM VM prototype proved the rsync hook, signed manifest, hard staging limit, and publication receipt behavior; it used stunnel and synthetic payloads, not live Tailscale or a bootable Hephaestus release.

## Desired Outcome

One operator command pushes a complete release over the tailnet and confirms that the destination published it. A too-large, untrusted, interrupted, or modified release never becomes eligible for installation, and an upload cannot exhaust the host's shared `/var` free space.

## Approach

Use an explicitly selected Tailscale Serve TCP forward to a loopback-only rsync daemon. WireGuard provides encryption between the two Tailscale endpoints; no separate TLS PKI is needed for this topology. Verify a release manifest before admitting payload bytes, receive to a bounded private volume, and promote only verified files. Read a matching durable receipt to confirm acceptance.

## Scope

- **In**: Release signing and upload workflow, destination admission and publication, explicit opt-in host wiring, local VM verification, and checks for a separately authorized pilot.
- **Out**: Public/LAN ingress, TLS or SSH fallback, pull transports, rollout automation, partition changes, and triggering install or reboot from an upload.

## Boundary Candidates

- Sender and signed release contract; receiver admission and trusted publication; host transport and storage wiring.
- Acceptance ends at sysupdate visibility, not at successful boot or rollback.

## Existing Spec Touchpoints

- Existing A/B sysupdate and builder SSH remain independent. Root wiring follows `dendritic-repository-migration` without requiring or expanding that migration.

## Constraints

Hephaestus is the first opt-in target. Use existing Nix pins and Tailscale membership, independent release-signing and upload credentials, and a locally enforced disk budget. Keep the original prototype and live host untouched while reviewing this spec.
