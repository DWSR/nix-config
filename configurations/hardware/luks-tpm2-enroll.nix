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
# `--with-key=null` is a fixed zero-length key: the blob carries no
# confidentiality and only travels in systemd's credential format. Decrypt it
# with `--allow-null` explicitly: the systemd manager in the initrd does not
# report first boot (`in_first_boot()` is false), so a `tofu` boot policy would
# refuse the null-key credential there. The credential is a one-time bootstrap
# by deletion: stage2 removes it from the ESP only after every LUKS device has
# been enrolled, and re-enrollment after that runs `systemd-cryptenroll` by
# hand with the recovery passphrase at the console.
#
# Boot 1 uses the credential in the initrd: the ESP is mounted read-only and
# `initrd-luks-recovery-key.service` decrypts it into systemd-cryptsetup's
# standard `/run/cryptsetup-keys.d/crypt-state.key` discovery path. The stage2
# oneshot below then enrolls one TPM2 keyslot per LUKS partition, wiping any
# previous TPM2 slot first so a re-injection re-binds to the current boot chain
# (PCR 7 = Secure Boot policy: enable Secure Boot or update the firmware db and
# you must re-enroll). It only deletes the credential from the ESP after every
# device enrolled.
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
  espLabel = "${config.networking.hostName}-ESP";
  espDevice = "/dev/disk/by-partlabel/${espLabel}";
  stateDevice = "/dev/disk/by-partlabel/state";
  stateDeviceUnit = "dev-disk-by\\x2dpartlabel-state.device";
  renameEspPartlabel = pkgs.writeShellApplication {
    name = "rename-esp-partlabel";
    runtimeInputs = [
      pkgs.util-linux
      config.boot.initrd.systemd.package
    ];
    text = builtins.readFile ./rename-esp-partlabel.sh;
  };
  efiCredentialPath = "/boot/${credentialName}.cred";
  initrdCredentialPath = "/run/esp/${credentialName}.cred";
  initrdKeyPath = "/run/${credentialName}.key";
  # The only LUKS2 partition in the layout is the state partition.
  luksDevices = [ stateDevice ];
  # The generated cryptsetup unit always passes `tpm2-device=auto` when
  # opening the state LUKS2 device. That makes systemd-cryptsetup interpret a
  # plaintext key file as a TPM2 blob instead of a passphrase, so use the
  # explicit-key path on boot 1 and the TPM2-token path on later boots.
  stateCryptsetupScript = pkgs.writeShellScript "initrd-cryptsetup-state" ''
    set -euo pipefail
    key=${initrdKeyPath}
    if [[ -s "$key" ]]; then
      ${config.boot.initrd.systemd.package}/bin/systemd-cryptsetup \
        attach crypt-state /dev/disk/by-partlabel/state "$key" discard
      rm -f "$key"
    else
      ${config.boot.initrd.systemd.package}/bin/systemd-cryptsetup \
        attach crypt-state /dev/disk/by-partlabel/state - tpm2-device=auto,discard
    fi
  '';
in
{
  # Read the bootstrap credential from the ESP before systemd-cryptsetup opens
  # the state partition. vfat support is required for this initrd mount.
  boot.initrd.supportedFilesystems = [ "vfat" ];
  # systemd-creds needs libcrypto via its dlopen ELF note; include it.
  boot.initrd.systemd.storePaths = [
    {
      source = "${config.boot.initrd.systemd.package}/bin/systemd-creds";
      dlopen.usePriority = "suggested";
    }
    "${stateCryptsetupScript}"
    "${renameEspPartlabel}/bin/rename-esp-partlabel"
  ];
  boot.initrd.systemd.services.initrd-luks-recovery-key = {
    description = "Provision the state LUKS key from the ESP credential";
    unitConfig.DefaultDependencies = false;
    requires = [
      "systemd-repart.service"
      stateDeviceUnit
    ];
    after = [
      "systemd-repart.service"
      stateDeviceUnit
      "systemd-modules-load.service"
    ];
    before = [ "systemd-cryptsetup@crypt\\x2dstate.service" ];
    path = [
      pkgs.coreutils
      pkgs.util-linux
      config.boot.initrd.systemd.package
    ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      set -euo pipefail
      ${renameEspPartlabel}/bin/rename-esp-partlabel "${stateDevice}" "${espLabel}"
      mkdir -p /run/esp
      ${config.boot.initrd.systemd.package.util-linux}/bin/mount \
        -t vfat -o ro ${espDevice} /run/esp
      trap '${config.boot.initrd.systemd.package.util-linux}/bin/umount /run/esp || true' EXIT
      if [ ! -f ${initrdCredentialPath} ]; then
        exit 0
      fi
      umask 077
      ${config.boot.initrd.systemd.package}/bin/systemd-creds \
        decrypt --allow-null --name=${credentialName} \
        ${initrdCredentialPath} ${initrdKeyPath}
    '';
  };

  # The cryptsetup unit is generated from /etc/crypttab; systemd escapes the
  # instance name `crypt-state` to `crypt\x2dstate`, so match that name. Order
  # it after the initrd key helper; when the credential is absent (boot 2+) the
  # helper mounts the ESP, sees no credential, and cryptsetup uses its TPM2 token.
  boot.initrd.systemd.services."systemd-cryptsetup@crypt\\x2dstate" = {
    overrideStrategy = "asDropin";
    wants = [ "initrd-luks-recovery-key.service" ];
    after = [ "initrd-luks-recovery-key.service" ];
    serviceConfig.ExecStart = [
      ""
      "${stateCryptsetupScript}"
    ];
    # Do not let the initrd unit's ExecStop detach the mapper when systemd
    # cleans up serialized initrd units after switching root.
    serviceConfig.ExecStop = [ "" ];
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
    };
    script = ''
      set -euo pipefail
      umask 077
      key=/run/${credentialName}-enroll.key
      trap 'rm -f "$key"' EXIT
      systemd-creds decrypt --allow-null --name=${credentialName} \
        ${efiCredentialPath} "$key"
      for dev in ${lib.concatStringsSep " " luksDevices}; do
        systemd-cryptenroll \
          --wipe-slot=tpm2 \
          --tpm2-device=auto \
          --tpm2-pcrs=7 \
          --unlock-key-file="$key" \
          "$dev"
      done
      sync
      rm -f ${efiCredentialPath}
      sync
    '';
  };
}
