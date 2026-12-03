{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.linuxBuilder;
in
{
  imports = [ ./linux-builder-options.nix ];

  networking.hostName = cfg.hostName;

  # Keep Lima's cidata initialization and guest-agent service after switching
  # from the nixos-lima base image to this host configuration.
  services.lima.enable = true;

  boot.loader.grub = {
    enable = true;
    device = "nodev";
    efiSupport = true;
    efiInstallAsRemovable = true;
    # The Lima ESP is only 249 MiB and GRUB copies a kernel plus initrd per
    # generation into /boot/kernels. Keep the menu and copies to the current
    # and previous generations so a deploy cannot fill the ESP.
    configurationLimit = 2;
  };
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
  };
  fileSystems."/boot" = {
    device = "/dev/disk/by-label/ESP";
    fsType = "vfat";
  };

  nix.enable = true;
  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    extra-platforms = [ ];
    max-jobs = 4;
    build-users-group = "nixbld";
    trusted-users = lib.mkForce [ cfg.builderUser ];
  };

  # The VM operator account belongs to wheel; deployment and provisioning use
  # non-interactive sudo from the host.
  security.sudo.wheelNeedsPassword = false;

  users.groups.${cfg.builderUser} = { };
  users.users.${cfg.builderUser} = {
    isNormalUser = true;
    group = cfg.builderUser;
    home = "/home/${cfg.builderUser}";
    createHome = true;
  };

  services.openssh = {
    enable = true;
    openFirewall = false;
    hostKeys = [
      {
        path = cfg.hostKeyPath;
        type = "ed25519";
      }
    ];
    settings = {
      # The guest creates its operator account at boot and adds it to wheel.
      # Keep both that management account and the remote-build account usable
      # after the guest's OpenSSH configuration takes effect.
      AllowGroups = [
        cfg.builderUser
        "wheel"
      ];
      KbdInteractiveAuthentication = false;
      PasswordAuthentication = false;
      PermitRootLogin = "no";
    };
  };

  # Keep SSH closed globally while permitting Lima's host-agent on the instance
  # NIC and remote build clients on the Tailscale interface. The nixos-lima
  # image renames the NIC to eth0 during first-boot cloud-init; once the custom
  # configuration takes over, the kernel's predictable name (enp0s1 on vz) is
  # what the firewall sees, so both names must be allowed.
  networking.firewall.interfaces = {
    eth0.allowedTCPPorts = [ 22 ];
    enp0s1.allowedTCPPorts = [ 22 ];
    "${config.services.tailscale.interfaceName}".allowedTCPPorts = [ 22 ];
  };

  systemd.services.builder-authorized-keys = {
    description = "Install the SOPS-managed builder SSH authorized keys";
    wantedBy = [ "multi-user.target" ];
    requires = [ "sops-install-secrets.service" ];
    after = [ "sops-install-secrets.service" ];
    before = [ "sshd.service" ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      set -eu
      secret_file=${lib.escapeShellArg cfg.authorizedKeysPath}
      ssh_dir="/home/${cfg.builderUser}/.ssh"

      if [ ! -s "$secret_file" ]; then
        echo "linux-builder: required builder-authorized-keys secret is missing or empty at $secret_file" >&2
        exit 1
      fi

      install -d -m 0700 -o ${cfg.builderUser} -g ${cfg.builderUser} "$ssh_dir"
      install -m 0600 -o ${cfg.builderUser} -g ${cfg.builderUser} "$secret_file" "$ssh_dir/authorized_keys"
    '';
  };

  systemd.services.sshd = {
    requires = [ "builder-authorized-keys.service" ];
    after = [ "builder-authorized-keys.service" ];
  };

  # Materialize the 1Password-backed host identity before sshd's keygen
  # fallback checks configured host-key paths.
  systemd.services.sshd-keygen = {
    requires = [ "sops-install-secrets.service" ];
    after = [ "sops-install-secrets.service" ];
  };

  services.tailscale = {
    enable = true;
    openFirewall = true;
  };

  systemd.services.builder-tailscale-auth = {
    description = "Join the linux-builder node to its tailnet using its OAuth credential";
    wantedBy = [ "multi-user.target" ];
    requires = [
      "sops-install-secrets.service"
      "tailscaled.service"
    ];
    after = [
      "sops-install-secrets.service"
      "tailscaled.service"
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      TimeoutStartSec = "0";
    };
    script = ''
      set -eu
      credential_file=${lib.escapeShellArg cfg.tailscaleOAuthPath}
      if [ ! -s "$credential_file" ]; then
        echo "linux-builder: required Tailscale OAuth credential is missing or empty at $credential_file" >&2
        exit 1
      fi

      until ${config.services.tailscale.package}/bin/tailscale up \
        --auth-key="$(cat "$credential_file")?ephemeral=true&preauthorized=true" \
        --hostname=${lib.escapeShellArg cfg.hostName} \
        --advertise-tags=${lib.escapeShellArg cfg.tailscaleTag} \
        --accept-dns=false; do
        echo "linux-builder: Tailscale enrollment failed; retrying in 30 seconds" >&2
        ${pkgs.coreutils}/bin/sleep 30
      done
    '';
  };

  nix.gc = {
    automatic = true;
    dates = "daily";
    options = "--delete-older-than 7d";
  };
  nix.optimise = {
    automatic = true;
    dates = [ "daily" ];
  };
}
