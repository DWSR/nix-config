{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.macBuilder;

  sshDir = "${cfg.authorizedKeysHome}/.ssh";
in
{
  imports = [ ./mac-builder-options.nix ];

  nix.enable = true;
  nix.settings.trusted-users = [ cfg.authorizedKeysUser ];
  nix.settings.experimental-features = [
    "nix-command"
    "flakes"
  ];

  security.pam.services.sudo_local.enable = false;

  nix.gc.automatic = true;
  nix.gc.interval = {
    Weekday = 0;
    Hour = 3;
    Minute = 15;
  };
  nix.gc.options = "--delete-older-than 7d";

  nix.optimise.automatic = true;

  services.openssh.enable = true;
  services.openssh.extraConfig = ''
    PasswordAuthentication no
    KbdInteractiveAuthentication no
    PermitRootLogin no
  '';

  environment.systemPackages = with pkgs; [
    git
    curl
    cacert
    coreutils
    bash
    gzip
    xz
    zstd
  ];

  users.users.${cfg.authorizedKeysUser} = {
    uid = cfg.authorizedKeysUid;
    gid = cfg.authorizedKeysGid;
    isHidden = true;
    home = cfg.authorizedKeysHome;
    createHome = true;
    shell = "/bin/zsh";
  };

  system.activationScripts.postActivation.text = lib.mkOrder 9999 ''
    set -euo pipefail
    secret_file="${config.sops.secrets.${cfg.authorizedKeysSecret}.path}"
    ssh_dir="${sshDir}"
    authorized_keys="$ssh_dir/authorized_keys"

    if [ ! -s "$secret_file" ]; then
      echo "mac-builder: required sops secret ${cfg.authorizedKeysSecret} is missing or empty at $secret_file" >&2
      exit 1
    fi

    install -d -m 0700 -o ${cfg.authorizedKeysUser} -g ${cfg.authorizedKeysGroup} "$ssh_dir"
    install -m 0600 -o ${cfg.authorizedKeysUser} -g ${cfg.authorizedKeysGroup} "$secret_file" "$authorized_keys"
  '';
}
