# sysupdate-rsync-ingress validation record

This record covers task 5.3 of the `sysupdate-rsync-ingress` spec. It records
what was verified locally on macOS and Linux, and the operator evidence that
is still required before enabling the feature on the physical Hephaestus host.
The stock host remains unselected (`sysupdateRsyncIngress.enable = false`).

## Completed local validation

- **macOS (`aarch64-darwin`)**
  - Full crate tests (`cargo test`): release contract, sender CLI, admission,
    publisher/recovery, and transport fail-closed tests passed, including
    missing peer/interface and competing-route refusal without a direct-dial
    or TLS fallback.
  - `checks.aarch64-darwin.sysupdate-rsync-ingress-host-wiring` passed: stock
    `/var/lib/sysupdate` source and absent listener/services when unselected,
    verified ready source plus mount guard and loopback/auth rsyncd wiring
    when selected, and listener/source/mount removal without staging-data
    deletion when disabled. SSH, firewall, transfer patterns/targets,
    repart/ESP targets, and timer scheduling remain at baseline.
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

## Required before real-host opt-in (blocked)

Task 5.3 is **blocked**: neither a separately authorized test tailnet with
disposable peers nor real-volume/slot/ESP capacity measurements are available
in this environment. The local VM and evaluation checks above do not prove
these boundaries.

Operator must record all of the following before setting
`sysupdateRsyncIngress.enable = true` on Hephaestus:

1. **Tailnet authorization and LAN isolation** on both macOS and Linux clients
   using disposable peers in an authorized test tailnet:
   - an authorized publisher can push and fetch the exact receipt through the
     dedicated Tailscale Serve port;
   - an unauthorized tailnet peer is denied by the tailnet grant;
   - a LAN peer cannot reach the loopback backend or the grant-controlled Serve
     port;
   - a sender with no tailnet path (including one with an ordinary route to
     the receiver) refuses to connect, with no direct-dial or TLS fallback.
2. **Real capacity measurements** from the built release triplet:
   - record compressed root/verity/UKI lengths and expanded sizes;
   - confirm expanded root and verity fit the 8 GiB root and 128 MiB verity
     slots and the 512 MiB ESP alongside retained entries and existing UKIs;
   - size the dedicated ext4 staging volume against rounded declared bytes +
     one trusted copy + metadata + headroom + retained `ready`/`pending` data,
     and update `minimumCapacityBytes`/`headroomBytes` if needed.
3. Provision the dedicated ext4 mount at `/var/lib/sysupdate-ingress`, add the
   two SOPS keys, and apply the tailnet grant as described in
   [README.md](README.md#sysupdate-rsync-ingress-opt-in). No live enablement,
   install, or slot/ESP modification is part of task 5.3.
