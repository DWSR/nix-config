# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B sysupdate disk layout with LUKS + first-boot
# TPM2 enrollment, Lanzaboote on the ESP, systemd-sysupdate, the nixpkgs
# minimal profile, and the state version; the host's role (services, secrets)
# has not been decided yet.
{
  config,
  modulesPath,
  lib,
  inputs,
  ...
}:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    ../hardware/beelink-mini-s
    ../hardware/sysupdate-layout.nix
    ../hardware/luks-tpm2-enroll.nix
    inputs.lanzaboote.nixosModules.lanzaboote
  ];

  system.stateVersion = "26.11";

  # Lanzaboote signs UKIs and installs them via systemd-boot's external loader
  # hook, so the plain systemd-boot install must be off; the generation limit
  # is still read from the systemd-boot options.
  boot.loader = {
    systemd-boot = {
      enable = lib.mkForce false;
      # Bound the generation count so the 512M ESP cannot fill.
      configurationLimit = 3;
    };
    efi.canTouchEfiVariables = true;
  };

  # Keys are generated on first boot if absent; installing the signed artifacts
  # into the firmware (`sbctl enroll-keys`) is still a deliberate manual step,
  # so `autoEnrollKeys` stays off.
  boot.lanzaboote = {
    enable = true;
    pkiBundle = "/var/lib/sbctl";
    autoGenerateKeys.enable = true;
  };

  # IMAGE_VERSION feeds `%A` in sysupdate's ProtectVersion, so the running
  # system's slot (`nixos_<label>`) is never overwritten or removed.
  system.image.version = config.system.nixos.label;

  # A/B root updates: the raw, already-LUKS2 root image `nixos_<version>.root`
  # is dropped into the state partition's staging directory; sysupdate
  # writes it into the root partition labeled `_empty` and relabels that slot
  # `nixos_<version>`. Anything that downloads or seeds artifacts is out of
  # scope for now.
  systemd.sysupdate = {
    enable = true;
    transfers."10-root" = {
      Transfer.ProtectVersion = "%A";
      Source = {
        Type = "regular-file";
        Path = "/var/lib/sysupdate";
        MatchPattern = "nixos_@v.root";
      };
      Target = {
        Type = "partition";
        Path = "auto";
        MatchPattern = "nixos_@v";
        MatchPartitionType = "root-x86-64";
        InstancesMax = 2;
      };
    };
  };
  systemd.tmpfiles.rules = [ "d /var/lib/sysupdate 0755 root root -" ];
}
