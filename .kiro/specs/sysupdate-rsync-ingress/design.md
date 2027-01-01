# Design: sysupdate-rsync-ingress

## Overview

The release operator signs one Hephaestus update set and pushes it over rsync using the existing Tailscale node-to-node path. The receiving host authenticates before admission, receives into capped private storage, and exposes a release to systemd-sysupdate only after full verification. A receipt confirms publication, not installation.

### Goals

- Avoid SSH and a second transport PKI for this tailnet-only workflow.
- Keep upload access, release signing, and update application separate.
- Make room checks, durable publication, and recovery testable without updating a real host.

### Non-Goals

- Public/Funnel exposure, routed receivers, encryption fallback, a pull repository, or fleet rollout.
- New image formats, signing for Secure Boot, changes to boot targets/timers, or automatic install/reboot.

## Boundary Commitments

### This Spec Owns

The signed release envelope and sender result, tailnet ingress and bounded receiving storage, verification and publication, read-only receipts, and opt-in host wiring.

### Out of Boundary

The builder's artifact construction and Secure Boot key, tailnet account administration, provisioning or general management of shared `/var` capacity, and sysupdate's apply/boot/rollback behavior. The feature may apply a project quota to its staging directory on an already quota-capable encrypted `/var`, or use a separately provisioned dedicated mount; it does not provision or auto-format storage. No live authorization or host activation is part of implementing the spec.

### Allowed Dependencies

Existing pinned rsync (3.5.2 baseline), Tailscale (1.106.3 baseline), systemd-sysupdate (262.2 baseline), NixOS systemd/rsyncd, sops-nix runtime secrets, and OpenSSL CMS. Use repository-standard Rust dependencies for typed data and Unix sockets; keep the area independent of root host configuration.

### Revalidation Triggers

Changes to the signed envelope, target version or filename scheme, pins affecting rsync hooks or Tailscale routing, group or mount ownership, publication/recovery contract, or any sysupdate source/transfer definition require rerunning the affected local and host checks.

## Architecture

```mermaid
flowchart LR
    Release[Image builder output] --> Sender[Release sender]
    Sender --> Tailnet[Tailscale TCP Serve]
    Tailnet --> Daemon[Loopback rsync daemon]
    Daemon --> Stage[Bounded private inbox]
    Daemon --> Publisher[Trusted publisher]
    Stage --> Publisher
    Publisher --> Ready[Verified sources]
    Publisher --> Receipts[Read only receipts]
    Ready --> Sysupdate[Systemd sysupdate]
    Receipts --> Daemon
```

The release package accepts typed endpoint and storage settings without importing any host definition. Root feature fragments compose the package, existing services, mount, credentials, and sysupdate paths. Host selection is explicit. Hephaestus still consumes the same three kinds and target definitions; other hosts do not inherit the feature.

| Layer | Adopted technology | Role |
| --- | --- | --- |
| Delivery | rsync daemon and TCP Serve, without Funnel or TLS termination | One tailnet port forwarded directly to the host's loopback daemon. |
| Sender | Rust, pinned rsync and Tailscale CLI, Unix interface binding | Sign once, push, and confirm acceptance without a normal network fallback. |
| Verification | OpenSSL CMS and SHA-256, Rust hooks and publisher | Authenticate the release envelope and verify exact payload bytes. |
| Isolation | systemd service identities, SOPS, ext4/XFS project-quota staging or a dedicated mount | Hard capacity boundary and separate write permissions. |
| Update discovery | systemd-sysupdate local `regular-file` sources | Existing version intersection and A/B apply semantics. |

## File Structure Plan

| Path | Responsibility |
| --- | --- |
| `flakes/builders/scripts/sysupdate-rsync/` | One packaged Rust CLI. `src/release.rs` owns envelope and naming rules, `src/transport.rs` owns strict sender transport and receipt verification, `src/admission.rs` and `src/publish.rs` own the receive and trusted promotion boundaries. Cargo tests use neutral keys/paths. |
| `flakes/builders/flake.nix` | Add a named Builders package export for its supported sender and receiver systems. Do not rewrite the existing image builder. |
| `flake/features/sysupdate-rsync-ingress.nix` | Root feature contribution with a typed deferred NixOS module for service identities, connections, mount and runtime credential wiring. |
| `flake/outputs.nix` | Place explicit selection at the Hephaestus constructor and exercise the feature in the opt-in fixture. The default host does not select it until a separate enabling change. If Dendritic assembly has landed, use its feature and host-selector entry points instead of adding a parallel mechanism. |
| `checks/integration/sysupdate-rsync-ingress.nix`, `tests/sysupdate-rsync/` | Evaluate host opt-in and non-selection; build the local VM smoke test for the production envelope and service boundaries. Use the root check inventory if a new check is published in CI. |
| `configurations/hephaestus/README.md` | Least-privilege grant, signing/receipt workflow, volume provisioning, capacity checks, retention, and opt-in/disable instructions. |

