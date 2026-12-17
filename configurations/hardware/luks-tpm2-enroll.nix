# First-boot TPM2 keyslot enrollment for the LUKS2 partitions of a host using
# `sysupdate-layout.nix`.
#
# The install passphrase stays a keyslot in every LUKS2 header as the recovery
# key. For the one unattended enrollment step it is delivered as a systemd
# credential on the ESP:
#
#   printf '%s' "<recovery passphrase>" |
#     systemd-creds encrypt --with-key=null --name=luks-recovery - \
#       /boot/luks-recovery.cred
#
# (`--with-key=null` is a fixed zero-length key: the blob carries no
# confidentiality and only travels encrypted to satisfy systemd's credential
# format. `systemd.credentials_boot_policy=tofu` below accepts such a credential
# only during first boot (or without a TPM2), which is exactly the one-boot
# window wanted here: on boot 1 systemd has no /etc/machine-id yet, so it is
# first boot, and the policy refuses the credential on every later boot even
# with Secure Boot off. This relies on the classic activation-generated /etc:
# with `system.etc.overlay.enable` the empty /etc/machine-id placeholder makes
# systemd report "not first boot", and tofu would reject the credential.)
#
# The oneshot below enrolls one TPM2 keyslot per LUKS partition, wiping any
# previous TPM2 slot first so a re-injection re-binds to the current boot chain
# (PCR 7 = Secure Boot policy: enable Secure Boot or update the firmware db and
# you must re-enroll). It only deletes the credential from the ESP after every
# device enrolled. Because of the tofu policy this credential is a boot-1-only
# bootstrap: re-enrollment after that runs `systemd-cryptenroll` by hand with
# the recovery passphrase at the console.
#
# Boot 1 still asks for the recovery passphrase at the initrd prompt because no
# TPM2 token exists yet; from boot 2 on the layout's `tpm2-device=auto` crypttab
# option unlocks root and /var without prompting.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  credentialName = "luks-recovery";
  credentialPath = "/boot/${credentialName}.cred";
  # Partition device nodes come from the disko partition definitions, so the
  # roots follow their fixed by-partuuid links across sysupdate relabeling.
  luksDevices = lib.mapAttrsToList (_: p: p.device) (
    lib.filterAttrs (_: p: p.content != null && p.content.type == "luks") (
      config.disko.devices.disk.main.content.partitions
    )
  );
in
{
  # The null-key credential is accepted on first boot only (or without a TPM2);
  # see the header comment.
  boot.kernelParams = [ "systemd.credentials_boot_policy=tofu" ];

  systemd.services.luks-tpm2-enroll = {
    description = "Enroll TPM2 keyslots and remove the ESP bootstrap credential";
    wantedBy = [ "multi-user.target" ];
    # The credential lives on the ESP, so /boot (local-fs.target) must be
    # mounted first.
    after = [ "local-fs.target" ];
    unitConfig.ConditionPathExists = credentialPath;
    path = [
      config.systemd.package
      pkgs.coreutils
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      LoadCredentialEncrypted = "${credentialName}:${credentialPath}";
    };
    script = ''
      set -euo pipefail
      for dev in ${lib.concatStringsSep " " luksDevices}; do
        systemd-cryptenroll \
          --wipe-slot=tpm2 \
          --tpm2-device=auto \
          --tpm2-pcrs=7 \
          --unlock-key-file="$CREDENTIALS_DIRECTORY/${credentialName}" \
          "$dev"
      done
      sync
      rm -f ${credentialPath}
      sync
    '';
  };
}
