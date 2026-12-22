# Bare-metal host definition flow

How a physical host is defined in this repository, using `hephaestus` (the
Beelink Mini S carrying the linux-builder role) as the worked example. The
Nix side is declarative; the image, boot, and update flow around it is not
installed by NixOS.

## 1. Composition: inputs to `nixosConfigurations.hephaestus`

```mermaid
flowchart TD
    inputs["root flake.nix inputs<br/>nixpkgs, sops-nix, area-builders,<br/>area-packages, area-home-base, ..."]
    outputs["flake/outputs.nix<br/>nixosConfigurations.hephaestus =<br/>nixpkgs.lib.nixosSystem"]
    host["configurations/hephaestus/default.nix<br/>host identity, users, sshd,<br/>sops wiring, sysupdate transfers"]
    hw["configurations/hardware/<br/>beelink-mini-s (facter.json profile)<br/>binfmt · kvm · sysupdate-layout<br/>luks-tpm2-enroll · sops-nix-credential"]
    role["flakes/builders/modules/<br/>linux-builder.nix (host-agnostic role)<br/>options: hostName, builderUser,<br/>tailscaleTag, secret paths"]
    hostCfg["configurations/hephaestus/default.nix<br/>linuxBuilder = { ... }<br/>sops.secrets = { ... }"]
    secrets["secrets/hephaestus.yaml<br/>encrypted to &host_hephaestus<br/>(age recipient in .sops.yaml)"]
    op["1Password items<br/>age key, SSH host key,<br/>authorized keys, Tailscale OAuth"]
    sync["hephaestus-sync-from-1password<br/>(refreshes secrets/hephaestus.yaml,<br/>never mints or rotates values)"]
    eval["nixosConfigurations.hephaestus<br/>evaluated system configuration"]

    inputs --> outputs
    outputs --> host
    host --> hw
    host --> role
    host --> hostCfg
    op --> sync --> secrets --> host
    role --> hostCfg
    hw --> eval
    hostCfg --> eval
```

Key points:

- `configurations/hardware/beelink-mini-s/` is a `nixos-facter` report: only
  what the machine *is* (platform, kernel/initrd modules, firmware, microcode).
  It carries no hostname, mounts, or secrets, so one profile serves every host
  on that model.
- Hardware *behaviour* is separate, shared modules in `configurations/hardware/`
  (`sysupdate-layout.nix`, `luks-tpm2-enroll.nix`, `sops-nix-credential.nix`).
- The builder role is host-agnostic (`flakes/builders/modules/linux-builder.nix`);
  `hephaestus` only sets `linuxBuilder.*` options and points secret paths at
  runtime files under `/run/secrets/`.
- Secrets enter at runtime via `sops-nix`: `secrets/hephaestus.yaml` decrypts to
  `/run/secrets/*`; the host key public half is pinned at
  `certificates/hephaestus/ssh_host_ed25519_key.pub`. During evaluation-only
  checks the store falls back to an empty placeholder when the ciphertext is
  absent.
- Repository checks evaluate every `nixosConfigurations` entry (for example
  `checks/integration/sops-single-file-per-config.nix` and the
  `systemd-credentials` inventory), so a new host is covered by adding the
  configuration output.

## 2. Image, first boot, and updates

The boot chain is not installed by NixOS: signed systemd-boot binaries, loading
config, and boot-counted UKIs are produced outside and land on the ESP.

```mermaid
flowchart TD
    cfg["nixosConfigurations.hephaestus"]
    paths["configurations/hephaestus/image-paths.nix<br/>evaluate config (case-hack + aggregateModules<br/>workarounds) → flat path manifest"]
    tool["hephaestus-image (Rust CLI, flakes/builders)<br/>reads 1Password refs: LUKS passphrase,<br/>sops age key, Secure Boot PKI"]
    vm["disposable aarch64-linux<br/>nix-linux-builder guest VM"]
    artifacts["guest build:<br/>root ext4 · dm-verity tree · signed UKI +<br/>systemd-boot · ESP with sealed credentials ·<br/>GPT disk layout · zstd image +<br/>sysupdate artifacts beside it"]
    flash["flash-image → disk"]
    boot1["first boot: initrd reads ESP LUKS<br/>recovery credential → unlocks state"]
    enroll["stage2: enroll TPM2 keyslot,<br/>sops-nix-key-install installs age key,<br/>delete both ESP credentials"]
    bootN["subsequent boots: TPM2 unlock,<br/>sops decrypts secrets, sshd/tailscale up"]
    stage["copy sysupdate artifacts to<br/>/var/lib/sysupdate on host"]
    sysupdate["systemd-sysupdate writes<br/>A/B root + verity slots, then<br/>UKI last (boot-counted fallback)"]

    cfg --> paths --> tool --> vm --> artifacts
    artifacts -->|"disk image"| flash --> boot1 --> enroll --> bootN
    artifacts -->|"per-update artifacts"| stage --> sysupdate --> bootN
```

Key points:

- `hephaestus-image` keeps secrets in a private temp directory, never in
  `/nix/store`; the LUKS passphrase and sops-nix age key are sealed as null-key
  systemd credentials on the ESP and removed by first-boot provisioning.
- Each sysupdate artifact UKI carries `roothash=` and the partition UUIDs; the
  immutable verity root mounts read-only with `/etc`, `/home`, `/root`, `/tmp`
  symlinked into the encrypted `/var` state partition.
- `systemd.sysupdate` transfers (`10-root-verity`, `20-root`, `30-uki`) run in
  that order so the UKI is the single boot switch point; `ProtectVersion = "%A"`
  and `system.nixos.label` keep the running slot from being overwritten.