## Components and Interfaces

### Release Contract

The signer consumes the exact three `.zst` artifacts emitted by the existing builder, not the full disk installer and not untrusted `IMAGE-INFO.txt` digests. The sender and receiver use the same typed `ReleaseManifest` (`target`, `version`, and three typed `Artifact` records, each with `kind`, `basename`, `u64` compressed length, and SHA-256 digest).

The v1 wire text has `format 1`, `target <id>`, `version <v>`, then exactly three `<bytes> <sha256> <basename>` rows in root/verity/UKI order. The names are `nixos_<v>_<data uuid>.root.zst`, `nixos_<v>_<hash uuid>.verity.zst`, and `nixos_<v>.efi.zst`. Reject other formats, extra fields, paths, duplicate kinds, invalid versions/UUIDs, zero lengths, and arithmetic overflow. Produce one opaque CMS-signed DER envelope, at most 5,000 bytes. Only operator-pinned release-signer certificates are eligible to verify it; embedded certificates do not create trust. Hephaestus uses the Secure Boot `db` identity for both UKI signing and release-envelope signing: the workstation keeps `db.key`, and the receiver pins `db.pem`. This intentionally couples release authorization to boot trust; compromise of `db.key` can authorize a release envelope as well as sign a UKI. Keep the upload credential separate. SHA-256 of the exact envelope is the receipt identifier; retry with the same envelope.

### Sender and Host Transport

- Hephaestus's own `tailscaled` owns a dedicated `tailscale serve --tcp` port targeting unprivileged, non-socket-activated rsyncd on `127.0.0.1`. Restrict the port to the publisher principal in tailnet grants. Do not use Funnel, a subnet router, or a wildcard socket. Do not trust rsync's loopback client address as a remote identity. Use a SOPS-supplied rsync credential, distinct from SSH and the signing key, for the `images` (write-only) and `accepted` (read-only) modules.
- The sender chooses a configured peer ID, its pinned tailnet IPv4, and the port; it does not take arbitrary rsync destinations. Confirm the peer and local Tailscale address against the running client's status. Use `RSYNC_CONNECT_PROG` with a fixed argv-safe helper for upload **and** receipt. Open the stream only through a socket bound to the interface carrying that local Tailscale address (`SO_BINDTODEVICE` on Linux, `IP_BOUND_IF` on macOS). If identity, interface binding, or connection fails, fail without a fallback. Neither stock `tailscale nc` nor a route preflight alone enforces this property. Managed macOS and Linux senders must prove this direct path before opt-in.
- Configure the backend and publisher after the managed `/var` and staging mount and runtime secrets are ready, then configure Serve after backend and tailnet enrollment. Stage a declared and provisioned host selection; no implicit enable flag from module import. Reconcile only the owned Serve port; do not reset unrelated handlers. Disablement removes that port and uses the original source.

### Admission and Storage

Use either a systemd-managed hard project quota on a direct-child staging directory under the existing persistent encrypted `/var`, or a separately provisioned dedicated ext4/XFS mount. Project-quota mode requires filesystem project/quota support and the `prjquota` mount option; the feature sets `StateDirectoryQuota` and fails closed unless the effective quota is observable. Never treat unbounded shared-filesystem free space as the staging limit. A dedicated-mount fallback is permitted only when the staging root itself is that mount. Do not auto-format devices. Validate the expected mount/device, capacity, and permissions before exposing the service. `incoming`, private `pending`, `ready`, and `accepted` all live under this bounded staging root. Keep the daemon's writable paths to the inbox and ephemeral hook metadata; only the separate publisher identity can write to pending, ready, and receipts. Do not let either service access signing keys, slots, or the ESP.

The rsync sender passes the envelope with `--early-input`. `early exec` stores it outside the exported tree per transfer; `pre-xfer exec` validates it and requires a fresh flat inbox at the root of `images`. Check available bytes for the rounded sum of declared files, one full trusted copy, and configured headroom and metadata. Existing ready versions already consume blocks. Serialize **admission through post-hook cleanup**, including verification/publication and startup recovery. Refuse directory/link/special-file, delete, in-place, and externally located temp/destination operations. The project quota or dedicated mount also contains damage when a sender's actual write exceeds its declaration. ENOSPC or missing mount/quota is a hard failure, not a retry outside the bounded staging root.

