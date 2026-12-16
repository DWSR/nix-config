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

  # Keep SSH closed globally while permitting remote build clients on the
  # Tailscale interface. Lima's instance-NIC exceptions live in
  # ./linux-builder-lima.nix, which a VM guest imports alongside this role; a
  # physical host never opens SSH on its LAN NIC.
  networking.firewall.interfaces."${config.services.tailscale.interfaceName}".allowedTCPPorts = [
    22
  ];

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
        --auth-key="$(cat "$credential_file")?${
          if cfg.tailscaleEphemeral then "ephemeral=true&" else ""
        }preauthorized=true" \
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
