# sysupdate-rsync-ingress validation record

This records task 5.3 evidence for the `sysupdate-rsync-ingress` spec. The
operator accepted the residual live-tailnet risk on 2026-12-27. The explicit
Hephaestus enablement and sysupdate were applied separately before this final
capacity pass; the measurements below are post-activation and do not imply the
original pre-opt-in sequencing gate was observed. No live upload was performed
for this validation.

## Local validation

- **Darwin sender (`aarch64-darwin`)**: Nix package build and full crate tests
  passed, including the slow-fragmented response regression. `poll(2)` readiness
  enforces one absolute finish-response deadline across frame header and body;
  the prior `UnixStream::set_read_timeout` call failed with `EINVAL` on Darwin.
- **Linux receiver (`aarch64-linux`)**: Nix package build and full crate tests
  passed on the Darwin VZ Linux builder.
- **Host wiring**: `.#checks.aarch64-darwin.sysupdate-rsync-ingress-host-wiring`
  passed, covering stock, selected, quota-selected, and disabled configurations.
- **Disposable Linux VM**: the TCG variant of
  `flakes/builders/checks/sysupdate-rsync-ingress-vm.nix` passed at
  `/nix/store/29yf6ya2r6765s6js01ng0qxc6xvxngg-vm-test-run-sysupdate-rsync-ingress-vm`.
  It covered valid signed publication and receipt verification, rejected
  credentials/signers/oversize/changed payloads, real ENOSPC, concurrent and
  interrupted uploads, cleanup, crash recovery, and immutable accepted data.
  It used a disposable ext4 loop volume and did not touch physical boot slots,
  the ESP, or update/reboot timers.

## Hephaestus live evidence (read-only inspection)

- Running configuration revision: `aace9acf521040e375525b54895e63c081609392`.
  This is the deployed generation, not the unmerged branch containing the
  Darwin readiness fix.
- All three sysupdate source paths point to the ingress `ready` directory.
  The ingress publisher, loopback rsync, Tailscale Serve, and sysupdate timer
  are active. No upload was made; ingress `ready` and `accepted` were empty.
- `/var` is ext4 on `/dev/mapper/crypt-state` with `prjquota`. The active
  systemd project quota for the ingress state directory is 8 GiB; the directory
  was empty during measurement. The ingress staging root is on shared encrypted
  `/var`, not a dedicated filesystem.
- Both SOPS credentials have the configured owner and mode `0400`. Tailscale
  Serve reports tailnet-only exposure, and listeners were observed on
  `tailscale0` and loopback. This does not prove live ACL/grant enforcement.

## Capacity evidence

Measured against the current signed Hephaestus artifact set:

| Artifact | Compressed | Expanded | Result |
|---|---:|---:|---|
| root | 1,672,000,049 B | 8,589,934,592 B | Fits 8 GiB root slot exactly |
| verity | 26,588,026 B | 134,217,728 B | Fits 128 MiB verity slot exactly |
| UKI | 69,516,680 B | 71,728,816 B | Fits current ESP free space of 391,888,896 B |

The measured staging peak, including rounded copies and metadata/headroom
reserves, was `4,089,872,384 B`, below the active 8 GiB project quota. Quota
available at measurement was `8,589,910,016 B`. The expanded root and verity
artifacts have no slot-size headroom; artifact growth requires a layout change
or a revised slot limit. The UKI fits current free ESP space, but retained boot
entries must continue to be accounted for.

## Accepted residual risk

The operator accepts relying on Tailscale's control plane, Serve, and grants
without a separate disposable test-tailnet run. A live grant-denial test,
peer upload, and receipt fetch were not performed. This waiver does not waive
capacity, quota, SOPS, source-path, or service prerequisites; those are recorded
above. It also does not establish that a future source or layout change fits
without fresh measurement.