### Publisher and Receipts

The post hook submits only server-successful transfers and cleans up unverified state on all exits. A restricted Unix socket conveys the session and signed envelope; its request cannot choose arbitrary paths. The publisher re-verifies the envelope, checks exact flat regular-file membership and lengths, and hashes bounded copies in its own non-uploadable storage. Do not publish uploader-owned inodes. Use the pinned systemd version comparison (`systemd-analyze compare-versions`) to require each new version to be greater than the running image version and the highest durable accepted version. A known version may only return an existing receipt for the exact envelope, never overwrite a release.

Persist a per-release pending record with the signed envelope and verified copies before publishing any names. Sync the copies and use same-filesystem no-replacement links or renames to the flat `ready` directory; place the UKI last. A genuine simultaneous scan can miss a release, but cannot offer a partial one. Sync the source directory before creating the immutable receipt in `accepted/<version>.der`. On startup, before enabling the listener, clean abandoned unverified inbox state and reconcile publisher-owned pending runs: complete matching verified publishes and recreate a missing receipt; stop on an unexplained conflicting name. Never delete or overwrite an existing accepted release in automated recovery.

`accepted/<version>.der` is served through the authenticated read-only module. The sender returns success only for a matching envelope/receipt, including an exact retry. A missing or mismatching receipt after a bounded wait returns a nonzero `unconfirmed` result with a status-only retry path; a transport exit code alone cannot certify acceptance. Journal the stage, version when known, and actionable failure, never credentials or raw signature inputs.

### Sysupdate Handoff and Rollback

Override the opted-in host's three `Source.Path` settings to the verified `ready` directory and guard the update unit on the expected mount. Leave the old `/var/lib/sysupdate` untouched; no implicit migration of manually staged files. Preserve ProtectVersion, target definitions, installed slots, and the current update timer. The timer can consume a newly published version; the ingress never starts it or calls reboot. Before enabling, measure the built artifacts' expanded sizes and verify slot and ESP capacity separately. This does not put ESP or A/B writes in the ingress path. No automatic source GC: stop/quiesce sysupdate and ingress for operator retirement of complete ready sets, leave receipt/version history intact, and do not touch installed slots. A disabling generation removes only the ingress listener and source overrides, retaining the volume and accepted releases for recovery or future opt-in.

## Requirements Traceability

| Requirement IDs | Design contract |
| --- | --- |
| 1.1, 1.2, 1.3, 1.4 | Direct Serve path, grant and module credential, loopback-only backend, interface-bound sender. |
| 2.1, 2.2, 2.3 | Signed release contract and admission; signer stays outside the receiver. |
| 3.1, 3.2, 3.3, 3.4 | Mount gate, peak-byte admission, bounded ext4, serialization and cleanup. |
| 4.1, 4.2, 4.3, 4.4 | Exact-file verification, publisher-owned copies, UKI-last commit, no-replace version policy, pending recovery. |
| 5.1, 5.2, 5.3 | Durable authenticated receipt, bounded status polling, stage-specific diagnostics. |
| 6.1, 6.2, 6.3, 6.4, 6.5 | Explicit selection, source-only handoff, no apply/reboot, local VM and disablement evaluation. |

## Testing Strategy

- **Unit**: Validate signed-target/name/version binding, canonical shape and length overflow, strict receipt comparison, and version/retry behavior with known keys and digest fixtures.
- **Local VM**: Use pinned rsync and systemd-sysupdate with the real source patterns, synthetic releases, a small true ext4 capacity, and disposable targets. Demonstrate valid listing and a matching receipt; prove bad credentials, untrusted signatures, disallowed names, low-space admission, real ENOSPC, tampering with rsync exit `0`, and interruption never create a candidate. Observe recovery before the UKI link and after the UKI link but before the receipt. Verify concurrent second admission is denied and previously accepted files are unchanged.
- **Transport and Nix**: Exercise missing interface/peer and an available non-tailnet path using disposable fixtures; assert there is no fallback connect. Evaluate the default host, opted-in host, and disabled rollback against baseline SSH and A/B target settings. In a separately authorized test tailnet, prove authorized push/receipt, unauthorized tailnet denial, and LAN denial on the actual supported clients. The VM's local discovery test alone is not proof of Tailscale grants, hardware capacity, or boot.
