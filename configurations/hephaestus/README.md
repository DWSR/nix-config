# hephaestus: physical x86_64-linux NixOS host carrying the linux-builder role

`nixosConfigurations.hephaestus` is the physical **Beelink Mini S** (Intel
Celeron N5095A, x86_64 UEFI) that serves as this repository's Linux remote
builder over Tailscale.

- `../hardware/beelink-mini-s/` — the hardware profile (platform, storage,
  KVM, USB/Ethernet modules, firmware). It carries no hostname, role, or
  secrets.
- `default.nix` — the host: hardware profile, A/B dm-verity sysupdate layout,
  LUKS-encrypted persistent state, first-boot TPM2/sops credentials, the
  portable `linuxBuilder` role from `flakes/builders`, and the SOPS wiring for
  `secrets/hephaestus.yaml`.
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

The script runs `build-image hephaestus`, copies the three sysupdate artifacts
to `/var/lib/sysupdate`, runs `systemd-sysupdate`, verifies the new UKI, and
switches to it with `systemctl kexec`. Override the defaults with
`HEPHAESTUS_HOST`, `HEPHAESTUS_OP_REF`, `HEPHAESTUS_SOPS_AGE_REF`, or
`HEPHAESTUS_PKI_REF`.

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
