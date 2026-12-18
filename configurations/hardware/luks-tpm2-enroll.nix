# First-boot TPM2 keyslot enrollment for the LUKS2 state partition of a host
# using `sysupdate-layout.nix`.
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
# Boot 1 uses the credential in the initrd: the ESP is mounted read-only and
# `initrd-luks-recovery-key.service` decrypts it through
# `LoadCredentialEncrypted=` into systemd-cryptsetup's standard
# `/run/cryptsetup-keys.d/crypt-state.key` discovery path. The stage2 oneshot
# below then enrolls one TPM2 keyslot per LUKS partition, wiping any previous
# TPM2 slot first so a re-injection re-binds to the current boot chain
# (PCR 7 = Secure Boot policy: enable Secure Boot or update the firmware db and
# you must re-enroll). It only deletes the credential from the ESP after every
# device enrolled. Because of the tofu policy this credential is a boot-1-only
# bootstrap: re-enrollment after that runs `systemd-cryptenroll` by hand with
# the recovery passphrase at the console.
#
# From boot 2 on the ESP credential is gone, the state LUKS2 token unlocks from
# the TPM2 keyslot (`tpm2-device=auto` in the layout), and no prompt or
# credential is needed.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  credentialName = "luks-recovery";
  efiCredentialPath = "/boot/${credentialName}.cred";
  initrdCredentialPath = "/run/esp/${credentialName}.cred";
  # The only LUKS2 partition in the layout is the state partition.
  luksDevices = [ "/dev/disk/by-partlabel/state" ];
in
{
  # The null-key credential is accepted on first boot only (or without a TPM2);
  # see the header comment.
  boot.kernelParams = [ "systemd.credentials_boot_policy=tofu" ];

  # Read the bootstrap credential from the ESP before systemd-cryptsetup opens
  # the state partition. vfat support is required for this initrd mount.
  boot.initrd.supportedFilesystems = [ "vfat" ];
  boot.initrd.systemd.mounts = [
    {
      what = "/dev/disk/by-partlabel/ESP";
      where = "/run/esp";
      type = "vfat";
      options = "ro";
      conflicts = [ "umount.target" ];
      unitConfig = {
        DefaultDependencies = false;
        After = [ "systemd-modules-load.service" ];
      };
    }
  ];

  boot.initrd.systemd.services.initrd-luks-recovery-key = {
    description = "Provision the state LUKS key from the ESP credential";
    unitConfig = {
      DefaultDependencies = false;
      ConditionPathExists = initrdCredentialPath;
    };
    requires = [ "run-esp.mount" ];
    after = [
      "run-esp.mount"
      "systemd-modules-load.service"
    ];
    before = [ "systemd-cryptsetup@crypt-state.service" ];
    path = [ pkgs.coreutils ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      LoadCredentialEncrypted = "${credentialName}:${initrdCredentialPath}";
    };
    script = ''
      set -euo pipefail
      umask 077
      mkdir -p /run/cryptsetup-keys.d
      cat "$CREDENTIALS_DIRECTORY/${credentialName}" > /run/cryptsetup-keys.d/crypt-state.key
    '';
  };

  # The cryptsetup unit is generated from /etc/crypttab. Order it after the
  # initrd key helper; when the credential is absent (boot 2+) the helper is
  # skipped by its condition and cryptsetup proceeds with its TPM2 token.
  boot.initrd.systemd.services."systemd-cryptsetup@crypt-state" = {
    overrideStrategy = "asDropin";
    wants = [ "initrd-luks-recovery-key.service" ];
    after = [ "initrd-luks-recovery-key.service" ];
  };

  systemd.services.luks-tpm2-enroll = {
    description = "Enroll TPM2 keyslots and remove the ESP bootstrap credential";
    wantedBy = [ "multi-user.target" ];
    # The credential lives on the ESP, so /boot (local-fs.target) must be
    # mounted first.
    after = [ "local-fs.target" ];
    unitConfig.ConditionPathExists = efiCredentialPath;
    path = [
      config.systemd.package
      pkgs.coreutils
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      LoadCredentialEncrypted = "${credentialName}:${efiCredentialPath}";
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
      rm -f ${efiCredentialPath}
      sync
    '';
  };
}
