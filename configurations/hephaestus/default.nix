# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B sysupdate disk layout with LUKS + first-boot
# TPM2 enrollment, Lanzaboote on the ESP, the nixpkgs minimal profile, and the
# state version; the host's role (services, secrets) has not been decided yet.
{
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
}
