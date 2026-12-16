# hephaestus: the physical linux-builder host (Beelink Mini S, x86_64-linux).
#
# Physical replacement for the retired Lima `linux-builder` guest. It carries
# the portable `linux-builder` role from flakes/builders: a Nix daemon with a
# trusted builder account (ssh-ng remote builds), SSH key-only through a
# SOPS-provisioned host key and authorized keys, Tailscale enrollment with a
# persistent node, and daily GC/optimise. The bootloader, mounts and ESP layout
# are the physical host's own (systemd-boot on the repart image's ESP); the
# Lima guest defaults (nixos-lima service, GRUB ESP, instance-NIC SSH) are
# deliberately not imported (`flakes/builders/modules/linux-builder-lima.nix`).
#
# The disk image (`config.system.build.image`, see ../hardware/repart-image.nix)
# is the flashable artifact; its root partition has no `/etc`, so SOPS
# activation and the role's services come up on first boot from the closure in
# the image's `nix-store` partition.
{
  config,
  lib,
  inputs,
  ...
}:
let
  secretStore = ../../secrets/hephaestus.yaml;
  evaluationOnlyStore = builtins.toFile "hephaestus-unprovisioned-secrets.yaml" "";
  # Interpolate the path so Nix copies the encrypted store into the closure and
  # records it as a derivation input. `toString` yields a string with no store
  # context: the boot-time preStart below would still name the path, but GC
  # would collect it as unreachable and the guest would fail to start sshd on
  # the next boot.
  selectedSopsFile =
    if builtins.pathExists secretStore then "${secretStore}" else evaluationOnlyStore;
in
{
  imports = [
    ../hardware/beelink-mini-s.nix
    # Disk image: partitions, bootloader files and the store partition live in
    # `config.system.build.image`; see ../hardware/repart-image.nix.
    ../hardware/repart-image.nix
    inputs.area-builders.nixosModules.linux-builder
    inputs.sops-nix.nixosModules.default
  ];

  # Stock DHCP on the wired enp1s0; no static addresses or extra network tools.
  networking.useDHCP = true;

  # Standard UEFI path: systemd-boot on the ESP without touching the firmware
  # boot variables, so the disk boots through the architecture's removable-media
  # EFI path. Bound the generation count to keep the 512 MiB ESP from filling.
  # Grow the root partition into the disk on first boot, and keep doing so
  # after a later rebuild recreates the initrd.
  boot = {
    loader = {
      efi.canTouchEfiVariables = false;
      systemd-boot = {
        enable = true;
        configurationLimit = 3;
      };
    };
    growPartition = true;
  };

  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
    autoResize = true;
  };
  fileSystems."/boot" = {
    device = "/dev/disk/by-label/ESP";
    fsType = "vfat";
  };
  # Fixed 64 GiB store partition: a full rebuild cannot push the store past the
  # cap and eat the root filesystem.
  fileSystems."/nix/store" = {
    device = "/dev/disk/by-label/nix-store";
    fsType = "ext4";
  };

  linuxBuilder = {
    hostName = "hephaestus";
    builderUser = "builder";
    authorizedKeysPath = "/run/secrets/builder-authorized-keys";
    hostKeyPath = "/run/secrets/builder-ssh-host-key";
    tailscaleTag = "tag:nix-remote-builder";
    tailscaleOAuthPath = "/run/secrets/builder-tailscale-oauth-secret";
    # A physical box keeps its tailnet node and address across restarts and
    # reimages; only the disposable Lima guests enroll ephemerally.
    tailscaleEphemeral = false;
  };

  # hephaestus's own store (secrets/hephaestus.yaml, encrypted only to
  # `&host_hephaestus`). Operator-provisioned with
  # `nix run .#area-builders.packages.<system>.hephaestus-sync-from-1password`.
  sops.useSystemdActivation = true;
  sops.age = {
    keyFile = "/var/lib/sops-nix/key.txt";
    sshKeyPaths = [ ];
  };
  sops.gnupg.sshKeyPaths = [ ];
  sops.defaultSopsFile = selectedSopsFile;
  sops.secrets = {
    "builder-authorized-keys" = {
      path = "/run/secrets/builder-authorized-keys";
      mode = "0400";
      owner = "root";
    };
    "builder-ssh-host-key" = {
      path = "/run/secrets/builder-ssh-host-key";
      mode = "0400";
      owner = "root";
    };
    "builder-tailscale-oauth-secret" = {
      path = "/run/secrets/builder-tailscale-oauth-secret";
      mode = "0400";
      owner = "root";
    };
  };

  systemd.services.sops-install-secrets.preStart = ''
    secret_file=${lib.escapeShellArg selectedSopsFile}
    if [ ! -s "$secret_file" ]; then
      echo "hephaestus: required encrypted SOPS store is missing or empty at $secret_file; provision it before activation (source: secrets/hephaestus.yaml)" >&2
      exit 1
    fi
    if [ ! -s ${lib.escapeShellArg config.sops.age.keyFile} ]; then
      echo "hephaestus: required SOPS age key is missing at ${config.sops.age.keyFile}; provision it before activation" >&2
      exit 1
    fi
  '';

  system.stateVersion = "26.05";
}
