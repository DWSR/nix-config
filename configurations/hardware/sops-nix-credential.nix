# First-boot install of the sops-nix age key from the ESP bootstrap credential.
#
# `build-image hephaestus` reads the host's sops-nix age key from 1Password and seals
# it on the ESP with the same null-key systemd credential pattern as the LUKS
# recovery credential:
#
#   printf '%s' "<age key>" |
#     systemd-creds encrypt --with-key=null --name=sops-nix - \
#       /boot/sops-nix.cred
#
# `--with-key=null` is a fixed zero-length key: the blob is not confidential
# while it sits on the unencrypted ESP, exactly like `/luks-recovery.cred`.
# Both are one-time bootstrap credentials removed by first boot. This service
# installs the key at sops-nix's standard location on the encrypted state
# partition (0600 root:root), then deletes the ESP copy.
{
  config,
  pkgs,
  ...
}:
let
  credentialName = "sops-nix";
  efiCredentialPath = "/boot/${credentialName}.cred";
  keyPath = "/var/lib/sops-nix/key.txt";
in
{
  systemd.services.sops-nix-key-install = {
    description = "Install sops-nix age key from the ESP bootstrap credential";
    wantedBy = [ "sysinit.target" ];
    after = [ "local-fs.target" ];
    before = [
      "sysinit.target"
      "sops-install-secrets.service"
      "shutdown.target"
    ];
    conflicts = [ "shutdown.target" ];
    unitConfig = {
      ConditionPathExists = efiCredentialPath;
      DefaultDependencies = false;
      RequiresMountsFor = "/boot /var/lib/sops-nix";
    };
    path = [
      config.systemd.package
      pkgs.coreutils
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      set -euo pipefail
      umask 077
      key=/run/sops-nix-install.key
      trap 'rm -f "$key"' EXIT
      systemd-creds decrypt --allow-null --name=${credentialName} \
        ${efiCredentialPath} "$key"
      install -d -m 0755 -o root -g root /var/lib/sops-nix
      install -m 0600 -o root -g root "$key" ${keyPath}
      sync
      rm -f ${efiCredentialPath}
      sync
    '';
  };
}
