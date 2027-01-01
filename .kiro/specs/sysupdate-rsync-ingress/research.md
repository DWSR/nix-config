# Research & Design Decisions

## Summary

- **Feature**: `sysupdate-rsync-ingress`
- **Discovery scope**: Security-sensitive extension of Hephaestus's existing local sysupdate source. No new update engine, network overlay, or signing service.
- **Findings**: Tailscale TCP Serve can remove the extra TLS layer for a direct tailnet deployment; an rsync pre-transfer hook needs signed size metadata before the file list; a successful rsync exit is not an acceptance result.

## Research Log

### Repository integration

- [Hephaestus's host module](../../../configurations/hephaestus/default.nix) declares local `regular-file` sources and ordered verity, root, and UKI transfers. [The disk layout](../../../configurations/hardware/sysupdate-layout.nix) has 8 GiB root and 128 MiB verity slots, a 512 MiB ESP, and persistent encrypted `/var` shared with builder scratch. The sampled compressed release was about 1.55 GiB; use measured capacity, not that sample, to size the pilot.
- [The builder](../../../flakes/builders/build-image/src/hephaestus.rs) signs the UKI and produces the compressed triplet. The reported build metadata is not a signed transport manifest. Add release-envelope signing as a separate publishing step, using the same `db` identity as UKI signing; keep the image output contract unchanged.
- [sysupdate.d on the pinned systemd](https://github.com/systemd/systemd/blob/v262.2/man/sysupdate.d.xml) documents that local regular-file sources are not authenticated. [The version discovery code](https://github.com/systemd/systemd/blob/v262.2/src/sysupdate/sysupdate.c) does not offer incomplete sets. Install eligibility can therefore use the existing three patterns and a UKI-last publication, provided the full set is verified before the first link and no published names are replaced.
- [Host assembly](../../../flake/outputs.nix) is still the explicit legacy boundary at the worktree base. The [Dendritic migration](../dendritic-repository-migration/design.md) describes the future root boundary. Keep the feature a typed deferred contribution with explicit selection; do not migrate unrelated hosts or area outputs as part of ingress.

### Rsync and transport contracts

- [rsync daemon documentation](https://github.com/RsyncProject/rsync/blob/v3.5.2/rsyncd.conf.5.md) and the local rsync 3.5.2 probe establish that `--early-input` can pass roughly 5 KiB to `early exec`, `pre-xfer exec` can reject before payload writes, and post-hook rejection cannot un-success an already acknowledged file transfer. Hook permissions follow the daemon's starting identity, not its module UID setting. Use an unprivileged service and an independent publisher; do not stage into a live source or read acceptance from the transfer exit code.
- [Tailscale Serve](https://tailscale.com/kb/1242/tailscale-serve) supports raw TCP to a loopback target. [DERP](https://tailscale.com/kb/1232/derp-servers) relays encrypted WireGuard packets; it does not introduce a plaintext leg. This model requires both endpoints to be Tailscale nodes, not just a subnet router leading to the receiver. A publisher grant on the Serve port and module authentication are separate from the signing key.
- The pinned Tailscale 1.106.3 [nc implementation](https://github.com/tailscale/tailscale/blob/v1.106.3/cmd/tailscale/cli/nc.go) uses [LocalAPI's `DialTCP`](https://github.com/tailscale/tailscale/blob/v1.106.3/client/local/local.go), which can honor `Dial-Self` with a normal OS dial. Do not use stock `tailscale nc`, an unconstrained `rsync` socket, or a preflight route check alone for strict fail-closed behavior. Use a socket bound to the validated Tailscale interface; validate the supported Mac and Linux client behavior before pilot enablement. [`socket2`](https://docs.rs/socket2/latest/socket2/struct.Socket.html) exposes the required Linux device and Darwin interface binding operations.

### Prototype evidence and limits

The previous local ARM Linux VM ran pinned rsync 3.5.2 and systemd-sysupdate 262.2 through stunnel. It published a signed synthetic triplet, retrieved a matching receipt, and denied the wrong TLS identity, untrusted signer, signed oversized release, changed payload, and interrupted stream. A sender that understated its actual bytes hit a 32 MiB ext4 boundary without publishing. This evidence does not cover the production Serve route, Tailscale grants, host credentials, persistence across a crash, GPT/ESP capacity, or boot. The prototype is untracked in the original checkout; this spec and the future tests do not depend on its presence in this worktree.

## Architecture Pattern Evaluation

| Option | Decision |
| --- | --- |
| Raw rsync over direct tailnet TCP Serve | Adopt: use the existing WireGuard trust boundary and keep the backend on loopback. |
| TLS proxy in front of rsync | Not needed for this topology; retain as a separate future design if transport policy or endpoint placement requires it. No downgrade or fallback mode. |
| Native HTTPS sysupdate pull | Simpler when push is not required; does not satisfy this workstation-initiated delivery workflow. |
| Direct rsync into the update source | Rejected: transport authentication cannot authenticate release content and post hooks are too late to make a shared write target safe. |

## Design Decisions

- **Adopt, don't rebuild**: NixOS rsyncd, Tailscale Serve, OpenSSL CMS/SHA-256, and systemd-sysupdate cover transport, signing, and installation. A small Rust program owns the release-specific validation and receipt logic. No separate HTTP API, background queue, or certificate service.
- **Generalize the contract only**: A target ID and the current compressed triplet naming allow later explicit host selections without adding arbitrary artifact kinds, multi-tenant policy, or a fleet scheduler.
- **Keep a real storage boundary**: `statvfs` admission alone races the unrelated builder. One preallocated, dedicated ext4 volume contains the guest-facing inbox and trusted copies, so the hard limit and same-filesystem publication both hold. Retire old source files through documented offline maintenance, not a new GC service.
- **Acceptance is not installation**: The receipt certifies verified, durable publication. Retain receipts through source retirement so replays cannot overwrite versions. Existing sysupdate install and boot safeguards stay authoritative.

## Risks & Mitigations

- Wrong interface, stale node information, or `Dial-Self`: pin the peer's current identity/address, bind the socket to the Tailscale interface, refuse fallback, and test with tailnet unavailable even when a normal route exists.
- Lost transfer acknowledgment or crash during publication: never interpret rsync status as acceptance. Journal before visibility and reconcile only publisher-owned copies and destinations before admitting new uploads.
- Large images and temporary copy space: size the preallocated filesystem for inbox plus trusted copies and retained versions, account for actual available blocks and headroom, and separately measure expanded target and ESP capacity before opting in.
- Root module wiring changes before implementation: re-check the Dendritic entry and keep the explicit feature selection and existing root output contract.
