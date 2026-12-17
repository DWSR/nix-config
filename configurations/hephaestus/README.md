# hephaestus: physical x86_64-linux NixOS host carrying the linux-builder role

`nixosConfigurations.hephaestus` is the physical **Beelink Mini S** (Intel
Celeron N5095A, x86_64 UEFI) that replaces the retired Lima `linux-builder`
guest as this repository's Linux remote builder. It is a real host, not a VM:
no nixos-lima service, no GRUB ESP shim, no Lima vsock or instance-NIC SSH.

- `../hardware/beelink-mini-s.nix` — the shared hardware profile (platform,
  initrd storage/USB modules, `kvm-intel`, redistributable Realtek `r8169` /
  Intel 7265 firmware, Intel microcode). It carries no hostname, mounts,
  firewall, packages, or host role.
- `default.nix` — the host: hardware profile, the disk image module, the
  portable builder role from `flakes/builders/modules/linux-builder.nix`, the
  systemd-boot ESP layout, the three repart partitions, and the SOPS wiring for
  `secrets/hephaestus.yaml`.
- `../hardware/repart-image.nix` — the flashable image
  (`config.system.build.image`, file `linux-builder-image.raw`).

## The linux-builder role on hephaestus

Imported from `flakes/builders` (`nixosModules.linux-builder`), with the Lima
guest defaults (`nixosModules.linux-builder-lima`: nixos-lima service, GRUB
ESP, `eth0`/`enp0s1` SSH) deliberately left out:

- `nix-daemon` with `trusted-users` limited to the `builder` account;
  `max-jobs = 4`, `extra-platforms = []`, sandbox on.
- `builder` (non-root) for remote `ssh-ng` builds; passwordless wheel sudo for
  deployment from an operator host; key-only SSH, `PermitRootLogin = no`,
  `AllowGroups = [ "builder" "wheel" ]`.
- SSH host key and `authorized_keys` come from SOPS
  (`/run/secrets/builder-ssh-host-key`, `/run/secrets/builder-authorized-keys`),
  not from `/etc/ssh` keygen or a baked file.
- Tailscale (`tag:nix-remote-builder`) joined from the SOPS OAuth credential,
  **persistently** (`ephemeral=false`): the node and its address survive
  restarts. SSH is open only on the `tailscale0` interface.
- Daily `nix.gc --delete-older-than 7d` and `nix.optimise`.

## Secrets

`secrets/hephaestus.yaml` is encrypted to the host's own age recipient
(`&host_hephaestus` in `.sops.yaml`):

| key | content |
| --- | --- |
| `builder-ssh-host-key` | OpenSSH host private key, public half pinned at `certificates/hephaestus/ssh_host_ed25519_key.pub` |
| `builder-authorized-keys` | newline-separated client public keys |
| `builder-tailscale-oauth-secret` | Tailscale OAuth client secret (`tag:nix-remote-builder`) |

The private age key lives in 1Password as
`op://Private/sops-age-key-hephaestus/notesPlain`; it is installed on the host
at `/var/lib/sops-nix/key.txt` (mode `0600`, root). Without it, activation
still completes but `sops-install-secrets` refuses to render the secrets, so
`sshd` never starts and the node never joins the tailnet.

Refresh the store from 1Password (no secret is minted or rotated; it reads the
operator items named in the script header):

```sh
nix run 'path:.?dir=flakes/builders#packages.aarch64-darwin.hephaestus-sync-from-1password'
```

## Disk image layout

Raw GPT image, 512-byte logical sectors, fixed size at build time — `dd` it to
the whole disk:

| Partition | Type | Format | Label | Size | Mount | Contents |
| --- | --- | --- | --- | --- | --- | --- |
| `esp` | ESP | vfat | `ESP` | 512M | `/boot` | systemd-boot (`EFI/BOOT/BOOTX64.EFI` fallback path), `loader/loader.conf`, one Type #1 entry, kernel, microcode, initrd |
| `nix-store` | linux-generic | ext4 | `nix-store` | 64G | `/nix/store` | the system closure, copied straight from the store (`nixStorePrefix = "/"`) |
| `root` | root | ext4 | `nixos` | 2G | `/` | mount nodes (`/boot`, `/nix/store`), `/etc` `/var` `/home` `/root` `/nix/var/nix/profiles`, `/nix-path-registration` |

