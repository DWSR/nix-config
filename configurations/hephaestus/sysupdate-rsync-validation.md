# sysupdate-rsync-ingress validation record

This record covers task 5.3 of the `sysupdate-rsync-ingress` spec. It records
what was verified locally on macOS and Linux, the operator's accepted risk for
the live tailnet boundary, and the remaining evidence required before activating
the feature on the physical Hephaestus host. This PR selects the feature in
NixOS configuration; the running host has not been switched to that generation.

## Completed local validation

- **macOS (`aarch64-darwin`)**
  - Full crate tests (`cargo test`): release contract, sender CLI, admission,
    publisher/recovery, and transport fail-closed tests passed, including
    missing peer/interface and competing-route refusal without a direct-dial
    or TLS fallback.
  - `checks.aarch64-darwin.sysupdate-rsync-ingress-host-wiring` passed: stock
    `/var/lib/sysupdate` source and absent listener/services when unselected,
    verified ready source plus mount guard and loopback/auth rsyncd wiring
    when selected, quota-selected `/var` project-quota and systemd
    `StateDirectoryQuota` wiring, and listener/source/mount removal without
    staging-data deletion when disabled. SSH, firewall, transfer
    patterns/targets, repart/ESP targets, and timer scheduling remain at
    baseline.
  - Quota-aware admission/fallback tests passed for both simulated ext4 and
    XFS quota snapshots on macOS; the Linux receiver admission test target also
    passed, while real host project-quota provisioning and kernel quota runtime
    behavior remain part of the blocked operator evidence below.
  - Sender package built on `aarch64-darwin`.
- **Linux (`aarch64-linux`, disposable Lima VM under QEMU TCG)**
  - Receiver package built with pinned rsync 3.5.2 and systemd-sysupdate
    262.2.
  - `flakes/builders/checks/sysupdate-rsync-ingress-vm.nix` passed with
    `disableKvm = true` (CI default remains KVM-required):
    - 5.1 (`148.40s`): valid signed `1.1.0` triplet published, exact read-only
      receipt matched, and only `1.1.0` listed by `systemd-sysupdate`; bad
      credentials, untrusted signer, declared oversize, same-length changed
      payload with rsync exit 0, and real ENOSPC from an undeclared larger
      payload left no candidate and did not alter the valid release.
    - 5.2 (`239.66s`): simultaneous second upload denied; interrupted payload
      cleaned up and retried; uncommitted pending removed; committed pending
      recovered before the UKI link and after all ready links but before the
      receipt; existing accepted files and receipts remained immutable; only
      complete authenticated sets became eligible.
  - The VM test used a disposable ext4 loop volume and regular-file targets;
    it did not touch real boot slots, the ESP, or update/reboot timers.
- **Hephaestus host (read-only SSH inspection)**
  - `/var` is `/dev/mapper/crypt-state`, ext4, mounted with `prjquota`.
  - `tune2fs` reports ext4 `quota` and `project` features and project quota
    inode 13. This confirms filesystem support; it does not prove a staging
    directory quota is active.
  - The ingress publisher unit is not loaded and the staging directory does
    not exist yet, so systemd `StateDirectoryQuota` enforcement has not been
    exercised on the host.

## Tailnet boundary risk acceptance (2026-12-27)

The operator accepted the risk of relying on Tailscale's control plane, Serve,
and ACL/grant behavior instead of running a live disposable-peer test tailnet
for task 5.3. Tailnet grant enforcement and Serve port exposure are Tailscale
responsibilities; the implementation's loopback-only rsyncd binding, sender
peer/address checks, interface-bound socket path, fixed connect helper, and
host-wiring/service isolation remain covered by the macOS/Linux unit tests,
static checks, local VM validation, and host-wiring evaluation checks above.

Residual risk accepted for opt-in: real macOS/Linux runtime interface binding
(`SO_BINDTODEVICE`/`IP_BOUND_IF`), the live Tailscale Serve to loopback rsyncd
path, production ACL/tag configuration mistakes, LAN/public exposure, and a
no-tailnet-path sender refusal have not been demonstrated with disposable peers
in a separately authorized test tailnet from this environment. This acceptance
waives only the separate test-tailnet evidence, not the capacity or provisioning
requirements below.

## Required before real-host activation (capacity and provisioning blocked)

The host's ext4 project-quota support and `prjquota` mount option are confirmed,
but Task 5.3 remains **blocked** on measured staging/retained-history capacity
and the tailnet grant. Both ingress SOPS entries are now in the PR. The local
VM and host mount inspection do not prove active `StateDirectoryQuota`
enforcement, retained history capacity, or ESP growth.

Operator must record all of the following before deploying the selected
configuration to Hephaestus:

1. **Real capacity measurements** from the built release triplet:
   - latest measured complete Hephaestus triplet:
     - root: compressed `1,658,716,936 B`, expanded `8,589,934,592 B`
       (fits the 8 GiB root slot at its limit);
     - verity: compressed `26,367,364 B`, expanded `134,217,728 B`
       (fits the 128 MiB verity slot at its limit);
     - UKI: compressed `60,568,764 B`, expanded `62,774,448 B`;
     - `/boot` available free space observed: `409,804,800 B` (the expanded
       UKI fits current free space, but retained entries and other UKIs still
       need to fit alongside it).
   - The measured triplet estimates a `4,044,972,032 B` staging peak with the
     default reserves and 4 KiB filesystem blocks (two rounded copies, metadata
     reserve, and headroom). Re-run `measure` after provisioning to verify the
     actual block size, quota limit, retained `ready`/`pending` data, and
     current capacity.
   - Confirm expanded root and verity fit their slots and the ESP alongside
     retained entries and existing UKIs before opt-in.
2. With the feature enabled in a deployed generation, confirm systemd
   `StateDirectoryQuota` is enforced on `/var/lib/sysupdate-rsync-ingress`,
   confirm both SOPS entries materialize with the configured ownership/modes,
   and apply the tailnet grant as described in
   [README.md](README.md#sysupdate-rsync-ingress-opt-in). No live feature
   activation, update install, or slot/ESP modification is part of this PR.
