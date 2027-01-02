# hephaestus: physical x86_64-linux NixOS host carrying the linux-builder role

`nixosConfigurations.hephaestus` is the physical **Beelink Mini S** (Intel
Celeron N5095A, x86_64 UEFI) that serves as this repository's Linux remote
builder over Tailscale.

- `../hardware/beelink-mini-s/` — the hardware profile (platform, storage,
  KVM, USB/Ethernet modules, firmware). It carries no hostname, role, or
  secrets.
- `default.nix` — the host: hardware profile, A/B dm-verity sysupdate layout,
  LUKS-encrypted persistent state, first-boot TPM2/sops credentials, the
  portable `linuxBuilder` role from `flakes/builders`, the SOPS wiring for
  `secrets/hephaestus.yaml`, and the imported but unselected
  `sysupdateRsyncIngress` feature (see [Sysupdate rsync
  ingress](#sysupdate-rsync-ingress-opt-in)).
- `../installer/` — the generic signed live installer/flasher environment.

## Builder role

`flakes/builders/modules/linux-builder.nix` provides the host-agnostic role;
the Lima-only guest defaults live in
`flakes/builders/modules/linux-builder-lima.nix` and are deliberately not
imported here.

- `nix-daemon` trusts only the dedicated `builder` account
  (`nix.settings.trusted-users = [ "builder" ]`), with the host's tuned
  `max-jobs = 2` and `cores = 2`. The x86_64 host also advertises
  `aarch64-linux` and `armv7l-linux` through the binfmt/QEMU emulation
  configured by `../hardware/binfmt.nix`.
- The non-root `builder` account is a system account managed by
  `systemd-sysusers`; it is authorized from the SOPS-rendered
  `builder-authorized-keys`.
- OpenSSH is key-only (`PasswordAuthentication = false`,
  `KbdInteractiveAuthentication = false`, `PermitRootLogin = "no"`,
  `AllowGroups = [ "builder" "wheel" ]`), with the host private key supplied
  by `/run/secrets/builder-ssh-host-key` and pinned publicly at
  `certificates/hephaestus/ssh_host_ed25519_key.pub`.
- SSH is closed on LAN interfaces and admitted only on the Tailscale interface
  (`tailscale0`), where remote clients reach `hephaestus` through the tailnet.
- `services.tailscale` enrolls persistently as `hephaestus` with
  `tag:nix-remote-builder` using the SOPS-delivered OAuth credential
  (`tailscaleEphemeral = false`).
- Daily automatic Nix GC (`--delete-older-than 7d`) and store optimisation
  run on the host.

## Secrets and host identity

`secrets/hephaestus.yaml` is encrypted to the host's own age recipient
(`&host_hephaestus` in `.sops.yaml`) and carries:

| Key | Content |
| --- | --- |
| `builder-ssh-host-key` | OpenSSH Ed25519 host private key (public half pinned in `certificates/hephaestus/ssh_host_ed25519_key.pub`) |
| `builder-authorized-keys` | Newline-separated client public keys installed to `/var/home/builder/.ssh/authorized_keys` |
| `builder-tailscale-oauth-secret` | Tailscale OAuth client secret for persistent enrollment |
| `grafana-cloud-otel-username` | Grafana Cloud OTLP basic-auth username / instance ID |
| `grafana-cloud-otel-password` | Grafana Cloud OTLP write token |
| `sysupdate-rsync-release-pinned-cert` | Opt-in ingress only: operator-pinned release-signer certificate(s) (public PEM; no signing private key) |
| `sysupdate-rsync-credential` | Opt-in ingress only: rsync daemon credential file in `uploadUser:password` format |

The age private key lives in 1Password at
`op://Private/sops-age-key-hephaestus/notesPlain`. `build-image hephaestus` seals it
into the image's ESP as `/sops-nix.cred`; the first-boot
`sops-nix-key-install` service installs it at `/var/lib/sops-nix/key.txt`
(mode `0600`, root) before `sops-install-secrets` decrypts the store. See
[`secrets/README.md`](../../secrets/README.md) for refresh and verification
steps; `nix run .#sync-sops-nix-from-1password -- hephaestus` refreshes the store from 1Password.

## Observability

`services.opentelemetry-collector` runs the contrib collector to scrape the
host's local Prometheus exporters (`node` on `:9100`, `systemd` on `:9558`,
`smartctl` on `:9633`, and `process` on `:9256`) plus the local systemd journal,
then exports both metrics and logs over OTLP HTTP to the Grafana Cloud gateway
(`https://otlp-gateway-prod-ca-east-0.grafana.net/otlp`). Basic-auth
credentials are decrypted by sops-nix from `secrets/hephaestus.yaml` to
root-only files. systemd passes private copies via `LoadCredential=`; the
collector reads them as files, not as environment variables. Changes to either
secret restart the collector so it picks up the new credentials.
Batches are queued in the file-backed `file_storage` extension under
`/var/lib/opentelemetry-collector` so telemetry survives reboots and
connectivity outages. Both pipelines run the resource-detection processor's
`system` detector with `hostname_sources = [ "os" ]` so only the short OS
hostname is emitted as the `host.name` resource attribute.

The node exporter's textfile collector reads
`/var/lib/node-exporter/textfile/secure-boot.prom`, refreshed every five
minutes by the `secure-boot-textfile` Rust helper. It exposes
`node_secure_boot_enabled` and `node_secure_boot_setup_mode` from the firmware's
EFI variables.

## Image updates

To build the image from the current checkout and apply its sysupdate artifacts
to the running host without a firmware reboot, run from the repository root:

```sh
./scripts/hephaestus-update.sh
```

The script runs `build-image hephaestus`, signs the release envelope with the
Secure Boot PKI pair, and pushes the three sysupdate artifacts through the
verified ingress with `sysupdate-rsync-ingress publish` (the ingress rsync
user and password are read from the 1Password `sysupdate rsync password` item
and the password is written to a private client password file; the Tailscale
peer id/IPv4 are resolved from `tailscale status`). Only after the publisher
returns the matching `accepted/<version>.der` receipt does it run
`systemd-sysupdate` against the published `ready` directory, verify the new
UKI, and reboot through systemd-boot into it. Override the defaults with
`HEPHAESTUS_HOST`, `HEPHAESTUS_OP_REF`, `HEPHAESTUS_SOPS_AGE_REF`,
`HEPHAESTUS_PKI_REF`, `HEPHAESTUS_RSYNC_REF`, `HEPHAESTUS_TARGET`,
`HEPHAESTUS_SERVE_PORT`, `HEPHAESTUS_PEER_ID`, or `HEPHAESTUS_PEER_IPV4`.

## Image and registers

The signed image and its sysupdate artifacts are built by `build-image hephaestus`
(see the root flake's `flakes/builders` area). The host boots from signed
systemd-boot UKIs on the ESP and `systemd-sysupdate` swaps the A/B dm-verity
root slots. The persistent state partition is LUKS2; first boot installs the
TPM2 keyslot and the sops-nix age key, then removes both ESP bootstrap
credentials.

The shared Hephaestus/Talos state layout mounts encrypted `/var` with ext4
project quotas. Its initrd enables the `project` and `quota` features plus the
project quota inode on an unmounted state filesystem before `/var` is mounted;
already-migrated filesystems are left unchanged. This also provisions a fresh
state filesystem created by reflashing.

The image version label is `26.11.<19-digit nanosecond build timestamp>`: it
sorts after legacy millisecond, nanosecond-padded, and `z`-prefixed labels.
Root and verity slots use short `n_<version>` / `v_<version>` partition labels
so they stay within the 36-character GPT partition-label limit.
The source commit is recorded as `system.configurationRevision` (query with
`nixos-version --configuration-revision`), as `IMAGE_SOURCE_COMMIT` in the
signed UKI and `/etc/os-release`, and as `source_commit` in `IMAGE-INFO.txt`.
Each build also writes a signed PKCS#7 `Uapi16Manifest` beside the compressed
artifacts: its root `xNixConfigSourceCommit` extension binds the commit, and
its file objects bind the three artifact sizes and SHA-256 digests.
## Sysupdate rsync ingress (opt-in)

`flake/features/sysupdate-rsync-ingress.nix` is imported by `default.nix`; the
module defaults off, and the Hephaestus host has an explicit selection
(`sysupdateRsyncIngress.enable = true`). With the feature off, the host keeps
all three `/var/lib/sysupdate` source paths, the existing SSH/builder setup,
and no ingress listener, service, user, secret, or mount. When selected, only
the three `systemd.sysupdate.transfers.*.Source.Path` values move to
`${stagingRoot}/ready` (default `/var/lib/sysupdate-rsync-ingress/ready`) and
the sysupdate units gain `RequiresMountsFor = [ stagingRoot ]`; transfer
patterns, targets, `ProtectVersion`, timer scheduling, SSH, firewall, and
installed slots/ESP stay at baseline. The ingress publishes verified releases
and never triggers install or reboot; `systemd-sysupdate` keeps ownership of
installation, rollback, and boot. Current host state and task 5.3 evidence are
recorded in [sysupdate-rsync-validation.md](sysupdate-rsync-validation.md).

### Runtime prerequisites

- **Tailscale Serve**: Hephaestus's existing `tailscaled` owns the dedicated
  tailnet TCP port (default `servePort = 873`) forwarded to the unprivileged
  loopback rsyncd on `127.0.0.1:18730` (default `rsyncPort`). Restrict that
  port to the publisher principal in tailnet grants; do not use Funnel,
  subnet routes, or a wildcard handler, and do not open LAN or public
  firewall ports. The serve unit waits for `tailscaled.service`,
  `rsync.service`, the publisher, and `builder-tailscale-auth.service` via
  `servePrerequisiteServices = [ "builder-tailscale-auth.service" ]` because
  this host enrolls through the linux-builder OAuth unit rather than
  `tailscaled-autoconnect.service`.
- **Quota-limited staging**: All ingress state (`incoming`, private `pending`,
  `ready`, `accepted`, and hook metadata) lives under the direct child
  `/var/lib/sysupdate-rsync-ingress` (`stagingRoot`). The publisher unit uses
  systemd `StateDirectoryQuota` (default 8 GiB, `projectQuotaBytes`) and
  `StateDirectoryMode=0750`; systemd assigns the project ID and hard byte
  limit. With `volumeDevice = null`, the module adds `prjquota` to
  `quotaMountPoint` (default `/var`; use `/` when `/var` is on the root
  filesystem, or set it to a separately declared staging mount). With
  `volumeDevice` set, the module mounts the dedicated ext4 or XFS device with
  `prjquota` and never auto-formats it. The backing ext4 filesystem must have
  `project`/`quota` features enabled (for example `tune2fs -O project,quota`
  and `tune2fs -Q prjquota`) and be mounted with `prjquota`; XFS must be mounted
  with `prjquota`. The publisher admits against the lesser of filesystem free
  space and project-quota remainder. On shared storage the configured
  `projectQuotaBytes` must be below the filesystem total so statfs reports a
  quota-bounded capacity; otherwise the publisher fails closed. If quota
  inspection is unavailable, only a staging root that is itself a dedicated
  mount may fall back to filesystem capacity; shared filesystem free space is
  never treated as unquota'd staging capacity.
- **SOPS keys**: `sysupdate-rsync-release-pinned-cert` contains the public
  `db.pem` certificate from the Hephaestus Secure Boot PKI item; it is
  readable only by the publisher at mode `0400`. The workstation signs release
  envelopes with the matching `db.key`, which also signs the UKI. This couples
  release authorization to boot trust: compromise of `db.key` allows both
  envelope and UKI signing. Keep `db.key` off the host. `sysupdate-rsync-credential`
  is the rsync daemon secrets file in `uploadUser:password` format — for the
  default upload user, `sysupdate-rsync:<password>`; owner upload user, group
  shared group, mode `0400` for rsyncd `strict modes`. Both are materialized
  under `/run/secrets/` by sops-nix. The sender's `--password-file` is the rsync
  client password file containing only the password, also mode `0400`.
- **Ownership boundaries**: the upload identity (`sysupdate-rsync`, uid 922)
  can write only the `images` module's inbox/hooks; the publisher
  (`sysupdate-publisher`, uid 921) owns `pending`, `ready`, and receipts and
  alone can write published releases. Neither service key can access boot
  slots or the ESP, and neither has signing private material. Accepting an
  upload only makes a verified version eligible for the next sysupdate timer;
  it does not install, mark a pending slot, or reboot.

### Capacity procedure

1. From the built artifact triplet, record the compressed root image, verity
   tree, and UKI file lengths.
2. Compute the peak admission requirement for one release: each declared
   artifact rounded up to the staging filesystem block size, one full trusted
   publisher copy of that rounded total, `metadataReserveBytes` (default
   16 MiB), and `headroomBytes` (default 512 MiB); admission requires
   `available_bytes >= peak_bytes` before any payload write. Already retained
   `ready` versions, `accepted` receipts, and pending copies consume additional
   blocks; there is no automatic source GC. Effective staging capacity (the
   project-quota limit, bounded by filesystem total) must also be at least
   `minimumCapacityBytes` (default 8 GiB). Adjust `projectQuotaBytes`,
   `minimumCapacityBytes`, `metadataReserveBytes`, or `headroomBytes` in the
   host configuration to the measured sizes plus retained history sharing the
   staging root.
3. Ensure the backing ext4/XFS filesystem supports project quotas and is
   mounted with `prjquota`. For ext4, enable the `project` and `quota` features
   and project quota inode while unmounted (for example with `tune2fs -O
   project,quota` and `tune2fs -Q prjquota`), then mount with `prjquota`; for a
   dedicated volume, format and mount it as an operator step (never in the
   module) and set `quotaMountPoint` to that mount. Do not write the release
   artifacts into `ready`.
4. Run the packaged `sysupdate-rsync-ingress measure` command with the three
   `.zst` artifacts, `--staging-root /var/lib/sysupdate-rsync-ingress`, and
   `--esp /boot`. It prints compressed/expanded sizes, compares root and verity
   against the configured 8 GiB/128 MiB slot limits, checks expanded UKI size
   against current ESP free space, and checks the rounded two-copy peak plus
   metadata/headroom against effective staging capacity (the lesser of
   filesystem free space and project-quota remainder). The report identifies
   quota data or filesystem-only fallback. A nonzero exit means at least one
   check failed. Current free space already accounts for retained ready and
   pending artifacts.
5. The current layout provides 8 GiB per root data slot, 128 MiB per verity
   slot, and a 512 MiB ESP (`../hardware/sysupdate-layout.nix`). The ingress
   budget covers only staging/trusted copies and does not include A/B slot or
   ESP writes, which `systemd-sysupdate` performs later. Do not opt in until
   those measurements fit alongside existing entries.

### Operator workflow

- Build the three compressed artifacts with `hephaestus-image`, then sign and
  push from the workstation with the packaged
  `sysupdate-rsync-ingress publish` CLI (or `sign` then `publish`) using the
  release key, pinned signer certificate, peer ID/tailnet IPv4, dedicated
  tailnet port (default 873), rsync user, and password file. `publish` signs
  once, persists the exact envelope with `--envelope-out`, uploads to the
  fixed `images` module with `--early-input`, and confirms only an exact
  `accepted/<version>.der` receipt byte match within `--wait-seconds`
  (default 1800).
- Success is `accepted version=<version> receipt_sha256=<digest>`; rsync exit
  zero alone is not acceptance. If the result is `unconfirmed` (missing or
  mismatched receipt), keep the saved `--envelope-out` file and run
  `sysupdate-rsync-ingress status` with the same envelope, peer, and auth
  arguments; `status` only fetches/compares the receipt, never uploads or
  re-signs.
- Invoke the sender only through the configured Tailscale peer/interface path.
  The sender validates the peer and local tailnet address against the running
  Tailscale client, binds the socket to that interface, and uses a fixed
  `RSYNC_CONNECT_PROG` helper for upload and receipt; it fails closed without
  a direct-dial or TLS fallback. Ensure the tailnet grant permits only the
  publisher principal to reach Hephaestus on the dedicated Serve port.
- `accepted/<version>.der` is the read-only receipt module (`accepted`);
  receipts and version history are retained for replay and version-floor
  checks. No install or reboot is triggered by publication; the existing
  sysupdate timer consumes a new `ready` version on its own schedule.

### Enable procedure

1. Enable project quotas on the backing ext4/XFS filesystem and mount it with
   `prjquota`; set `quotaMountPoint` for the default `/var` (or root) layout, or
   set `sysupdateRsyncIngress.volumeDevice` for a dedicated ext4/XFS mount.
   Ensure `projectQuotaBytes` (and `minimumCapacityBytes` if adjusted) fits
   the measured release and retained history.
2. Add the two SOPS keys to `secrets/hephaestus.yaml` (encrypted to the host
   age recipient) and refresh the store through the normal secrets workflow.
3. Grant the publisher principal the dedicated tailnet Serve port; leave the
   firewall, SSH, and public/LAN interfaces unchanged.
4. Set `sysupdateRsyncIngress.enable = true` in the host configuration and
   deploy the new generation. Leave the old `/var/lib/sysupdate` directory
   untouched; there is no implicit migration of manually staged files.
5. Verify the ingress units, mount, and absence of any LAN/public listener,
   then push a test release from the Tailscale-connected workstation and
   confirm the receipt. See [sysupdate-rsync validation](sysupdate-rsync-validation.md):
   the operator accepted the risk of relying on Tailscale's control-plane and
   grant behavior without a separate disposable test-tailnet run; real-volume,
   slot, and ESP capacity evidence is still required before opt-in.

### Disablement and offline retention

- Setting `sysupdateRsyncIngress.enable = false` (or removing the selection)
  produces a generation with no ingress listener, publisher/rsync/dirs
  service, feature users/secrets, or module-declared mount entry, and restores
  all three sysupdate `Source.Path` values to `/var/lib/sysupdate`. The Serve
  unit's `ExecStop` removes only its own port handler, leaving unrelated
  Tailscale Serve handlers intact.
- Disabling does not delete or format the staging volume, `ready` releases,
  `accepted` receipts, or `pending`/inbox data, and no tmpfiles or feature
  service deletion rule targets those paths. Installed A/B slots, verity
  partitions, and ESP contents are never touched by ingress code.
- There is no automatic source GC. For offline retirement, first stop or
  quiesce `systemd-sysupdate` and the ingress units, then manually retire only
  complete `ready` sets while preserving `accepted` receipts and version
  history for recovery and future opt-in; never alter installed slots or the
  ESP as part of source retirement.
- Local Linux VM validation (real ext4 mount, publisher startup probe,
  rsyncd strict modes/auth/hooks with pinned rsync, systemd namespace
  behavior, and upload/rejection/recovery scenarios) passed in a disposable
  Lima guest; see [sysupdate-rsync validation](sysupdate-rsync-validation.md).
  Tailscale Serve/grant/LAN isolation and real host volume/slot/ESP capacity
  measurements remain required before opt-in.
