# sysupdate-rsync-ingress validation record

## Task 5.3 recheck (2027-01-02 UTC)

PR [#1478](https://github.com/DWSR/nix-config/pull/1478) was merged as
`7b07cd1586bc095bf2b703f63f8a7aa1536b8295`. The task 5.3 host and capacity
checks below were rerun after the merge. Hephaestus was enabled by a separate
change before this evidence pass; these results are post-activation and do not
retroactively satisfy the design's original before-enabling sequencing gate.
No live ingress upload, deployment, or reboot was performed for this recheck.

## Local checks on merged main

- Darwin sender package/full tests passed.
- Linux receiver package/full tests passed on the Darwin VZ builder.
- `.#checks.aarch64-darwin.sysupdate-rsync-ingress-host-wiring` passed.
- The TCG VM check passed earlier on the identical PR tree at
  `/nix/store/29yf6ya2r6765s6js01ng0qxc6xvxngg-vm-test-run-sysupdate-rsync-ingress-vm`;
  it was not rerun as part of this host-capacity recheck.

## Hephaestus live evidence (read-only SSH, 2027-01-02 00:04 UTC)

- Running NixOS configuration revision:
  `aace9acf521040e375525b54895e63c081609392`; version
  `26.11.20261223.46e47a6`. The merged deadline fix has not been deployed to
  this host.
- `/var` is ext4 on `/dev/mapper/crypt-state`, mounted `rw,noatime,prjquota`.
  The publisher unit is active with `StateDirectoryQuota=8589934592` bytes.
  Project quota ID `3590622169` is active; limit is `8589934592` bytes.
- All three generated transfer files under
  `/run/current-system/etc/sysupdate.d/` point their source `Path` to
  `/var/lib/sysupdate-rsync-ingress/ready`. Publisher, rsync, Serve, and
  `systemd-sysupdate.timer` are active.
- `incoming`, `pending`, `ready`, and `accepted` contain no entries. The two
  ingress SOPS files have the expected owners and mode `0400`.
- Tailscale Serve reports tailnet-only TCP 873 forwarded to loopback rsyncd;
  listeners were observed on `tailscale0` and `127.0.0.1`. This is not a live
  ACL/grant test. The operator's 2026-12-27 acceptance of the no-test-tailnet
  residual remains in effect.

## Fresh capacity measurement

Ran the packaged `sysupdate-rsync-ingress measure` command on Hephaestus against
its existing `/var/lib/sysupdate` artifact triplet (version
`26.11.1798839452662545000`), staging root `/var/lib/sysupdate-rsync-ingress`,
and `/boot`. No artifacts were copied or written during measurement.

| Artifact | Compressed | Expanded | Limit/check |
|---|---:|---:|---|
| root | 1,672,964,182 B | 8,589,934,592 B | 8 GiB slot — PASS, exact limit |
| verity | 26,581,047 B | 134,217,728 B | 128 MiB slot — PASS, exact limit |
| UKI | 69,519,243 B | 71,730,352 B | ESP free 391,888,896 B — PASS |

The tool reported active project quota ID `3590622169`, quota limit
`8,589,934,592 B`, and quota available `8,589,910,016 B`. Retained ready and
pending usage was zero. The required staging peak was `4,091,789,312 B`, below
the available quota; the staging check passed. Root and verity have no slot-size
headroom, so larger artifacts require a layout change or revised slot limit.
The UKI fits current free ESP space; retained boot entries remain part of the
operator's capacity accounting.

## Residuals and sequencing

The operator accepted reliance on Tailscale's control plane, Serve, and grants
without a disposable test-tailnet run. No peer upload, receipt fetch, or grant
denial was performed. The host is still on revision `aace9acf`; the merged code
change is not a host deployment. The capacity evidence is now fresh, but it was
collected after separate host activation, not before it; that ordering deviation
is recorded rather than treated as retroactively satisfied.