The raw image is ≈66 GiB because the store partition is a fixed 64 GiB, but
almost all of it is unallocated ext4, so the build ships it zstd-compressed as
`linux-builder-image.raw.zst` — a few hundred MiB to ~1 GiB. Decompress before
flashing (`zstd -d`) or stream it (`zstdcat … | sudo dd …`). On a larger target
disk the root partition (last) grows to fill the disk on first boot via
`boot.growPartition`; `autoResize` (`x-systemd.growfs`) grows its ext4.

Store paths are copied as plain files, so the first boot registers them: a
`register-nix-paths` oneshot loads `/nix-path-registration` into the Nix
database once and points `/nix/var/nix/profiles/system` at the booted
generation (removing the file). NixOS activation builds `/etc` and the rest of
the root tree from the store.

## Build the image

The builder is `systemd-repart` — no VM, no LKL — but the derivation runs
`unshare --map-root-user fakeroot` and needs native `x86_64-linux` user
namespaces, so build on a native `x86_64-linux` machine (the temporary NixOS
live media on the target hardware is fine). The Mac's `nix-linux-builder`
external builder cannot do it: its Rosetta x86_64 translation lacks
`faccessat2`, so `systemd-repart` cannot find `mkfs.vfat`.

```sh
out=$(nix build --no-write-lock-file --no-link --print-out-paths \
  '.#nixosConfigurations.hephaestus.config.system.build.image')
img="$out/linux-builder-image.raw.zst"
sha256sum "$img"    # macOS: shasum -a 256 "$img"
stat -c %s "$img"   # macOS: stat -f %z "$img"
```

Record the commit, the locked nixpkgs revision, the imaged system store path
(`.#nixosConfigurations.hephaestus.config.system.build.toplevel`), the image
byte count, and its SHA-256 alongside the artifact. Full-image builds stay
opt-in, never part of a PR check.

## Flash and boot

1. Back up the destination and retain known-good rescue media. Verify the
   image's SHA-256 against the build record. Identify the **whole target disk**
   in a trusted Linux environment by `/dev/disk/by-id/`, model, serial, capacity
   in bytes, and sector size; confirm it is not the running system or the source
   disk and has no active mounts. Stop if any identifier, size, or sector
   layout is wrong. The target must be at least the image size (≈66 GiB).
2. Write the image to the chosen whole disk (decompress first with
   `zstd -d linux-builder-image.raw.zst`, or stream it):

   ```sh
   zstdcat linux-builder-image.raw.zst | sudo dd of=/dev/disk/by-id/<target> \
     bs=4M status=progress conv=fsync
   ```

3. Provision the host's age key at `/var/lib/sops-nix/key.txt` (mode `0600`,
   root) from 1Password: mount the `nixos` partition and copy
   `op read 'op://Private/sops-age-key-hephaestus/notesPlain'` there. Without
   it nothing secret renders on first boot.
4. Boot the target from its UEFI removable-media path (`\EFI\BOOT\BOOTX64.EFI`;
   `canTouchEfiVariables = false` means no NVRAM boot entry is written).
5. On first boot, confirm the root partition grew to the disk (`lsblk`, `df -h
   /`), `/nix/store` is mounted, `nix-store --verify` is clean, and the wired
   NIC has a DHCP lease. Then confirm the host joined the tailnet as
   `hephaestus` with its tag, that `ssh builder@hephaestus` works with a key
   from `builder-authorized-keys`, and that the SSH host key fingerprint matches
   `certificates/hephaestus/ssh_host_ed25519_key.pub`.

## Recovery and updates

- Rescue: boot any NixOS media, mount the target root and its `/nix/store`
  partition, and repair; or reflash the image for initial provisioning.
- Updates: `nixos-rebuild switch --flake <checkout>#hephaestus` on the host.
  Keep the previous bootable generation; use the systemd-boot menu or
  `nixos-rebuild switch --rollback` to recover. The first rebuild replaces the
  image's static `loader/entries/nixos.conf` with the usual per-generation
  entries.
- The ESP is 512 MiB. If three kernel/initrd generations no longer fit, lower
  `boot.loader.systemd-boot.configurationLimit` in `./default.nix`.
- The store partition is fixed at 64 GiB; grow it (or the store's usage) before
  a big closure pushes it full.
